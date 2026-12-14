using System.Diagnostics;
using FlashCal.Core.Models;
using FlashCal.Core.Providers;
using FlashCal.Core.Storage;

namespace FlashCal.Core.Services;

public enum SyncScope
{
    Fast,
    Full
}

public sealed class SyncCoordinator : IDisposable
{
    private readonly LocalCacheStore _store;
    private readonly ICalendarProvider _provider;
    private readonly IcsCalendarProvider? _icsProvider;
    private readonly DiagnosticLog _log;
    private readonly TimeSpan _fastWatchdog;
    private readonly TimeSpan _fullWatchdog;
    private readonly SemaphoreSlim _syncLock = new(1, 1);
    private readonly object _settingsLock = new();
    private readonly CancellationTokenSource _cts = new();
    private System.Threading.Timer? _periodicTimer;
    private DateTimeOffset _lastMetadataSyncUtc = DateTimeOffset.MinValue;
    private DateTimeOffset _lastFullSyncUtc = DateTimeOffset.MinValue;

    public AppSettings Settings { get; private set; }
    public SyncSnapshot Snapshot { get; private set; }
    public bool IsSyncing { get; private set; }
    public string ProviderDisplayName => _provider.DisplayName;
    public bool SupportsWrite => _provider.SupportsWrite;
    public DiagnosticLog Log => _log;

    public event Action? StateChanged;
    public event Action<bool, string?>? SyncStatusChanged;

    public SyncCoordinator(
        LocalCacheStore store,
        ICalendarProvider provider,
        AppSettings? initialSettings = null,
        IcsCalendarProvider? icsProvider = null,
        DiagnosticLog? log = null,
        TimeSpan? fastWatchdog = null,
        TimeSpan? fullWatchdog = null)
    {
        _store = store ?? throw new ArgumentNullException(nameof(store));
        _provider = provider ?? throw new ArgumentNullException(nameof(provider));
        _icsProvider = icsProvider ?? (provider as CompositeCalendarProvider)?.IcsProvider;
        _log = log ?? new DiagnosticLog(store.BaseDirectory);
        _fastWatchdog = fastWatchdog ?? TimeSpan.FromSeconds(90);
        _fullWatchdog = fullWatchdog ?? TimeSpan.FromSeconds(180);
        Settings = initialSettings ?? _store.LoadSettings();
        Snapshot = _store.LoadCache();
    }

    public void StartBackgroundSchedule()
    {
        // If cache is already fresh (< 5 min), wait before first background tick instead of immediately spinning on startup
        var initialDelay = Snapshot.Events.Count > 0
            && Snapshot.SyncedAtUtc != DateTimeOffset.MinValue
            && (DateTimeOffset.UtcNow - Snapshot.SyncedAtUtc).TotalMinutes < 5
            ? TimeSpan.FromMinutes(Math.Clamp(Settings.SyncIntervalMinutes, 5, 60))
            : TimeSpan.FromSeconds(2);

        if (Snapshot.Events.Count > 0 && Snapshot.SyncedAtUtc != DateTimeOffset.MinValue)
        {
            _lastFullSyncUtc = Snapshot.SyncedAtUtc;
        }
        if (Snapshot.Calendars.Count > 0 && Snapshot.SyncedAtUtc != DateTimeOffset.MinValue)
        {
            _lastMetadataSyncUtc = Snapshot.SyncedAtUtc;
        }

        _periodicTimer = new System.Threading.Timer(
            _ => _ = RunScheduledTickAsync(),
            null,
            initialDelay,
            Timeout.InfiniteTimeSpan);
        _log.Write("sync", $"scheduler started (initialDelay={initialDelay.TotalSeconds:F0}s, cachedEvents={Snapshot.Events.Count})");
    }

    public void TriggerResumeSync()
    {
        _log.Write("sync", "system resume detected; scheduling fast sync in 3s");
        _ = Task.Run(async () =>
        {
            try
            {
                await Task.Delay(TimeSpan.FromSeconds(3), _cts.Token).ConfigureAwait(false);
                await SyncAsync(forceMetadata: false, scope: SyncScope.Fast, ct: _cts.Token).ConfigureAwait(false);
            }
            catch
            {
                // Ignore cancellation or transient wake errors
            }
        });
    }

