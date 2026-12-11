using FlashCal.Core.Models;
using FlashCal.Core.Services;

namespace FlashCal.Core.Tests;

public sealed class TimelineLayoutEngineTests
{
    private static CalendarEvent MakeEvent(
        string id,
        string title,
        string startIso,
        string endIso,
        bool isAllDay = false,
        bool isCancelled = false,
        string responseStatus = "accepted",
        string? joinUrl = null) =>
        new(
            Id: id,
            CalendarId: "default",
            SeriesMasterId: null,
            Title: title,
            StartUtc: DateTimeOffset.Parse(startIso),
            EndUtc: DateTimeOffset.Parse(endIso),
            IsAllDay: isAllDay,
            IsCancelled: isCancelled,
            IsRecurring: false,
            ShowAs: "busy",
            ResponseStatus: responseStatus,
            Location: string.Empty,
            OrganizerName: "Alex Rivera",
            OrganizerEmail: "alex@contoso.example",
            Attendees: [],
            Categories: [],
            ColorPreset: "default",
            JoinUrl: joinUrl,
            TeamsDeepLink: MeetingLinkResolver.ToTeamsDeepLink(joinUrl),
            IsOnlineMeeting: joinUrl is not null,
            WebLink: null);

    [Fact]
    public void BuildDayLayout_AssignsSideBySideLanesForOverlappingMeetings()
    {
        var events = new[]
        {
            MakeEvent("e1", "Architecture review", "2026-12-11T09:00:00Z", "2026-12-11T10:30:00Z"),
            MakeEvent("e2", "Partner sync", "2026-12-11T09:30:00Z", "2026-12-11T10:00:00Z"),
            MakeEvent("e3", "Follow-up", "2026-12-11T10:00:00Z", "2026-12-11T10:30:00Z"),
            MakeEvent("e4", "Standalone afternoon", "2026-12-11T14:00:00Z", "2026-12-11T15:00:00Z")
        };

        var result = TimelineLayoutEngine.BuildDayLayout(new DateOnly(2026, 12, 11), events, TimeZoneInfo.Utc);

        Assert.Empty(result.AllDayEvents);
        Assert.Equal(4, result.TimedEvents.Count);

        var e1 = result.TimedEvents.Single(x => x.Event.Id == "e1");
        var e2 = result.TimedEvents.Single(x => x.Event.Id == "e2");
        var e3 = result.TimedEvents.Single(x => x.Event.Id == "e3");
        var e4 = result.TimedEvents.Single(x => x.Event.Id == "e4");

        Assert.Equal(2, e1.LaneCount);
        Assert.Equal(0, e1.LaneIndex);
        Assert.Equal(1, e2.LaneIndex);
        Assert.Equal(1, e3.LaneIndex);
        Assert.Equal(1, e4.LaneCount);
        Assert.Equal(0, e4.LaneIndex);
    }

    [Fact]
    public void BuildDayLayout_SeparatesAllDayAndDropsCancelled()
    {
        var events = new[]
        {
            MakeEvent("a1", "Company Holiday", "2026-12-11T00:00:00Z", "2026-12-12T00:00:00Z", isAllDay: true),
            MakeEvent("c1", "Cancelled sync", "2026-12-11T11:00:00Z", "2026-12-11T11:30:00Z", isCancelled: true),
            MakeEvent("d1", "Declined call", "2026-12-11T12:00:00Z", "2026-12-11T12:30:00Z", responseStatus: "declined")
        };

        var withDeclined = TimelineLayoutEngine.BuildDayLayout(new DateOnly(2026, 12, 11), events, TimeZoneInfo.Utc, includeDeclined: true);
        Assert.Single(withDeclined.AllDayEvents);
        Assert.Single(withDeclined.TimedEvents);
        Assert.Equal("d1", withDeclined.TimedEvents[0].Event.Id);

        var withoutDeclined = TimelineLayoutEngine.BuildDayLayout(new DateOnly(2026, 12, 11), events, TimeZoneInfo.Utc, includeDeclined: false);
        Assert.Empty(withoutDeclined.TimedEvents);
    }

    [Fact]
    public void FindContextualNextMeeting_ReturnsNullOutside15MinWindow()
    {
        var now = DateTimeOffset.Parse("2026-12-11T09:00:00Z");
        var events = new[]
        {
            MakeEvent("e1", "Later meeting", "2026-12-11T10:30:00Z", "2026-12-11T11:00:00Z"),
            MakeEvent("e2", "Declined soon", "2026-12-11T09:05:00Z", "2026-12-11T09:30:00Z", responseStatus: "declined")
        };

        var next = TimelineLayoutEngine.FindContextualNextMeeting(events, now, leadWindowMinutes: 15);
        Assert.Null(next);
    }

    [Fact]
    public void FindContextualNextMeeting_ReturnsUpcomingAndLivePrioritizingJoinable()
    {
        var now = DateTimeOffset.Parse("2026-12-11T09:50:00Z");
        var join = "https://teams.microsoft.com/l/meetup-join/19%3ameeting_abc/0?context=%7b%7d";
        var events = new[]
        {
            MakeEvent("e1", "Focus block", "2026-12-11T09:00:00Z", "2026-12-11T11:00:00Z"),
            MakeEvent("e2", "Customer call", "2026-12-11T09:54:00Z", "2026-12-11T10:30:00Z", joinUrl: join)
        };

        var next = TimelineLayoutEngine.FindContextualNextMeeting(events, now, leadWindowMinutes: 15);
        Assert.NotNull(next);
        Assert.Equal("e2", next.Event.Id);
        Assert.False(next.IsLive);
        Assert.Equal(4, next.MinutesUntilStart);

        var during = TimelineLayoutEngine.FindContextualNextMeeting(events, DateTimeOffset.Parse("2026-12-11T10:00:00Z"));
        Assert.NotNull(during);
        Assert.Equal("e2", during.Event.Id);
        Assert.True(during.IsLive);
    }
}
