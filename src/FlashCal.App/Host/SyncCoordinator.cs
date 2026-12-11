using FlashCal.Core.Models;
using FlashCal.Core.Providers;
using FlashCal.Core.Storage;

namespace FlashCal.App.Host;

internal sealed class SyncCoordinator : IDisposable
{
    private readonly LocalCacheStore _store;
    private readonly ICalendarProvider _provider;
    private readonly IcsCalendarProvider? _icsProvider;
    private readonly SemaphoreSlim _syncLock = new(1, 1);
    private readonly CancellationTokenSource _cts = new();
    private System.Threading.Timer? _periodicTimer;
    private DateTimeOffset _lastMetadataSyncUtc = DateTimeOffset.MinValue;

    public AppSettings Settings { get; private set; }
    public SyncSnapshot Snapshot { get; private set; }
    public bool IsSyncing { get; private set; }
    public string ProviderDisplayName => _provider.DisplayName;
    public bool SupportsWrite => _provider.SupportsWrite;

    public event Action? StateChanged;
    public event Action<bool, string?>? SyncStatusChanged;

    public SyncCoordinator(
        LocalCacheStore store,
        ICalendarProvider provider,
        AppSettings? initialSettings = null,
        IcsCalendarProvider? icsProvider = null)
    {
        _store = store;
        _provider = provider;
        _icsProvider = icsProvider ?? (provider as CompositeCalendarProvider)?.IcsProvider;
        Settings = initialSettings ?? _store.LoadSettings();
        Snapshot = _store.LoadCache();
    }

    public void StartBackgroundSchedule()
    {
        var interval = TimeSpan.FromMinutes(Math.Clamp(Settings.SyncIntervalMinutes, 1, 60));
        _periodicTimer = new System.Threading.Timer(
            _ => _ = SyncAsync(forceMetadata: false),
            null,
            TimeSpan.FromSeconds(1),
            interval);
    }

