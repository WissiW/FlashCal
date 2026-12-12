using System.Text.RegularExpressions;

namespace FlashCal.Core.Services;

public static partial class MeetingLinkResolver
{
    private static readonly string[] VideoMeetingExactHosts =
    [
        "teams.microsoft.com",
        "teams.live.com",
        "meet.google.com",
        "zoom.us",
        "webex.com"
    ];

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

    public static string? ExtractFirstMeetingUrl(params string?[] candidates)
    {
        string? fallbackAllowed = null;

        foreach (var text in candidates)
        {
            if (string.IsNullOrWhiteSpace(text))
            {
                continue;
            }

            foreach (Match m in HttpsUrlRegex().Matches(text))
            {
                var cleaned = TrimTrailingUrlPunctuation(m.Value);
                var safe = SanitizeHttpsUrl(cleaned);
                if (safe is null || !Uri.TryCreate(safe, UriKind.Absolute, out var uri))
                {
                    continue;
                }

                if (IsVideoMeetingHost(uri.Host))
                {
                    return safe;
                }

                fallbackAllowed ??= safe;
            }
        }

        return fallbackAllowed;
    }

    public static string? GetMeetingProviderName(string? joinUrl)
    {
        var safe = SanitizeHttpsUrl(joinUrl);
        if (safe is null || !Uri.TryCreate(safe, UriKind.Absolute, out var uri))
        {
            return null;
        }

        var host = uri.Host;
        if (host.Contains("teams.", StringComparison.OrdinalIgnoreCase)) return "Teams";
        if (string.Equals(host, "meet.google.com", StringComparison.OrdinalIgnoreCase)) return "Meet";
        if (string.Equals(host, "zoom.us", StringComparison.OrdinalIgnoreCase)
            || host.EndsWith(".zoom.us", StringComparison.OrdinalIgnoreCase)) return "Zoom";
        if (string.Equals(host, "webex.com", StringComparison.OrdinalIgnoreCase)
            || host.EndsWith(".webex.com", StringComparison.OrdinalIgnoreCase)) return "Webex";

        return null;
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

    public static bool IsVideoMeetingHost(string host)
    {
        if (string.IsNullOrWhiteSpace(host))
        {
            return false;
        }

        foreach (var exact in VideoMeetingExactHosts)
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

    private static string TrimTrailingUrlPunctuation(string url)
    {
        var span = url.AsSpan();
        while (span.Length > 0 && span[^1] is '>' or ')' or ']' or '"' or '\'' or '.' or ',' or ';' or '!')
        {
            span = span[..^1];
        }

        return span.ToString();
    }

    [GeneratedRegex(@"https://[^\s<>""'\\]+", RegexOptions.IgnoreCase)]
    private static partial Regex HttpsUrlRegex();
}
