using System.Net;
using System.Text;
using FlashCal.Core.Models;
using FlashCal.Core.Providers;

namespace FlashCal.Core.Tests;

public sealed class CompositeCalendarProviderTests
{
    private const string MinimalIcs = """
        BEGIN:VCALENDAR
        VERSION:2.0
        X-WR-CALNAME:Home
        BEGIN:VEVENT
        UID:home-1@example.com
        DTSTART:20261214T120000Z
        DTEND:20261214T130000Z
        SUMMARY:School Pickup
        END:VEVENT
        END:VCALENDAR
        """;

    [Fact]
    public async Task PureIcsModeWorksWithoutWorkIqInstalled()
    {
        var workIq = new FakeWorkIqProvider(available: false);
        var feeds = new List<IcsFeedConfig>
        {
            new() { Id = "ics:home", Name = "Home", Url = "https://example.org/home.ics", ColorPreset = "preset4", Enabled = true }
        };
        using var http = new HttpClient(new SimpleIcsHandler(MinimalIcs));
        using var ics = new IcsCalendarProvider(() => feeds, f => f.Url, http);
        var composite = new CompositeCalendarProvider(workIq, ics);

        Assert.True(await composite.IsAvailableAsync());
        Assert.Equal("ICS", composite.DisplayName);
        Assert.False(composite.SupportsWrite);

        var cals = await composite.GetCalendarsAsync();
        Assert.Single(cals);
        Assert.Equal("ics:home", cals[0].Id);
        Assert.Equal("ics", cals[0].ProviderId);

        var events = await composite.GetEventsAsync(
            new DateTimeOffset(2026, 12, 13, 0, 0, 0, TimeSpan.Zero),
            new DateTimeOffset(2026, 12, 16, 0, 0, 0, TimeSpan.Zero));
        var ev = Assert.Single(events);
        Assert.Equal("School Pickup", ev.Title);
    }

    [Fact]
    public async Task MergesWorkIqAndIcsEventsAndProtectsReadOnlyWrites()
    {
        var workEvent = new CalendarEvent(
            Id: "work-evt-1",
            CalendarId: "cal-work",
            SeriesMasterId: null,
            Title: "Work Review",
            StartUtc: new DateTimeOffset(2026, 12, 14, 9, 0, 0, TimeSpan.Zero),
            EndUtc: new DateTimeOffset(2026, 12, 14, 10, 0, 0, TimeSpan.Zero),
            IsAllDay: false,
            IsCancelled: false,
            IsRecurring: false,
            ShowAs: "busy",
            ResponseStatus: "accepted",
            Location: "Teams",
            OrganizerName: "Manager",
            OrganizerEmail: "mgr@example.com",
            Attendees: [],
            Categories: [],
            ColorPreset: "default",
            JoinUrl: null,
            TeamsDeepLink: null,
            IsOnlineMeeting: false,
            WebLink: null);

        var workIq = new FakeWorkIqProvider(
            available: true,
            calendars: [new CalendarSourceInfo("cal-work", "Calendar", true, true)],
            events: [workEvent]);

        var feeds = new List<IcsFeedConfig>
        {
            new() { Id = "ics:home", Name = "Home", Url = "https://example.org/home.ics", ColorPreset = "preset8", Enabled = true }
        };
        using var http = new HttpClient(new SimpleIcsHandler(MinimalIcs));
        using var ics = new IcsCalendarProvider(() => feeds, f => f.Url, http);
        var composite = new CompositeCalendarProvider(workIq, ics);

        Assert.True(await composite.IsAvailableAsync());
        Assert.Equal("Work IQ + ICS", composite.DisplayName);
        Assert.True(composite.SupportsWrite);

        var cals = await composite.GetCalendarsAsync();
        Assert.Equal(2, cals.Count);

        var merged = await composite.GetEventsAsync(
            new DateTimeOffset(2026, 12, 13, 0, 0, 0, TimeSpan.Zero),
            new DateTimeOffset(2026, 12, 16, 0, 0, 0, TimeSpan.Zero),
            ["cal-work", "ics:home"]);
        Assert.Equal(["Work Review", "School Pickup"], merged.Select(e => e.Title).ToArray());

        // ICS RSVP blocked, Work IQ RSVP routed
        await Assert.ThrowsAsync<NotSupportedException>(() => composite.RespondToEventAsync("ics:home::abc", RsvpAction.Accept));
        await composite.RespondToEventAsync("work-evt-1", RsvpAction.Accept);
        Assert.Equal("work-evt-1", workIq.LastRsvpEventId);
    }