    public async Task<SyncSnapshot> SyncAsync(bool forceMetadata = true, CancellationToken ct = default)
    {
        if (!await _syncLock.WaitAsync(0, ct).ConfigureAwait(false))
        {
            return Snapshot;
        }

        try
        {
            IsSyncing = true;
            SyncStatusChanged?.Invoke(true, null);

            using var linked = CancellationTokenSource.CreateLinkedTokenSource(ct, _cts.Token);
            var token = linked.Token;

            var isAvailable = await _provider.IsAvailableAsync(token).ConfigureAwait(false);
            if (!isAvailable)
            {
                Snapshot = new SyncSnapshot(
                    DateTimeOffset.UtcNow,
                    [],
                    [],
                    [],
                    LastError: null);
                await _store.SaveCacheAsync(Snapshot, token).ConfigureAwait(false);
                StateChanged?.Invoke();
                return Snapshot;
            }

            var calendars = Snapshot.Calendars;
            var categories = Snapshot.Categories;
            var metadataWarnings = new List<string>();

            if (forceMetadata || calendars.Count == 0 || (DateTimeOffset.UtcNow - _lastMetadataSyncUtc).TotalMinutes >= 30)
            {
                calendars = await _provider.GetCalendarsAsync(token).ConfigureAwait(false);
                if (_provider is CompositeCalendarProvider compMeta && compMeta.LastWarnings.Count > 0)
                {
                    metadataWarnings.AddRange(compMeta.LastWarnings);
                }

                categories = await _provider.GetCategoriesAsync(token).ConfigureAwait(false);
                _lastMetadataSyncUtc = DateTimeOffset.UtcNow;

                var validCalIds = calendars.Select(c => c.Id).ToHashSet(StringComparer.Ordinal);
                var cleanedEnabled = Settings.EnabledCalendarIds
                    .Where(validCalIds.Contains)
                    .Distinct(StringComparer.Ordinal)
                    .ToList();

                if (cleanedEnabled.Count == 0 && calendars.Count > 0)
                {
                    var def = calendars.FirstOrDefault(c => c.IsDefault);
                    if (def is not null)
                    {
                        cleanedEnabled.Add(def.Id);
                    }

                    foreach (var icsCal in calendars.Where(c => IcsCalendarProvider.IsIcsCalendarId(c.Id)))
                    {
                        if (!cleanedEnabled.Contains(icsCal.Id, StringComparer.Ordinal))
                        {
                            cleanedEnabled.Add(icsCal.Id);
                        }
                    }

                    if (cleanedEnabled.Count == 0)
                    {
                        cleanedEnabled.Add(calendars[0].Id);
                    }
                }

                if (!cleanedEnabled.SequenceEqual(Settings.EnabledCalendarIds, StringComparer.Ordinal))
                {
                    Settings.EnabledCalendarIds = cleanedEnabled;
                    await _store.SaveSettingsAsync(Settings, token).ConfigureAwait(false);
                }
            }

            var catMap = categories.ToDictionary(
                c => c.Name,
                c => c.ColorPreset,
                StringComparer.OrdinalIgnoreCase);

            var targetCalIds = Settings.EnabledCalendarIds.Count > 0
                ? Settings.EnabledCalendarIds
                : calendars.Where(c => c.IsDefault || IcsCalendarProvider.IsIcsCalendarId(c.Id)).Select(c => c.Id).ToList();

            var nowUtc = DateTimeOffset.UtcNow;
            var windowStart = new DateTimeOffset(nowUtc.UtcDateTime.Date.AddDays(-7), TimeSpan.Zero);
            var windowEnd = new DateTimeOffset(nowUtc.UtcDateTime.Date.AddDays(35), TimeSpan.Zero);

            var events = await _provider.GetEventsAsync(windowStart, windowEnd, targetCalIds, catMap, token)
                .ConfigureAwait(false);

            var warnings = new List<string>(metadataWarnings);
            if (_provider is CompositeCalendarProvider compEvents && compEvents.LastWarnings.Count > 0)
            {
                foreach (var w in compEvents.LastWarnings)
                {
                    if (!warnings.Contains(w, StringComparer.Ordinal))
                    {
                        warnings.Add(w);
                    }
                }
            }

            var lastErr = warnings.Count > 0 ? string.Join(" | ", warnings) : null;

            Snapshot = new SyncSnapshot(
                DateTimeOffset.UtcNow,
                calendars,
                categories,
                events,
                LastError: lastErr);

            await _store.SaveCacheAsync(Snapshot, token).ConfigureAwait(false);
            StateChanged?.Invoke();
            return Snapshot;
        }
        catch (OperationCanceledException)
        {
            return Snapshot;
        }
        catch (Exception ex)
        {
            Snapshot = Snapshot with { LastError = ex.Message };
            SyncStatusChanged?.Invoke(false, ex.Message);
            return Snapshot;
        }
        finally
        {
            IsSyncing = false;
            SyncStatusChanged?.Invoke(false, Snapshot.LastError);
            _syncLock.Release();
        }
    }

    public async Task SaveSettingsAsync(Action<AppSettings> mutate)
    {
        mutate(Settings);
        await _store.SaveSettingsAsync(Settings, _cts.Token).ConfigureAwait(false);
        StateChanged?.Invoke();
    }

    public async Task SetEnabledCalendarsAsync(IReadOnlyList<string> calendarIds)
    {
        var clean = calendarIds.Where(id => !string.IsNullOrWhiteSpace(id)).Distinct(StringComparer.Ordinal).ToList();
        if (clean.Count == 0)
        {
            return;
        }

        Settings.EnabledCalendarIds = clean;
        await _store.SaveSettingsAsync(Settings, _cts.Token).ConfigureAwait(false);
        StateChanged?.Invoke();
        _ = SyncAsync(forceMetadata: false);
    }

