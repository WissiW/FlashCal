using System.Net;
using System.Net.Http.Headers;
using System.Text;
using FlashCal.Core.Models;
using FlashCal.Core.Providers;

namespace FlashCal.Core.Tests;

public sealed class IcsCalendarProviderTests
{
    private const string SampleIcs = """
        BEGIN:VCALENDAR
        VERSION:2.0
        PRODID:-//FlashCal Tests//EN
        X-WR-CALNAME:Personal Google
        BEGIN:VEVENT
        UID:evt-single-1@example.com
        DTSTART:20261214T090000Z
        DTEND:20261214T100000Z
        SUMMARY:Dentist Visit
        LOCATION:Dublin Dental
        ORGANIZER;CN=Dr. Smith:mailto:smith@example.com
        ATTENDEE;CN=Alice;PARTSTAT=ACCEPTED;ROLE=REQ-PARTICIPANT:mailto:alice@example.com
        ATTENDEE;CN=Bob;PARTSTAT=TENTATIVE;ROLE=OPT-PARTICIPANT:mailto:bob@example.com
        CATEGORIES:Health,Personal
        END:VEVENT
        BEGIN:VEVENT
        UID:evt-allday-1@example.com
        DTSTART;VALUE=DATE:20261215
        DTEND;VALUE=DATE:20261217
        SUMMARY:Winter Trip
        TRANSP:TRANSPARENT
        END:VEVENT
        BEGIN:VEVENT
        UID:evt-recur-1@example.com
        DTSTART;TZID=Europe/Paris:20261214T180000
        DTEND;TZID=Europe/Paris:20261214T190000
        RRULE:FREQ=DAILY;COUNT=3
        EXDATE;TZID=Europe/Paris:20261215T180000
        SUMMARY:Family Standup
        X-GOOGLE-CONFERENCE:https://meet.google.com/abc-defg-hij
        STATUS:TENTATIVE
        END:VEVENT
        BEGIN:VEVENT
        UID:evt-teams-1@example.com
        DTSTART:20261216T140000Z
        DTEND:20261216T143000Z
        SUMMARY:Partner Sync
        DESCRIPTION:Join here: <https://teams.microsoft.com/l/meetup-join/19%3ameeting_ics/0?context=%7b%7d> and ignore https://evil.example.com/phish
        X-MICROSOFT-CDO-BUSYSTATUS:OOF
        END:VEVENT
        BEGIN:VEVENT
        UID:evt-cancelled-1@example.com
        DTSTART:20261216T160000Z
        DTEND:20261216T170000Z
        SUMMARY:Cancelled Dinner
        STATUS:CANCELLED
        END:VEVENT
        END:VCALENDAR
        """;

    [Fact]
    public void NormalizeFeedUrlSupportsWebcalAndRejectsUnsafeSchemes()
    {
        Assert.Equal(
            "https://p99-caldav.icloud.com/published/2/abc",
            IcsCalendarProvider.NormalizeFeedUrl("  webcal://p99-caldav.icloud.com/published/2/abc  "));
        Assert.Equal(
            "https://outlook.live.com/cal.ics",
            IcsCalendarProvider.NormalizeFeedUrl("webcals://outlook.live.com/cal.ics"));
        Assert.Equal(
            "https://calendar.google.com/calendar/ical/test/basic.ics",
            IcsCalendarProvider.NormalizeFeedUrl("https://calendar.google.com/calendar/ical/test/basic.ics"));

        Assert.Null(IcsCalendarProvider.NormalizeFeedUrl("http://insecure.example.com/cal.ics"));
        Assert.Null(IcsCalendarProvider.NormalizeFeedUrl("file:///C:/secret.ics"));
        Assert.Null(IcsCalendarProvider.NormalizeFeedUrl("javascript:alert(1)"));
        Assert.Null(IcsCalendarProvider.NormalizeFeedUrl("https://localhost/cal.ics"));
        Assert.Null(IcsCalendarProvider.NormalizeFeedUrl("https://127.0.0.1/cal.ics"));
        Assert.Null(IcsCalendarProvider.NormalizeFeedUrl("https://169.254.169.254/latest/meta-data/"));
        Assert.Null(IcsCalendarProvider.NormalizeFeedUrl("https://10.0.0.5/internal.ics"));
        Assert.Null(IcsCalendarProvider.NormalizeFeedUrl("https://192.168.1.10/cal.ics"));
        Assert.Null(IcsCalendarProvider.NormalizeFeedUrl("https://user:pass@calendar.google.com/cal.ics"));
        Assert.Null(IcsCalendarProvider.NormalizeFeedUrl(""));
    }

