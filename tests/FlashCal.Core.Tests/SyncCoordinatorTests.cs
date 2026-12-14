using System.Net;
using System.Text;
using FlashCal.Core.Models;
using FlashCal.Core.Providers;
using FlashCal.Core.Services;
using FlashCal.Core.Storage;

namespace FlashCal.Core.Tests;

public sealed class SyncCoordinatorTests
{
    private const string SampleIcs = """
        BEGIN:VCALENDAR
        VERSION:2.0
        X-WR-CALNAME:Personal Feed
        BEGIN:VEVENT
        UID:ics-ev-1@example.com
        DTSTART:20261215T100000Z
        DTEND:20261215T110000Z
        SUMMARY:Personal Dentist
        END:VEVENT
        END:VCALENDAR
        """;

    [Fact]
    public async Task IsSyncingIsFalseBeforeStateChangedFiresOnSuccess()
    {
        var dir = CreateTempDir();
        try
        {
            var store = new LocalCacheStore(dir);
            var provider = new ControlledProvider(
                calendars: [new CalendarSourceInfo("cal-1", "Work", true, true)],
                events: [MakeEvent("e1", "cal-1", "Standup", DateTimeOffset.UtcNow.AddHours(1))]);

            using var coord = new SyncCoordinator(store, provider);
            bool? syncingWhenStateChanged = null;
            var statusTrace = new List<bool>();

            coord.StateChanged += () => syncingWhenStateChanged = coord.IsSyncing;
            coord.SyncStatusChanged += (syncing, _) => statusTrace.Add(syncing);

            var snap = await coord.SyncAsync(forceMetadata: true);

            Assert.Single(snap.Events);
            Assert.False(coord.IsSyncing);
            // Regression guard for the exact v1.2.0 stuck-"Syncing..." race condition
            Assert.Equal(false, syncingWhenStateChanged);
            Assert.Equal([true, false], statusTrace);
        }
        finally
        {
            Cleanup(dir);
        }
    }

    [Fact]
    public async Task ManualRefreshWhileSyncRunningReportsAlreadyRunningAndReEmitsStatus()
    {
        var dir = CreateTempDir();
        try
        {
            var store = new LocalCacheStore(dir);
            var gate = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
            var started = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
            var provider = new ControlledProvider(
                calendars: [new CalendarSourceInfo("cal-1", "Work", true, true)],
                events: [MakeEvent("e1", "cal-1", "Review", DateTimeOffset.UtcNow.AddHours(2))],
                onGetEvents: async ct =>
                {
                    started.TrySetResult();
                    await gate.Task.WaitAsync(ct);
                });

            using var coord = new SyncCoordinator(store, provider);
            var statusTrace = new List<bool>();
            coord.SyncStatusChanged += (s, _) => statusTrace.Add(s);

            var firstTask = coord.SyncAsync(forceMetadata: true);
            await started.Task.WaitAsync(TimeSpan.FromSeconds(5));

            var manual = await coord.RequestManualRefreshAsync();
            Assert.False(manual.Started);
            Assert.True(manual.AlreadyRunning);
            Assert.Equal(1, provider.GetEventsCallCount);
            Assert.Equal([true, true], statusTrace);

            gate.TrySetResult();
            await firstTask;

            Assert.False(coord.IsSyncing);
            Assert.Equal([true, true, false], statusTrace);

            // Now that it's idle, manual refresh executes cleanly
            var manual2 = await coord.RequestManualRefreshAsync();
            Assert.True(manual2.Started);
            Assert.False(manual2.AlreadyRunning);
            Assert.Null(manual2.Error);
            Assert.False(coord.IsSyncing);
        }
        finally
        {
            Cleanup(dir);
        }
    }

    [Fact]
    public async Task WatchdogTimeoutClearsIsSyncingAndReleasesLockForNextSync()
    {
        var dir = CreateTempDir();
        try
        {
            var store = new LocalCacheStore(dir);
            int call = 0;
            var provider = new ControlledProvider(
                calendars: [new CalendarSourceInfo("cal-1", "Work", true, true)],
                events: [MakeEvent("e1", "cal-1", "Recovered", DateTimeOffset.UtcNow.AddHours(1))],
                onGetEvents: async ct =>
                {
                    if (Interlocked.Increment(ref call) == 1)
                    {
                        await Task.Delay(Timeout.Infinite, ct);
                    }
                });

            using var coord = new SyncCoordinator(
                store,
                provider,
                fastWatchdog: TimeSpan.FromMilliseconds(120),
                fullWatchdog: TimeSpan.FromMilliseconds(120));

            var timedOutSnap = await coord.SyncAsync(forceMetadata: true);
            Assert.False(coord.IsSyncing);
            Assert.Equal("Sync timed out.", timedOutSnap.LastError);

            // Very next sync acquires lock cleanly and succeeds
            var recovered = await coord.SyncAsync(forceMetadata: false, scope: SyncScope.Fast);
            Assert.False(coord.IsSyncing);
            Assert.Null(recovered.LastError);
            Assert.Single(recovered.Events);
        }
        finally
        {
            Cleanup(dir);
        }
    }