    public async Task RespondToEventAsync(string eventId, RsvpAction action)
    {
        // Optimistic local state update
        var newResp = action switch
        {
            RsvpAction.Accept => "accepted",
            RsvpAction.Tentative => "tentativelyAccepted",
            RsvpAction.Decline => "declined",
            _ => "none"
        };

        var updated = Snapshot.Events
            .Select(e => string.Equals(e.Id, eventId, StringComparison.Ordinal) ? e with { ResponseStatus = newResp } : e)
            .ToList();
        Snapshot = Snapshot with { Events = updated };
        await _store.SaveCacheAsync(Snapshot, _cts.Token).ConfigureAwait(false);
        StateChanged?.Invoke();

        await _provider.RespondToEventAsync(eventId, action, sendResponse: true, _cts.Token).ConfigureAwait(false);
        _ = SyncAsync(forceMetadata: false);
    }

    public async Task<(bool Ok, string? Error)> CreateEventAsync(CreateEventRequest request)
    {
        try
        {
            var created = await _provider.CreateEventAsync(request, _cts.Token).ConfigureAwait(false);
            if (created is not null)
            {
                var defaultCalId = Snapshot.Calendars.FirstOrDefault(c => c.IsDefault)?.Id ?? created.CalendarId;
                var normalized = created with { CalendarId = defaultCalId };
                var list = Snapshot.Events.Append(normalized).OrderBy(e => e.StartUtc).ToList();
                Snapshot = Snapshot with { Events = list };
                await _store.SaveCacheAsync(Snapshot, _cts.Token).ConfigureAwait(false);
                StateChanged?.Invoke();
            }

            _ = SyncAsync(forceMetadata: false);
            return (true, null);
        }
        catch (Exception ex)
        {
            return (false, ex.Message);
        }
    }

    public IReadOnlyList<IcsFeedSummary> GetIcsFeedSummaries()
    {
        var feeds = Settings.IcsFeeds ?? [];
        var errors = _icsProvider?.FeedErrors;
        var list = new List<IcsFeedSummary>(feeds.Count);

        foreach (var feed in feeds)
        {
            var plainUrl = _store.UnprotectFeedUrl(feed);
            var hostHint = LocalCacheStore.GetHostHint(plainUrl);
            string? err = null;
            if (errors is not null && errors.TryGetValue(feed.Id, out var feedErr))
            {
                err = feedErr;
            }

            list.Add(new IcsFeedSummary(
                Id: feed.Id,
                Name: string.IsNullOrWhiteSpace(feed.Name) ? "ICS Calendar" : feed.Name,
                ColorPreset: string.IsNullOrWhiteSpace(feed.ColorPreset) ? "preset4" : feed.ColorPreset,
                Enabled: feed.Enabled,
                HostHint: hostHint,
                LastError: err));
        }

        return list;
    }