    [Fact]
    public async Task PreservesIcsEventsWhenWorkIqFails()
    {
        var workIq = new FakeWorkIqProvider(available: true, throwOnFetch: true);
        var feeds = new List<IcsFeedConfig>
        {
            new() { Id = "ics:home", Name = "Home", Url = "https://example.org/home.ics", ColorPreset = "preset4", Enabled = true }
        };
        using var http = new HttpClient(new SimpleIcsHandler(MinimalIcs));
        using var ics = new IcsCalendarProvider(() => feeds, f => f.Url, http);
        var composite = new CompositeCalendarProvider(workIq, ics);

        var cals = await composite.GetCalendarsAsync();
        Assert.Single(cals);
        Assert.NotEmpty(composite.LastWarnings);

        var events = await composite.GetEventsAsync(
            new DateTimeOffset(2026, 12, 13, 0, 0, 0, TimeSpan.Zero),
            new DateTimeOffset(2026, 12, 16, 0, 0, 0, TimeSpan.Zero),
            ["cal-work", "ics:home"]);
        Assert.Single(events);
        Assert.Equal("School Pickup", events[0].Title);
        Assert.NotEmpty(composite.LastWarnings);
    }

    private sealed class SimpleIcsHandler(string icsText) : HttpMessageHandler
    {
        protected override Task<HttpResponseMessage> SendAsync(HttpRequestMessage request, CancellationToken cancellationToken) =>
            Task.FromResult(new HttpResponseMessage(HttpStatusCode.OK)
            {
                Content = new StringContent(icsText, Encoding.UTF8, "text/calendar")
            });
    }

    private sealed class FakeWorkIqProvider(
        bool available,
        IReadOnlyList<CalendarSourceInfo>? calendars = null,
        IReadOnlyList<CalendarEvent>? events = null,
        bool throwOnFetch = false) : ICalendarProvider
    {
        public string ProviderId => "workiq";
        public string DisplayName => "Work IQ CLI";
        public bool SupportsWrite => true;
        public string? LastRsvpEventId { get; private set; }

        public Task<bool> IsAvailableAsync(CancellationToken ct = default) => Task.FromResult(available);

        public Task<IReadOnlyList<CalendarSourceInfo>> GetCalendarsAsync(CancellationToken ct = default)
        {
            if (throwOnFetch) throw new InvalidOperationException("Simulated Work IQ failure");
            return Task.FromResult(calendars ?? []);
        }

        public Task<IReadOnlyList<CalendarCategory>> GetCategoriesAsync(CancellationToken ct = default) =>
            Task.FromResult<IReadOnlyList<CalendarCategory>>([]);

        public Task<IReadOnlyList<CalendarEvent>> GetEventsAsync(
            DateTimeOffset startUtc,
            DateTimeOffset endUtc,
            IReadOnlyCollection<string>? calendarIds = null,
            IReadOnlyDictionary<string, string>? categoryPresetMap = null,
            CancellationToken ct = default)
        {
            if (throwOnFetch) throw new InvalidOperationException("Simulated Work IQ failure");
            return Task.FromResult(events ?? []);
        }

        public Task RespondToEventAsync(string eventId, RsvpAction action, bool sendResponse = true, CancellationToken ct = default)
        {
            LastRsvpEventId = eventId;
            return Task.CompletedTask;
        }

        public Task<CalendarEvent?> CreateEventAsync(CreateEventRequest request, CancellationToken ct = default) =>
            Task.FromResult<CalendarEvent?>(null);
    }
}