    [Fact]
    public async Task PartialProviderFailurePreservesWorkEnabledCalendarIds()
    {
        var dir = CreateTempDir();
        try
        {
            var store = new LocalCacheStore(dir);
            var settings = new AppSettings
            {
                EnabledCalendarIds = ["cal-work", "ics:home"],
                IcsFeeds = [new IcsFeedConfig { Id = "ics:home", Name = "Home", Url = "https://example.org/home.ics", ColorPreset = "preset4", Enabled = true }]
            };
            await store.SaveSettingsAsync(settings);
            var loaded = store.LoadSettings();

            var failingWorkIq = new ControlledProvider(
                calendars: [],
                events: [],
                throwOnFetch: true);
            using var http = new HttpClient(new StaticIcsHandler(SampleIcs));
            using var ics = new IcsCalendarProvider(() => loaded.IcsFeeds, store.UnprotectFeedUrl, http);
            var composite = new CompositeCalendarProvider(failingWorkIq, ics);

            using var coord = new SyncCoordinator(store, composite, loaded, ics);
            var snap = await coord.SyncAsync(forceMetadata: true);

            Assert.False(coord.IsSyncing);
            Assert.Contains("cal-work", coord.GetEnabledCalendarIdsSnapshot());
            Assert.Contains("ics:home", coord.GetEnabledCalendarIdsSnapshot());
            Assert.NotNull(snap.LastError);
            Assert.Contains("Work IQ", snap.LastError);
        }
        finally
        {
            Cleanup(dir);
        }
    }

    [Fact]
    public async Task AddUpdateRemoveIcsFeedUpdatesSnapshotImmediatelyWithoutCallingWorkIq()
    {
        var dir = CreateTempDir();
        try
        {
            var store = new LocalCacheStore(dir);
            var settings = new AppSettings();
            var workIq = new ControlledProvider(
                calendars: [new CalendarSourceInfo("cal-work", "Work", true, true)],
                events: []);
            using var http = new HttpClient(new StaticIcsHandler(SampleIcs));
            using var ics = new IcsCalendarProvider(() => settings.IcsFeeds, store.UnprotectFeedUrl, http);
            var composite = new CompositeCalendarProvider(workIq, ics);

            using var coord = new SyncCoordinator(store, composite, settings, ics);

            var (ok, feed, _, err) = await coord.AddIcsFeedAsync("https://calendar.google.com/calendar/ical/secret123/basic.ics", null, "preset8");
            Assert.True(ok, err);
            Assert.NotNull(feed);
            Assert.Equal("Personal Feed", feed.Name);
            Assert.Equal(0, workIq.GetEventsCallCount); // Did NOT block on Work IQ!
            Assert.Contains(coord.Snapshot.Calendars, c => c.Id == feed.Id && c.ColorToken == "preset8");

            // Update color immediately reflects in cached calendar
            await coord.UpdateIcsFeedAsync(feed.Id, "My Personal", "preset1", enabled: true);
            Assert.Contains(coord.Snapshot.Calendars, c => c.Id == feed.Id && c.Name == "My Personal" && c.ColorToken == "preset1");

            // Remove drops calendar and events immediately
            await coord.RemoveIcsFeedAsync(feed.Id);
            Assert.DoesNotContain(coord.Snapshot.Calendars, c => c.Id == feed.Id);
            Assert.DoesNotContain(coord.Snapshot.Events, e => e.CalendarId == feed.Id);
            Assert.Empty(coord.GetIcsFeedsSnapshot());
        }
        finally
        {
            Cleanup(dir);
        }
    }

    [Fact]
    public async Task RsvpRevertsOptimisticUpdateWhenProviderFails()
    {
        var dir = CreateTempDir();
        try
        {
            var store = new LocalCacheStore(dir);
            var ev = MakeEvent("ev-rsvp", "cal-1", "Client Call", DateTimeOffset.UtcNow.AddHours(3), response: "notResponded");
            var provider = new ControlledProvider(
                calendars: [new CalendarSourceInfo("cal-1", "Work", true, true)],
                events: [ev],
                throwOnRsvp: true);

            using var coord = new SyncCoordinator(store, provider);
            await coord.SyncAsync(forceMetadata: true);

            var observedResponses = new List<string>();
            coord.StateChanged += () =>
            {
                var cur = coord.Snapshot.Events.FirstOrDefault(e => e.Id == "ev-rsvp");
                if (cur is not null) observedResponses.Add(cur.ResponseStatus);
            };

            var (ok, err) = await coord.RespondToEventAsync("ev-rsvp", RsvpAction.Accept);

            Assert.False(ok);
            Assert.NotNull(err);
            Assert.Equal(["accepted", "notResponded"], observedResponses);
            Assert.Equal("notResponded", Assert.Single(coord.Snapshot.Events).ResponseStatus);
        }
        finally
        {
            Cleanup(dir);
        }
    }

