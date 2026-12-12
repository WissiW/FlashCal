using FlashCal.Core.Models;
using FlashCal.Core.Services;

namespace FlashCal.Core.Tests;

public sealed class EventWindowMergerTests
{
    [Fact]
    public void ReplacesEventsInsideWindowAndPreservesEventsOutsideWindow()
    {
        var existing = new List<CalendarEvent>
        {
            MakeEvent("old-past", "cal-1", "2026-12-08T09:00:00Z", "2026-12-08T10:00:00Z", "Past week"),
            MakeEvent("deleted-in-win", "cal-1", "2026-12-11T10:00:00Z", "2026-12-11T11:00:00Z", "Cancelled away"),
            MakeEvent("updated-in-win", "cal-1", "2026-12-11T14:00:00Z", "2026-12-11T15:00:00Z", "Old title"),
            MakeEvent("future-keep", "cal-1", "2026-12-22T09:00:00Z", "2026-12-22T10:00:00Z", "Next week"),
            MakeEvent("other-cal", "ics:home", "2026-12-11T12:00:00Z", "2026-12-11T13:00:00Z", "Personal untouched")
        };

        var fresh = new List<CalendarEvent>
        {
            MakeEvent("updated-in-win", "cal-1", "2026-12-11T14:00:00Z", "2026-12-11T15:00:00Z", "New title"),
            MakeEvent("brand-new", "cal-1", "2026-12-12T09:00:00Z", "2026-12-12T09:30:00Z", "Added meeting")
        };

        var winStart = DateTimeOffset.Parse("2026-12-10T00:00:00Z");
        var winEnd = DateTimeOffset.Parse("2026-12-15T00:00:00Z");

        var merged = EventWindowMerger.MergeWindow(existing, fresh, winStart, winEnd, ["cal-1"]);

        Assert.Equal(5, merged.Count);
        Assert.Contains(merged, e => e.Id == "old-past");
        Assert.Contains(merged, e => e.Id == "future-keep");
        Assert.Contains(merged, e => e.Id == "other-cal");
        Assert.Contains(merged, e => e.Id == "brand-new");
        Assert.DoesNotContain(merged, e => e.Id == "deleted-in-win");
        Assert.Equal("New title", Assert.Single(merged, e => e.Id == "updated-in-win").Title);
    }

    private static CalendarEvent MakeEvent(string id, string calId, string startIso, string endIso, string title) =>
        new(
            Id: id,
            CalendarId: calId,
            SeriesMasterId: null,
            Title: title,
            StartUtc: DateTimeOffset.Parse(startIso),
            EndUtc: DateTimeOffset.Parse(endIso),
            IsAllDay: false,
            IsCancelled: false,
            IsRecurring: false,
            ShowAs: "busy",
            ResponseStatus: "accepted",
            Location: "",
            OrganizerName: "",
            OrganizerEmail: "",
            Attendees: [],
            Categories: [],
            ColorPreset: "default",
            JoinUrl: null,
            TeamsDeepLink: null,
            IsOnlineMeeting: false,
            WebLink: null);
}
