using System.ComponentModel;
using System.Diagnostics;
using FlashCal.Core.Services;

namespace FlashCal.App.Host;

internal static class ExternalLauncher
{
    public static bool JoinMeeting(string? deepLink, string? fallbackHttpsUrl)
    {
        var safeHttps = MeetingLinkResolver.SanitizeHttpsUrl(fallbackHttpsUrl);
        var derivedDeep = MeetingLinkResolver.ToTeamsDeepLink(safeHttps);
        var targetDeep = !string.IsNullOrWhiteSpace(derivedDeep)
            ? derivedDeep
            : (!string.IsNullOrWhiteSpace(deepLink)
                && deepLink.StartsWith("msteams:/l/meetup-join/", StringComparison.OrdinalIgnoreCase)
                ? deepLink
                : null);

        if (!string.IsNullOrWhiteSpace(targetDeep))
        {
            try
            {
                LaunchUri(targetDeep);
                return true;
            }
            catch (Win32Exception)
            {
                // Fall back to HTTPS if msteams: protocol is unavailable
            }
        }

        if (!string.IsNullOrWhiteSpace(safeHttps))
        {
            LaunchUri(safeHttps);
            return true;
        }

        return false;
    }

    public static bool OpenHttpsUrl(string? rawUrl)
    {
        var safe = MeetingLinkResolver.SanitizeHttpsUrl(rawUrl);
        if (string.IsNullOrWhiteSpace(safe))
        {
            return false;
        }

        LaunchUri(safe);
        return true;
    }

    public static bool OpenReleaseUrl(string? rawUrl)
    {
        var safe = UpdateChecker.SanitizeReleaseUrl(rawUrl);
        if (string.IsNullOrWhiteSpace(safe))
        {
            return false;
        }

        LaunchUri(safe);
        return true;
    }

    private static void LaunchUri(string uri)
    {
        Process.Start(new ProcessStartInfo
        {
            FileName = uri,
            UseShellExecute = true
        });
    }
}
