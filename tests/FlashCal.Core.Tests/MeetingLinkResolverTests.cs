using FlashCal.Core.Services;

namespace FlashCal.Core.Tests;

public sealed class MeetingLinkResolverTests
{
    [Fact]
    public void ConvertsTeamsMeetupJoinToDeepLink()
    {
        const string raw = "https://teams.microsoft.com/l/meetup-join/19%3ameeting_test/0?context=%7b%22Tid%22%3a%221%22%7d";
        var sanitized = MeetingLinkResolver.SanitizeHttpsUrl(raw);
        var deep = MeetingLinkResolver.ToTeamsDeepLink(raw);

        Assert.NotNull(sanitized);
        Assert.StartsWith("msteams:/l/meetup-join/", deep);
    }

    [Fact]
    public void RejectsUnsafeSchemesAndUnlistedHosts()
    {
        Assert.Null(MeetingLinkResolver.SanitizeHttpsUrl("javascript:alert(1)"));
        Assert.Null(MeetingLinkResolver.SanitizeHttpsUrl("file:///C:/Windows/System32/calc.exe"));
        Assert.Null(MeetingLinkResolver.SanitizeHttpsUrl("http://teams.microsoft.com/l/meetup-join/1"));
        Assert.Null(MeetingLinkResolver.SanitizeHttpsUrl("https://evil.example.com/l/meetup-join/1"));
        Assert.Null(MeetingLinkResolver.ToTeamsDeepLink("https://teams.microsoft.com/meet/12345?p=abc"));
    }

    [Fact]
    public void AllowsOutlookAndMajorVideoMeetingHosts()
    {
        Assert.NotNull(MeetingLinkResolver.SanitizeHttpsUrl("https://outlook.office365.com/owa/?itemid=abc"));
        Assert.NotNull(MeetingLinkResolver.SanitizeHttpsUrl("https://contoso.zoom.us/j/123456"));
        Assert.NotNull(MeetingLinkResolver.SanitizeHttpsUrl("https://meet.google.com/abc-defg-hij"));
    }

    [Fact]
    public void ExtractsFirstVideoMeetingUrlAndTrimsPunctuation()
    {
        var extracted = MeetingLinkResolver.ExtractFirstMeetingUrl(
            null,
            "Agenda at https://outlook.office.com/calendar and join (https://contoso.zoom.us/j/987654321).",
            "Other: https://evil.example.com/bad");

        Assert.Equal("https://contoso.zoom.us/j/987654321", extracted);
        Assert.Null(MeetingLinkResolver.ExtractFirstMeetingUrl("See https://evil.example.com/nope"));
    }

    [Fact]
    public void IdentifiesVideoMeetingProviderNames()
    {
        Assert.Equal("Teams", MeetingLinkResolver.GetMeetingProviderName("https://teams.microsoft.com/l/meetup-join/abc"));
        Assert.Equal("Meet", MeetingLinkResolver.GetMeetingProviderName("https://meet.google.com/abc-defg-hij"));
        Assert.Equal("Zoom", MeetingLinkResolver.GetMeetingProviderName("https://acme.zoom.us/j/123456"));
        Assert.Equal("Webex", MeetingLinkResolver.GetMeetingProviderName("https://acme.webex.com/meet/room"));
        Assert.Null(MeetingLinkResolver.GetMeetingProviderName("https://outlook.office.com/calendar"));
    }
}