    [Fact]
    public async Task ManualRefreshKeepsFastSevenDayWindowEvenWhenMetadataRefreshes()
    {
        var dir = CreateTempDir();
        try
        {
            var store = new LocalCacheStore(dir);
            var cached = new SyncSnapshot(
                DateTimeOffset.UtcNow.AddMinutes(-20),
                [new CalendarSourceInfo("cal-1", "Work", true, true)],
                [],
                [MakeEvent("e-far", "cal-1", "Next Month", DateTimeOffset.UtcNow.AddDays(20))]);
            await store.SaveCacheAsync(cached);

            TimeSpan? observedSpan = null;
            var provider = new ControlledProvider(
                calendars: [new CalendarSourceInfo("cal-1", "Work", true, true)],
                events: [MakeEvent("e-today", "cal-1", "Today Standup", DateTimeOffset.UtcNow.AddHours(1))],
                onGetEventsWindow: (s, e) => observedSpan = e - s);

            using var coord = new SyncCoordinator(store, provider);
            var res = await coord.RequestManualRefreshAsync();

            Assert.True(res.Started);
            Assert.False(res.AlreadyRunning);
            Assert.NotNull(observedSpan);
            // [-1d, +7d] = 8 days, NOT 42-day Full crawl!
            Assert.Equal(8, (int)Math.Round(observedSpan!.Value.TotalDays));
            // Far-future cached event outside the 8-day window is preserved
            Assert.Contains(coord.Snapshot.Events, e => e.Id == "e-far");
            Assert.Contains(coord.Snapshot.Events, e => e.Id == "e-today");
        }
        finally
        {
            Cleanup(dir);
        }
    }

    private static string CreateTempDir()
    {
        var dir = Path.Combine(Path.GetTempPath(), "FlashCalCoordTests_" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(dir);
        return dir;
    }

    private static void Cleanup(string dir)
    {
        if (Directory.Exists(dir))
        {
            Directory.Delete(dir, true);
        }
    }

    private static CalendarEvent MakeEvent(string id, string calId, string title, DateTimeOffset start, string response = "accepted") =>
        new(
            Id: id,
            CalendarId: calId,
            SeriesMasterId: null,
            Title: title,
            StartUtc: start,
            EndUtc: start.AddMinutes(30),
            IsAllDay: false,
            IsCancelled: false,
            IsRecurring: false,
            ShowAs: "busy",
            ResponseStatus: response,
            Location: string.Empty,
            OrganizerName: string.Empty,
            OrganizerEmail: string.Empty,
            Attendees: [],
            Categories: [],
            ColorPreset: "default",
            JoinUrl: null,
            TeamsDeepLink: null,
            IsOnlineMeeting: false,
            WebLink: null);

    private sealed class StaticIcsHandler(string content) : HttpMessageHandler
    {
        protected override Task<HttpResponseMessage> SendAsync(HttpRequestMessage request, CancellationToken cancellationToken) =>
            Task.FromResult(new HttpResponseMessage(HttpStatusCode.OK)
            {
                Content = new StringContent(content, Encoding.UTF8, "text/calendar")
            });
    }

    private sealed class ControlledProvider(
        IReadOnlyList<CalendarSourceInfo> calendars,
        IReadOnlyList<CalendarEvent> events,
        Func<CancellationToken, Task>? onGetEvents = null,
        Action<DateTimeOffset, DateTimeOffset>? onGetEventsWindow = null,
        bool throwOnFetch = false,
        bool throwOnRsvp = false) : ICalendarProvider
    {
        private int _getEventsCalls;
        public int GetEventsCallCount => _getEventsCalls;
        public string ProviderId => "workiq";
        public string DisplayName => "Work IQ CLI";
        public bool SupportsWrite => true;

        public Task<bool> IsAvailableAsync(CancellationToken ct = default) => Task.FromResult(true);

        public Task<IReadOnlyList<CalendarSourceInfo>> GetCalendarsAsync(CancellationToken ct = default)
        {
            if (throwOnFetch) throw new InvalidOperationException("Simulated Work IQ outage");
            return Task.FromResult(calendars);
        }

        public Task<IReadOnlyList<CalendarCategory>> GetCategoriesAsync(CancellationToken ct = default) =>
            Task.FromResult<IReadOnlyList<CalendarCategory>>([]);

        public async Task<IReadOnlyList<CalendarEvent>> GetEventsAsync(
            DateTimeOffset startUtc,
            DateTimeOffset endUtc,
            IReadOnlyCollection<string>? calendarIds = null,
            IReadOnlyDictionary<string, string>? categoryPresetMap = null,
            CancellationToken ct = default)
        {
            Interlocked.Increment(ref _getEventsCalls);
            onGetEventsWindow?.Invoke(startUtc, endUtc);
            if (onGetEvents is not null)
            {
                await onGetEvents(ct).ConfigureAwait(false);
            }

            if (throwOnFetch) throw new InvalidOperationException("Simulated Work IQ outage");
            return events;
        }

        public Task RespondToEventAsync(string eventId, RsvpAction action, bool sendResponse = true, CancellationToken ct = default)
        {
            if (throwOnRsvp) throw new InvalidOperationException("Simulated RSVP failure");
            return Task.CompletedTask;
        }

        public Task<CalendarEvent?> CreateEventAsync(CreateEventRequest request, CancellationToken ct = default) =>
            Task.FromResult<CalendarEvent?>(null);
    }
}