    private async Task RunScheduledTickAsync()
    {
        try
        {
            await SyncScheduledAsync().ConfigureAwait(false);
        }
        finally
        {
            ScheduleNextTick();
        }
    }

    private void ScheduleNextTick()
    {
        if (_cts.IsCancellationRequested || _periodicTimer is null)
        {
            return;
        }

        try
        {
            // Delay-after-completion avoids back-to-back sync storms when a full sync takes 30-60s
            var interval = TimeSpan.FromMinutes(Math.Clamp(Settings.SyncIntervalMinutes, 5, 60));
            _periodicTimer.Change(interval, Timeout.InfiniteTimeSpan);
        }
        catch (ObjectDisposedException)
        {
            // Coordinator disposed during shutdown
        }
    }

    private Task SyncScheduledAsync()
    {
        var fullInterval = Math.Clamp(Settings.FullSyncIntervalMinutes, 10, 120);
        var needsFull = _lastFullSyncUtc == DateTimeOffset.MinValue
            || Snapshot.Calendars.Count == 0
            || (DateTimeOffset.UtcNow - _lastFullSyncUtc).TotalMinutes >= fullInterval;

        return SyncAsync(
            forceMetadata: needsFull,
            scope: needsFull ? SyncScope.Full : SyncScope.Fast);
    }

    public Task SyncIfStaleAsync(int maxAgeMinutes = 5)
    {
        if (IsSyncing)
        {
            return Task.CompletedTask;
        }

        if (Snapshot.SyncedAtUtc == DateTimeOffset.MinValue
            || (DateTimeOffset.UtcNow - Snapshot.SyncedAtUtc).TotalMinutes >= maxAgeMinutes)
        {
            return SyncAsync(forceMetadata: false, scope: SyncScope.Fast);
        }

        return Task.CompletedTask;
    }

    public async Task<(bool Started, bool AlreadyRunning, string? Error)> RequestManualRefreshAsync(CancellationToken ct = default)
    {
        if (IsSyncing)
        {
            _log.Write("sync", "manual refresh clicked while sync already running");
            SyncStatusChanged?.Invoke(true, Snapshot.LastError);
            return (Started: false, AlreadyRunning: true, Error: null);
        }

        // Fast-first manual refresh covers [-1d, +7d] so visible week updates quickly; refreshes metadata if empty or stale > 15m
        var needsMeta = Snapshot.Calendars.Count == 0
            || (DateTimeOffset.UtcNow - _lastMetadataSyncUtc).TotalMinutes >= 15;
        var snap = await SyncAsync(
            forceMetadata: needsMeta,
            scope: Snapshot.Calendars.Count == 0 ? SyncScope.Full : SyncScope.Fast,
            fastDaysAhead: 7,
            ct: ct).ConfigureAwait(false);
        return (Started: true, AlreadyRunning: false, Error: snap.LastError);
    }

