using FlashCal.Core.Models;
using FlashCal.Core.Services;

namespace FlashCal.Core.Tests;

public sealed class TrayTooltipFormatterTests
{
    [Fact]
    public void FormatsLiveUpcomingAndClearStatesWithin63CharWin32Limit()
    {
        var now = DateTimeOffset.Parse("2026-12-11T13:50:00Z");
        var tz = TimeZoneInfo.Utc;

        var longTitle = "Extremely Long Executive Architecture Review Meeting With Many Stakeholders Across UKI";
        var upcoming = MakeEvent("u1", "cal-1", "2026-12-11T14:00:00Z", "2026-12-11T15:00:00Z", longTitle);
        var tipUp = TrayTooltipFormatter.Format([upcoming], ["cal-1"], now, tz, "fr");
        Assert.True(tipUp.Length <= TrayTooltipFormatter.MaxWinFormsNotifyIconTextLength);
        Assert.StartsWith("FlashCal · 14:00 (10m) ", tipUp);
        Assert.EndsWith("…", tipUp);

        var live = MakeEvent("l1", "cal-1", "2026-12-11T13:30:00Z", "2026-12-11T14:30:00Z", "Weekly Sync");
        var tipLiveEn = TrayTooltipFormatter.Format([live], ["cal-1"], now, tz, "en");
        Assert.Equal("FlashCal · Live: Weekly Sync", tipLiveEn);

        var tipLiveEs = TrayTooltipFormatter.Format([live], ["cal-1"], now, tz, "es");
        Assert.Equal("FlashCal · En curso: Weekly Sync", tipLiveEs);

        var tipLiveNl = TrayTooltipFormatter.Format([live], ["cal-1"], now, tz, "nl");
        Assert.Equal("FlashCal · Bezig: Weekly Sync", tipLiveNl);

        var tipLivePt = TrayTooltipFormatter.Format([live], ["cal-1"], now, tz, "pt");
        Assert.Equal("FlashCal · Em curso: Weekly Sync", tipLivePt);

        var tipClearFr = TrayTooltipFormatter.Format([], ["cal-1"], now, tz, "fr");
        Assert.Equal("FlashCal · Aucun autre RDV", tipClearFr);

        var tipClearEn = TrayTooltipFormatter.Format([], ["cal-1"], now, tz, "en");
        Assert.Equal("FlashCal · Clear for today", tipClearEn);

        var tipClearEs = TrayTooltipFormatter.Format([], ["cal-1"], now, tz, "es");
        Assert.Equal("FlashCal · Sin más reuniones", tipClearEs);

        var tipClearNl = TrayTooltipFormatter.Format([], ["cal-1"], now, tz, "nl");
        Assert.Equal("FlashCal · Geen afspraken meer", tipClearNl);

        var tipClearPt = TrayTooltipFormatter.Format([], ["cal-1"], now, tz, "pt");
        Assert.Equal("FlashCal · Sem mais reuniões", tipClearPt);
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