    public async Task<(bool Ok, IcsFeedSummary? Feed, int EventCount, string? Error)> AddIcsFeedAsync(
        string rawUrl,
        string? name,
        string? colorPreset)
    {
        if (_icsProvider is null)
        {
            return (false, null, 0, "ICS provider is not configured.");
        }

        var validation = await _icsProvider.ValidateFeedAsync(rawUrl, _cts.Token).ConfigureAwait(false);
        if (!validation.Ok || string.IsNullOrWhiteSpace(validation.NormalizedUrl))
        {
            return (false, null, 0, validation.Error ?? "Could not load ICS calendar.");
        }

        var existingUrls = Settings.IcsFeeds
            .Select(f => IcsCalendarProvider.NormalizeFeedUrl(_store.UnprotectFeedUrl(f)))
            .Where(u => !string.IsNullOrWhiteSpace(u))
            .ToHashSet(StringComparer.OrdinalIgnoreCase);

        if (existingUrls.Contains(validation.NormalizedUrl))
        {
            return (false, null, 0, "This ICS calendar is already added.");
        }

        var finalName = !string.IsNullOrWhiteSpace(name)
            ? name.Trim()
            : (validation.SuggestedName ?? "ICS Calendar");
        if (finalName.Length > 60)
        {
            finalName = finalName[..60].Trim();
        }

        var preset = !string.IsNullOrWhiteSpace(colorPreset) ? colorPreset.Trim() : "preset4";
        var id = IcsCalendarProvider.CalendarIdPrefix + Guid.NewGuid().ToString("N")[..12];

        var config = new IcsFeedConfig
        {
            Id = id,
            Name = finalName,
            ProtectedUrl = _store.ProtectUrl(validation.NormalizedUrl),
            Url = null,
            ColorPreset = preset,
            Enabled = true
        };

        Settings.IcsFeeds.Add(config);
        if (!Settings.EnabledCalendarIds.Contains(id, StringComparer.Ordinal))
        {
            Settings.EnabledCalendarIds.Add(id);
        }

        await _store.SaveSettingsAsync(Settings, _cts.Token).ConfigureAwait(false);
        StateChanged?.Invoke();

        // Sync immediately so the new feed's events appear right away
        _ = SyncAsync(forceMetadata: true);

        var summary = new IcsFeedSummary(
            id,
            finalName,
            preset,
            true,
            validation.HostHint ?? string.Empty,
            null);

        return (true, summary, validation.EventCount, null);
    }

    public async Task UpdateIcsFeedAsync(string feedId, string? name, string? colorPreset, bool? enabled)
    {
        var feed = Settings.IcsFeeds.FirstOrDefault(f => string.Equals(f.Id, feedId, StringComparison.Ordinal));
        if (feed is null)
        {
            return;
        }

        if (!string.IsNullOrWhiteSpace(name))
        {
            var trimmed = name.Trim();
            feed.Name = trimmed.Length > 60 ? trimmed[..60].Trim() : trimmed;
        }

        if (!string.IsNullOrWhiteSpace(colorPreset))
        {
            feed.ColorPreset = colorPreset.Trim();
        }

        if (enabled.HasValue)
        {
            feed.Enabled = enabled.Value;
            if (enabled.Value)
            {
                if (!Settings.EnabledCalendarIds.Contains(feed.Id, StringComparer.Ordinal))
                {
                    Settings.EnabledCalendarIds.Add(feed.Id);
                }
            }
            else
            {
                Settings.EnabledCalendarIds.RemoveAll(id => string.Equals(id, feed.Id, StringComparison.Ordinal));
            }
        }

        await _store.SaveSettingsAsync(Settings, _cts.Token).ConfigureAwait(false);
        StateChanged?.Invoke();
        _ = SyncAsync(forceMetadata: true);
    }

    public async Task RemoveIcsFeedAsync(string feedId)
    {
        var removed = Settings.IcsFeeds.RemoveAll(f => string.Equals(f.Id, feedId, StringComparison.Ordinal));
        if (removed == 0)
        {
            return;
        }

        Settings.EnabledCalendarIds.RemoveAll(id => string.Equals(id, feedId, StringComparison.Ordinal));
        _icsProvider?.ClearFeedCache(feedId);

        // Immediately drop cached events and calendar entry for responsive UX
        Snapshot = Snapshot with
        {
            Calendars = Snapshot.Calendars.Where(c => !string.Equals(c.Id, feedId, StringComparison.Ordinal)).ToList(),
            Events = Snapshot.Events.Where(e => !string.Equals(e.CalendarId, feedId, StringComparison.Ordinal)).ToList()
        };

        await _store.SaveSettingsAsync(Settings, _cts.Token).ConfigureAwait(false);
        await _store.SaveCacheAsync(Snapshot, _cts.Token).ConfigureAwait(false);
        StateChanged?.Invoke();
        _ = SyncAsync(forceMetadata: true);
    }

    public void Dispose()
    {
        _cts.Cancel();
        _periodicTimer?.Dispose();
        _syncLock.Dispose();
        _cts.Dispose();
        _icsProvider?.Dispose();
    }
}