    public async Task<SyncSnapshot> SyncAsync(
        bool forceMetadata = true,
        SyncScope? scope = null,
        int fastDaysAhead = 4,
        CancellationToken ct = default)
    {
        if (!await _syncLock.WaitAsync(0, ct).ConfigureAwait(false))
        {
            return Snapshot;
        }

        var sw = Stopwatch.StartNew();
        var effectiveScope = scope ?? (forceMetadata ? SyncScope.Full : SyncScope.Fast);

        try
        {
            IsSyncing = true;
            SyncStatusChanged?.Invoke(true, null);

            var watchdog = effectiveScope == SyncScope.Full ? _fullWatchdog : _fastWatchdog;
            using var linked = CancellationTokenSource.CreateLinkedTokenSource(ct, _cts.Token);
            linked.CancelAfter(watchdog);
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
                IsSyncing = false;
                StateChanged?.Invoke();
                _log.Write("sync", $"no active source ({sw.ElapsedMilliseconds}ms)");
                return Snapshot;
            }

            var calendars = Snapshot.Calendars;
            var categories = Snapshot.Categories;
            var metadataWarnings = new List<string>();

            if (forceMetadata || calendars.Count == 0 || (DateTimeOffset.UtcNow - _lastMetadataSyncUtc).TotalMinutes >= 30)
            {
                // Only force Full event window when cache has no calendars yet; keep explicit Fast scope fast
                if (calendars.Count == 0)
                {
                    effectiveScope = SyncScope.Full;
                }
                (calendars, categories) = await _provider.GetMetadataAsync(token).ConfigureAwait(false);
                if (_provider is CompositeCalendarProvider compMeta && compMeta.LastWarnings.Count > 0)
                {
                    metadataWarnings.AddRange(compMeta.LastWarnings);
                }

                _lastMetadataSyncUtc = DateTimeOffset.UtcNow;

                // Only prune missing calendar IDs when all active providers reported metadata cleanly
                if (metadataWarnings.Count == 0)
                {
                    var validCalIds = calendars.Select(c => c.Id).ToHashSet(StringComparer.Ordinal);
                    List<string> cleanedEnabled;
                    bool changed;
                    lock (_settingsLock)
                    {
                        cleanedEnabled = Settings.EnabledCalendarIds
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

                        changed = !cleanedEnabled.SequenceEqual(Settings.EnabledCalendarIds, StringComparer.Ordinal);
                        if (changed)
                        {
                            Settings.EnabledCalendarIds = cleanedEnabled;
                        }
                    }

                    if (changed)
                    {
                        await _store.SaveSettingsAsync(Settings, token).ConfigureAwait(false);
                    }
                }
            }

            var catMap = categories.ToDictionary(
                c => c.Name,
                c => c.ColorPreset,
                StringComparer.OrdinalIgnoreCase);

            var enabledSnapshot = GetEnabledCalendarIdsSnapshot();
            var targetCalIds = enabledSnapshot.Count > 0
                ? enabledSnapshot
                : calendars.Where(c => c.IsDefault || IcsCalendarProvider.IsIcsCalendarId(c.Id)).Select(c => c.Id).ToList();

            var nowUtc = DateTimeOffset.UtcNow;
            var clampedFastAhead = Math.Clamp(fastDaysAhead, 2, 14);
            var windowStart = effectiveScope == SyncScope.Fast
                ? new DateTimeOffset(nowUtc.UtcDateTime.Date.AddDays(-1), TimeSpan.Zero)
                : new DateTimeOffset(nowUtc.UtcDateTime.Date.AddDays(-7), TimeSpan.Zero);
            var windowEnd = effectiveScope == SyncScope.Fast
                ? new DateTimeOffset(nowUtc.UtcDateTime.Date.AddDays(clampedFastAhead), TimeSpan.Zero)
                : new DateTimeOffset(nowUtc.UtcDateTime.Date.AddDays(35), TimeSpan.Zero);

            var freshEvents = await _provider.GetEventsAsync(windowStart, windowEnd, targetCalIds, catMap, token)
                .ConfigureAwait(false);

            IReadOnlyList<CalendarEvent> finalEvents;
            if (effectiveScope == SyncScope.Fast && Snapshot.Events.Count > 0)
            {
                finalEvents = EventWindowMerger.MergeWindow(
                    Snapshot.Events,
                    freshEvents,
                    windowStart,
                    windowEnd,
                    targetCalIds);
            }
            else
            {
                finalEvents = freshEvents;
                _lastFullSyncUtc = DateTimeOffset.UtcNow;
            }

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
                finalEvents,
                LastError: lastErr);

            await _store.SaveCacheAsync(Snapshot, token).ConfigureAwait(false);