    [Fact]
    public async Task BlocksUnsafeHttpDowngradeAndPrivateRedirects()
    {
        var handler = new StubHttpHandler(req =>
        {
            var resp = new HttpResponseMessage(HttpStatusCode.Found);
            resp.Headers.Location = req.RequestUri!.AbsoluteUri.Contains("downgrade")
                ? new Uri("http://calendar.google.com/insecure.ics")
                : new Uri("https://127.0.0.1/secret.ics");
            return resp;
        });

        using var http = new HttpClient(handler);
        using var provider = new IcsCalendarProvider(() => [], _ => null, http);

        var downgradeRes = await provider.ValidateFeedAsync("https://example.org/downgrade.ics");
        Assert.False(downgradeRes.Ok);
        Assert.Contains("unsafe redirect", downgradeRes.Error, StringComparison.OrdinalIgnoreCase);

        var ssrfRes = await provider.ValidateFeedAsync("https://example.org/ssrf.ics");
        Assert.False(ssrfRes.Ok);
        Assert.Contains("unsafe redirect", ssrfRes.Error, StringComparison.OrdinalIgnoreCase);
    }

    [Fact]
    public void ExpandsSingleAllDayRecurringTimezoneAndMeetingLinks()
    {
        var cal = IcsCalendarProvider.ParseCalendar(SampleIcs);
        Assert.Equal("Personal Google", IcsCalendarProvider.ExtractCalendarName(cal));

        var start = new DateTimeOffset(2026, 12, 13, 0, 0, 0, TimeSpan.Zero);
        var end = new DateTimeOffset(2026, 12, 20, 0, 0, 0, TimeSpan.Zero);

        var events = IcsCalendarProvider.ExpandCalendarEvents(cal, "ics:personal", "preset4", start, end);

        // Single event
        var dentist = Assert.Single(events, e => e.Title == "Dentist Visit");
        Assert.Equal("ics:personal", dentist.CalendarId);
        Assert.Equal("preset4", dentist.ColorPreset);
        Assert.Equal("Dublin Dental", dentist.Location);
        Assert.Equal("Dr. Smith", dentist.OrganizerName);
        Assert.Equal("smith@example.com", dentist.OrganizerEmail);
        Assert.Equal(2, dentist.Attendees.Count);
        Assert.Equal("accepted", dentist.Attendees[0].Response);
        Assert.Equal("optional", dentist.Attendees[1].Type);
        Assert.Equal("none", dentist.ResponseStatus);

        // Multi-day all-day event
        var trip = Assert.Single(events, e => e.Title == "Winter Trip");
        Assert.True(trip.IsAllDay);
        Assert.Equal(new DateTimeOffset(2026, 12, 15, 0, 0, 0, TimeSpan.Zero), trip.StartUtc);
        Assert.Equal(new DateTimeOffset(2026, 12, 17, 0, 0, 0, TimeSpan.Zero), trip.EndUtc);
        Assert.Equal("free", trip.ShowAs);

        // Recurring event: 3 daily occurrences minus 1 EXDATE = 2 occurrences, Europe/Paris winter = UTC+1 -> 17:00Z
        var family = events.Where(e => e.Title == "Family Standup").OrderBy(e => e.StartUtc).ToList();
        Assert.Equal(2, family.Count);
        Assert.Equal(new DateTimeOffset(2026, 12, 14, 17, 0, 0, TimeSpan.Zero), family[0].StartUtc);
        Assert.Equal(new DateTimeOffset(2026, 12, 16, 17, 0, 0, TimeSpan.Zero), family[1].StartUtc);
        Assert.All(family, f =>
        {
            Assert.True(f.IsRecurring);
            Assert.Equal("tentative", f.ShowAs);
            Assert.Equal("https://meet.google.com/abc-defg-hij", f.JoinUrl);
            Assert.True(f.IsOnlineMeeting);
        });

        // Teams link extracted from DESCRIPTION + msteams deep link + OOF status
        var partner = Assert.Single(events, e => e.Title == "Partner Sync");
        Assert.Equal("oof", partner.ShowAs);
        Assert.NotNull(partner.JoinUrl);
        Assert.StartsWith("https://teams.microsoft.com/l/meetup-join/", partner.JoinUrl);
        Assert.StartsWith("msteams:/l/meetup-join/", partner.TeamsDeepLink);

        // Cancelled event flagged cleanly
        var cancelled = Assert.Single(events, e => e.Title == "Cancelled Dinner");
        Assert.True(cancelled.IsCancelled);
    }

