namespace FlashCal.Core.Services;

public static class MeetingLinkResolver
{
    private static readonly string[] AllowedExactHosts =
    [
        "teams.microsoft.com",
        "teams.live.com",
        "outlook.office.com",
        "outlook.office365.com",
        "outlook.live.com",
        "outlook.cloud.microsoft",
        "m365.cloud.microsoft",
        "meet.google.com",
        "zoom.us",
        "webex.com"
    ];

    private static readonly string[] AllowedHostSuffixes =
    [
        ".zoom.us",
        ".webex.com",
        ".teams.microsoft.com",
        ".teams.microsoft.us",
        ".dod.teams.microsoft.us",
        ".gov.teams.microsoft.us"
    ];

    public static string? SanitizeHttpsUrl(string? rawUrl)
    {
        if (string.IsNullOrWhiteSpace(rawUrl))
        {
            return null;
        }

        var trimmed = rawUrl.Trim();
        if (!Uri.TryCreate(trimmed, UriKind.Absolute, out var uri))
        {
            return null;
        }

        if (!string.Equals(uri.Scheme, Uri.UriSchemeHttps, StringComparison.OrdinalIgnoreCase))
        {
            return null;
        }

        if (!IsAllowedHost(uri.Host))
        {
            return null;
        }

        return uri.AbsoluteUri;
    }

    public static string? ToTeamsDeepLink(string? httpsJoinUrl)
    {
        var sanitized = SanitizeHttpsUrl(httpsJoinUrl);
        if (sanitized is null || !Uri.TryCreate(sanitized, UriKind.Absolute, out var uri))
        {
            return null;
        }

        var isTeamsHost = string.Equals(uri.Host, "teams.microsoft.com", StringComparison.OrdinalIgnoreCase)
            || string.Equals(uri.Host, "teams.live.com", StringComparison.OrdinalIgnoreCase);

        if (!isTeamsHost)
        {
            return null;
        }

        if (uri.AbsolutePath.StartsWith("/l/meetup-join/", StringComparison.OrdinalIgnoreCase))
        {
            return "msteams:" + uri.PathAndQuery;
        }

        return null;
    }

    public static bool IsAllowedHost(string host)
    {
        if (string.IsNullOrWhiteSpace(host))
        {
            return false;
        }

        foreach (var exact in AllowedExactHosts)
        {
            if (string.Equals(host, exact, StringComparison.OrdinalIgnoreCase))
            {
                return true;
            }
        }

        foreach (var suffix in AllowedHostSuffixes)
        {
            if (host.EndsWith(suffix, StringComparison.OrdinalIgnoreCase))
            {
                return true;
            }
        }

        return false;
    }
}