            // Clear IsSyncing BEFORE invoking StateChanged so PushFullState never delivers stale isSyncing=true
            IsSyncing = false;
            StateChanged?.Invoke();
            _log.Write("sync", $"{effectiveScope.ToString().ToLowerInvariant()} ok: cals={calendars.Count} events={finalEvents.Count} err={(lastErr ?? "none")} ({sw.ElapsedMilliseconds}ms)");
            return Snapshot;
        }
        catch (OperationCanceledException) when (!ct.IsCancellationRequested && !_cts.IsCancellationRequested)
        {
            Snapshot = Snapshot with { LastError = "Sync timed out." };
            _log.Write("sync", $"{effectiveScope.ToString().ToLowerInvariant()} timeout ({sw.ElapsedMilliseconds}ms)");
            return Snapshot;
        }
        catch (OperationCanceledException)
        {
            return Snapshot;
        }
        catch (Exception ex)
        {
            Snapshot = Snapshot with { LastError = ex.Message };
            _log.Write("sync", $"{effectiveScope.ToString().ToLowerInvariant()} error: {ex.Message} ({sw.ElapsedMilliseconds}ms)");
            return Snapshot;
        }
        finally
        {
            IsSyncing = false;
            SyncStatusChanged?.Invoke(false, Snapshot.LastError);
            _syncLock.Release();
        }
    }

    public IReadOnlyList<IcsFeedConfig> GetIcsFeedsSnapshot()
    {
        lock (_settingsLock)
        {
            return (Settings.IcsFeeds ?? []).ToList();
        }
    }

    public List<string> GetEnabledCalendarIdsSnapshot()
    {
        lock (_settingsLock)
        {
            return (Settings.EnabledCalendarIds ?? []).ToList();
        }
    }

    public async Task SaveSettingsAsync(Action<AppSettings> mutate, bool notifyStateChanged = true)
    {
        lock (_settingsLock)
        {
            mutate(Settings);
        }

        await _store.SaveSettingsAsync(Settings, _cts.Token).ConfigureAwait(false);
        if (notifyStateChanged)
        {
            StateChanged?.Invoke();
        }
    }

    public async Task SetEnabledCalendarsAsync(IReadOnlyList<string> calendarIds)
    {
        var clean = calendarIds.Where(id => !string.IsNullOrWhiteSpace(id)).Distinct(StringComparer.Ordinal).ToList();
        if (clean.Count == 0)
        {
            return;
        }

        lock (_settingsLock)
        {
            Settings.EnabledCalendarIds = clean;
        }

        await _store.SaveSettingsAsync(Settings, _cts.Token).ConfigureAwait(false);
        StateChanged?.Invoke();
        // Use Full scope so newly enabled secondary calendars populate the full 42-day view
        _ = SyncAsync(forceMetadata: false, scope: SyncScope.Full);
    }

    public async Task<(bool Ok, string? Error)> RespondToEventAsync(string eventId, RsvpAction action)
    {
        var previousSnapshot = Snapshot;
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

        try
        {
            await _provider.RespondToEventAsync(eventId, action, sendResponse: true, _cts.Token).ConfigureAwait(false);
            _log.Write("rsvp", $"ok action={action}");
            _ = SyncAsync(forceMetadata: false, scope: SyncScope.Fast);
            return (true, null);
        }
        catch (Exception ex)
        {
            // Revert optimistic state on failure
            Snapshot = previousSnapshot;
            await _store.SaveCacheAsync(Snapshot, _cts.Token).ConfigureAwait(false);
            StateChanged?.Invoke();
            _log.Write("rsvp", $"failed action={action}: {ex.Message}");
            return (false, ex.Message);
        }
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

            _log.Write("create", "event created ok");
            _ = SyncAsync(forceMetadata: false, scope: SyncScope.Fast);
            return (true, null);
        }
        catch (Exception ex)
        {
            _log.Write("create", $"event create failed: {ex.Message}");
            return (false, ex.Message);
        }
    }

    public IReadOnlyList<IcsFeedSummary> GetIcsFeedSummaries()
    {
        var feeds = GetIcsFeedsSnapshot();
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
            _log.Write("ics", $"add rejected host={validation.HostHint ?? "invalid"}: {validation.Error}");
            return (false, null, 0, validation.Error ?? "Could not load ICS calendar.");
        }

        var existingUrls = GetIcsFeedsSnapshot()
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

        lock (_settingsLock)
        {
            Settings.IcsFeeds.Add(config);
            if (!Settings.EnabledCalendarIds.Contains(id, StringComparer.Ordinal))
            {
                Settings.EnabledCalendarIds.Add(id);
            }
        }

        await _store.SaveSettingsAsync(Settings, _cts.Token).ConfigureAwait(false);

        // Immediately surface the new ICS calendar and its events without waiting for a full Work IQ cycle
        var nowUtc = DateTimeOffset.UtcNow;
        var winStart = new DateTimeOffset(nowUtc.UtcDateTime.Date.AddDays(-7), TimeSpan.Zero);
        var winEnd = new DateTimeOffset(nowUtc.UtcDateTime.Date.AddDays(35), TimeSpan.Zero);
        var icsCal = new CalendarSourceInfo(id, finalName, IsDefault: false, CanEdit: false, ColorToken: preset, ProviderId: "ics");
        var icsEvents = await _icsProvider.GetEventsAsync(winStart, winEnd, [id], null, _cts.Token).ConfigureAwait(false);

        Snapshot = Snapshot with
        {
            SyncedAtUtc = DateTimeOffset.UtcNow,
            Calendars = Snapshot.Calendars.Where(c => !string.Equals(c.Id, id, StringComparison.Ordinal)).Append(icsCal).ToList(),
            Events = EventWindowMerger.MergeWindow(Snapshot.Events, icsEvents, winStart, winEnd, [id])
        };

        await _store.SaveCacheAsync(Snapshot, _cts.Token).ConfigureAwait(false);
        StateChanged?.Invoke();
        _log.Write("ics", $"added feed host={validation.HostHint} events={icsEvents.Count}");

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
        IcsFeedConfig? feed;
        string updatedName;
        string updatedPreset;
        bool updatedEnabled;

        lock (_settingsLock)
        {
            feed = Settings.IcsFeeds.FirstOrDefault(f => string.Equals(f.Id, feedId, StringComparison.Ordinal));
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

            updatedName = feed.Name;
            updatedPreset = feed.ColorPreset;
            updatedEnabled = feed.Enabled;
        }

        await _store.SaveSettingsAsync(Settings, _cts.Token).ConfigureAwait(false);

        // Reflect rename / color change / disable immediately in the cached snapshot
        var updatedCals = Snapshot.Calendars
            .Select(c => string.Equals(c.Id, feedId, StringComparison.Ordinal)
                ? c with { Name = updatedName, ColorToken = updatedPreset }
                : c)
            .ToList();
        var updatedEvents = Snapshot.Events
            .Where(e => updatedEnabled || !string.Equals(e.CalendarId, feedId, StringComparison.Ordinal))
            .Select(e => string.Equals(e.CalendarId, feedId, StringComparison.Ordinal)
                ? e with { ColorPreset = updatedPreset }
                : e)
            .ToList();

        Snapshot = Snapshot with
        {
            Calendars = updatedCals,
            Events = updatedEvents
        };
        await _store.SaveCacheAsync(Snapshot, _cts.Token).ConfigureAwait(false);
        StateChanged?.Invoke();
    }

    public async Task RemoveIcsFeedAsync(string feedId)
    {
        int removed;
        lock (_settingsLock)
        {
            removed = Settings.IcsFeeds.RemoveAll(f => string.Equals(f.Id, feedId, StringComparison.Ordinal));
            if (removed == 0)
            {
                return;
            }

            Settings.EnabledCalendarIds.RemoveAll(id => string.Equals(id, feedId, StringComparison.Ordinal));
        }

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
        _log.Write("ics", $"removed feed id={feedId}");
    }

    public void Dispose()
    {
        _cts.Cancel();
        _periodicTimer?.Dispose();
        _syncLock.Dispose();
        _cts.Dispose();
        if (_provider is IDisposable disposableProvider)
        {
            disposableProvider.Dispose();
        }
        else
        {
            _icsProvider?.Dispose();
        }
    }
}
