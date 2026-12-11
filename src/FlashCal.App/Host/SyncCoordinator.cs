using FlashCal.Core.Models;
using FlashCal.Core.Providers;
using FlashCal.Core.Storage;

namespace FlashCal.App.Host;

internal sealed class SyncCoordinator : IDisposable
{
    private readonly LocalCacheStore _store;
    private readonly ICalendarProvider _provider;
    private readonly SemaphoreSlim _syncLock = new(1, 1);
    private readonly CancellationTokenSource _cts = new();
    private System.Threading.Timer? _periodicTimer;
    private DateTimeOffset _lastMetadataSyncUtc = DateTimeOffset.MinValue;

    public AppSettings Settings { get; private set; }
    public SyncSnapshot Snapshot { get; private set; }
    public bool IsSyncing { get; private set; }
    public string ProviderDisplayName => _provider.DisplayName;

    public event Action? StateChanged;
    public event Action<bool, string?>? SyncStatusChanged;

    public SyncCoordinator(LocalCacheStore store, ICalendarProvider provider)
    {
        _store = store;
        _provider = provider;
        Settings = _store.LoadSettings();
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

            var calendars = Snapshot.Calendars;
            var categories = Snapshot.Categories;

            if (forceMetadata || calendars.Count == 0 || (DateTimeOffset.UtcNow - _lastMetadataSyncUtc).TotalMinutes >= 30)
            {
                calendars = await _provider.GetCalendarsAsync(token).ConfigureAwait(false);
                categories = await _provider.GetCategoriesAsync(token).ConfigureAwait(false);
                _lastMetadataSyncUtc = DateTimeOffset.UtcNow;

                if (Settings.EnabledCalendarIds.Count == 0 && calendars.Count > 0)
                {
                    var def = calendars.FirstOrDefault(c => c.IsDefault) ?? calendars[0];
                    Settings.EnabledCalendarIds = [def.Id];
                    await _store.SaveSettingsAsync(Settings, token).ConfigureAwait(false);
                }
            }

            var catMap = categories.ToDictionary(
                c => c.Name,
                c => c.ColorPreset,
                StringComparer.OrdinalIgnoreCase);

            var targetCalIds = Settings.EnabledCalendarIds.Count > 0
                ? Settings.EnabledCalendarIds
                : calendars.Where(c => c.IsDefault).Select(c => c.Id).ToList();

            var nowUtc = DateTimeOffset.UtcNow;
            var windowStart = new DateTimeOffset(nowUtc.UtcDateTime.Date.AddDays(-7), TimeSpan.Zero);
            var windowEnd = new DateTimeOffset(nowUtc.UtcDateTime.Date.AddDays(35), TimeSpan.Zero);

            var events = await _provider.GetEventsAsync(windowStart, windowEnd, targetCalIds, catMap, token)
                .ConfigureAwait(false);

            Snapshot = new SyncSnapshot(
                DateTimeOffset.UtcNow,
                calendars,
                categories,
                events,
                LastError: null);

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

    public void Dispose()
    {
        _cts.Cancel();
        _periodicTimer?.Dispose();
        _syncLock.Dispose();
        _cts.Dispose();
    }
}
