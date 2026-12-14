using FlashCal.Core.Models;
using FlashCal.Core.Services;

namespace FlashCal.Core.Tests;

public sealed class FreeSlotsCalculatorTests
{
    [Fact]
    public void ComputesMergedBusySlotsAcrossWorkAndIcsIgnoringDeclinedAndFree()
    {
        var tz = TimeZoneInfo.Utc;
        var now = DateTimeOffset.Parse("2026-12-11T08:10:00Z"); // before workday start
        var date = new DateOnly(2026, 12, 11);

        var events = new List<CalendarEvent>
        {
            MakeEvent("w1", "cal-work", "2026-12-11T09:00:00Z", "2026-12-11T10:30:00Z", "busy", "accepted"),
            MakeEvent("ics1", "ics:home", "2026-12-11T10:00:00Z", "2026-12-11T11:30:00Z", "busy", "none"), // overlaps w1 -> merged 09:00-11:30
            MakeEvent("short-gap-blocker", "cal-work", "2026-12-11T11:45:00Z", "2026-12-11T13:00:00Z", "busy", "accepted"), // 15m gap < 30m min -> skipped
            MakeEvent("declined", "cal-work", "2026-12-11T14:00:00Z", "2026-12-11T15:00:00Z", "busy", "declined"), // ignored
            MakeEvent("free-evt", "cal-work", "2026-12-11T15:00:00Z", "2026-12-11T16:00:00Z", "free", "accepted"), // ignored
            MakeEvent("holiday", "cal-holidays", "2026-12-11T00:00:00Z", "2026-12-12T00:00:00Z", "free", "none", isAllDay: true) // free all-day -> ignored
        };

        var days = FreeSlotsCalculator.Compute(
            events,
            ["cal-work", "ics:home", "cal-holidays"],
            date,
            dayCount: 1,
            now,
            tz,
            new FreeSlotsOptions(WorkdayStartHour: 9, WorkdayEndHour: 18, MinSlotMinutes: 30));

        var day = Assert.Single(days);
        var slot = Assert.Single(day.Slots);
        Assert.Equal(TimeSpan.FromHours(13), slot.StartLocal.TimeOfDay);
        Assert.Equal(TimeSpan.FromHours(18), slot.EndLocal.TimeOfDay);

        var formattedFr = FreeSlotsCalculator.Format(days, tz, "fr");
        Assert.Contains("Disponibilités", formattedFr);
        Assert.Contains("13:00-18:00", formattedFr);

        var formattedEn = FreeSlotsCalculator.Format(days, tz, "en");
        Assert.Contains("Availability", formattedEn);
        Assert.Contains("13:00-18:00", formattedEn);
    }

    [Fact]
    public void ClipsPastTimeOnTodayAndSkipsWeekendsInMultiDayMode()
    {
        var tz = TimeZoneInfo.Utc;
        // Friday 11 Dec 2026 at 14:07 -> rounds up to 14:15
        var now = DateTimeOffset.Parse("2026-12-11T14:07:00Z");
        var oofMonday = MakeEvent("oof", "cal-work", "2026-12-14T00:00:00Z", "2026-12-15T00:00:00Z", "oof", "organizer", isAllDay: true);

        var days = FreeSlotsCalculator.Compute(
            [oofMonday],
            ["cal-work"],
            new DateOnly(2026, 12, 11),
            dayCount: 3,
            now,
            tz,
            new FreeSlotsOptions(9, 18, 30, SkipWeekends: true));

        // Fri 11, Mon 14 (OOF blocked -> 0 slots), Tue 15 (full 09:00-18:00)
        Assert.Equal([new DateOnly(2026, 12, 11), new DateOnly(2026, 12, 14), new DateOnly(2026, 12, 15)], days.Select(d => d.Date).ToArray());
        Assert.Equal(new TimeSpan(14, 15, 0), Assert.Single(days[0].Slots).StartLocal.TimeOfDay);
        Assert.Empty(days[1].Slots);
        Assert.Equal(new TimeSpan(9, 0, 0), Assert.Single(days[2].Slots).StartLocal.TimeOfDay);
    }

    [Fact]
    public void FormatsUkTimeZoneCorrectlyInWinterAndSummer()
    {
        var london = TimeZoneInfo.FindSystemTimeZoneById("GMT Standard Time");
        var winter = new DateTimeOffset(2026, 12, 11, 10, 0, 0, TimeSpan.Zero);
        var summer = new DateTimeOffset(2026, 7, 15, 10, 0, 0, TimeSpan.FromHours(1));

        Assert.Equal("GMT", FreeSlotsCalculator.FormatTimeZoneLabel(london, winter));
        Assert.Equal("BST", FreeSlotsCalculator.FormatTimeZoneLabel(london, summer));
    }

    [Fact]
    public void WorkingElsewhereAllDayBannerDoesNotBlockFreeSlots()
    {
        var events = new[]
        {
            MakeEvent("remote", "cal-work", "2026-12-17T00:00:00Z", "2026-12-18T00:00:00Z", "workingElsewhere", "accepted", isAllDay: true),
            MakeEvent("meeting", "cal-work", "2026-12-17T10:00:00Z", "2026-12-17T11:00:00Z", "busy", "accepted")
        };

        var days = FreeSlotsCalculator.Compute(
            events,
            ["cal-work"],
            new DateOnly(2026, 12, 17),
            dayCount: 1,
            nowUtc: DateTimeOffset.Parse("2026-12-17T08:00:00Z"),
            timeZone: TimeZoneInfo.Utc);

        var day = Assert.Single(days);
        Assert.Equal(2, day.Slots.Count);
        Assert.Equal(9, day.Slots[0].StartLocal.Hour);
        Assert.Equal(10, day.Slots[0].EndLocal.Hour);
        Assert.Equal(11, day.Slots[1].StartLocal.Hour);
        Assert.Equal(18, day.Slots[1].EndLocal.Hour);

        Assert.StartsWith("Availability (UTC):", FreeSlotsCalculator.Format(days, TimeZoneInfo.Utc, "en"));
        Assert.StartsWith("Disponibilités (UTC) :", FreeSlotsCalculator.Format(days, TimeZoneInfo.Utc, "fr"));
        Assert.StartsWith("Disponibilidad (UTC):", FreeSlotsCalculator.Format(days, TimeZoneInfo.Utc, "es"));
        Assert.StartsWith("Beschikbaarheid (UTC):", FreeSlotsCalculator.Format(days, TimeZoneInfo.Utc, "nl"));
        Assert.StartsWith("Disponibilidade (UTC):", FreeSlotsCalculator.Format(days, TimeZoneInfo.Utc, "pt"));
    }

    private static CalendarEvent MakeEvent(
        string id,
        string calId,
        string startIso,
        string endIso,
        string showAs,
        string response,
        bool isAllDay = false) =>
        new(
            Id: id,
            CalendarId: calId,
            SeriesMasterId: null,
            Title: id,
            StartUtc: DateTimeOffset.Parse(startIso),
            EndUtc: DateTimeOffset.Parse(endIso),
            IsAllDay: isAllDay,
            IsCancelled: false,
            IsRecurring: false,
            ShowAs: showAs,
            ResponseStatus: response,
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