    [Fact]
    public async Task UsesConditionalEtagCachingAndIsolatesErrorsWithoutLeakingSecretUrl()
    {
        const string okUrl = "https://calendar.google.com/calendar/ical/private-GOOD_TOKEN_111/basic.ics";
        const string failUrl = "https://calendar.google.com/calendar/ical/private-SECRET_BAD_999/basic.ics";
        int okRequests = 0;

        var handler = new StubHttpHandler(req =>
        {
            var uri = req.RequestUri!.AbsoluteUri;
            if (uri == okUrl)
            {
                okRequests++;
                if (req.Headers.IfNoneMatch.Any(t => t.Tag == "\"v1-etag\""))
                {
                    return new HttpResponseMessage(HttpStatusCode.NotModified);
                }

                var msg = new HttpResponseMessage(HttpStatusCode.OK)
                {
                    Content = new StringContent(SampleIcs, Encoding.UTF8, "text/calendar")
                };
                msg.Headers.ETag = new EntityTagHeaderValue("\"v1-etag\"");
                return msg;
            }

            return new HttpResponseMessage(HttpStatusCode.NotFound);
        });

        var feeds = new List<IcsFeedConfig>
        {
            new() { Id = "ics:good", Name = "Personal", Url = okUrl, ColorPreset = "preset4", Enabled = true },
            new() { Id = "ics:broken", Name = "BrokenFeed", Url = failUrl, ColorPreset = "preset8", Enabled = true }
        };

        using var http = new HttpClient(handler);
        using var provider = new IcsCalendarProvider(() => feeds, f => f.Url, http);

        var start = new DateTimeOffset(2026, 12, 13, 0, 0, 0, TimeSpan.Zero);
        var end = new DateTimeOffset(2026, 12, 20, 0, 0, 0, TimeSpan.Zero);

        // First fetch: good feed loads, broken feed fails safely
        var first = await provider.GetEventsAsync(start, end);
        Assert.True(first.Count >= 5);
        Assert.True(provider.FeedErrors.ContainsKey("ics:broken"));
        Assert.DoesNotContain("SECRET_BAD_999", provider.FeedErrors["ics:broken"], StringComparison.Ordinal);
        Assert.Contains("calendar.google.com", provider.FeedErrors["ics:broken"], StringComparison.Ordinal);

        // Second fetch: good feed hits 304 Not Modified and still returns parsed events
        var second = await provider.GetEventsAsync(start, end);
        Assert.Equal(first.Count, second.Count);
        Assert.Equal(2, okRequests);

        // ValidateFeedAsync detects X-WR-CALNAME
        var val = await provider.ValidateFeedAsync(okUrl);
        Assert.True(val.Ok);
        Assert.Equal("Personal Google", val.SuggestedName);
        Assert.Equal("calendar.google.com", val.HostHint);
    }

    private sealed class StubHttpHandler(Func<HttpRequestMessage, HttpResponseMessage> responder) : HttpMessageHandler
    {
        protected override Task<HttpResponseMessage> SendAsync(HttpRequestMessage request, CancellationToken cancellationToken) =>
            Task.FromResult(responder(request));
    }
}
