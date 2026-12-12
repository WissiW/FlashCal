using System.Text.Json;

namespace FlashCal.Core.Services;

public sealed record UpdateCheckResult(
    bool Ok,
    bool UpdateAvailable,
    string CurrentVersion,
    string? LatestVersion,
    string? ReleaseUrl,
    string? Error = null);

public static class UpdateChecker
{
    public const string DefaultLatestReleaseApiUrl = "https://api.github.com/repos/WissiW/FlashCal/releases/latest";
    public const string AllowedReleaseUrlPrefix = "https://github.com/WissiW/FlashCal/releases/";

    public static async Task<UpdateCheckResult> CheckLatestAsync(
        string currentVersion,
        HttpClient? httpClient = null,
        string? apiUrl = null,
        CancellationToken ct = default)
    {
        var cleanCurrent = NormalizeVersionString(currentVersion);
        var targetUrl = string.IsNullOrWhiteSpace(apiUrl) ? DefaultLatestReleaseApiUrl : apiUrl;

        var ownsClient = httpClient is null;
        var client = httpClient ?? CreateDefaultClient();

        try
        {
            using var req = new HttpRequestMessage(HttpMethod.Get, targetUrl);
            req.Headers.Accept.ParseAdd("application/vnd.github+json");
            req.Headers.TryAddWithoutValidation("X-GitHub-Api-Version", "2022-11-28");
            if (req.Headers.UserAgent.Count == 0)
            {
                req.Headers.UserAgent.ParseAdd($"FlashCal/{cleanCurrent}");
            }

            using var resp = await client.SendAsync(req, ct).ConfigureAwait(false);
            if (!resp.IsSuccessStatusCode)
            {
                return new UpdateCheckResult(
                    Ok: false,
                    UpdateAvailable: false,
                    CurrentVersion: cleanCurrent,
                    LatestVersion: null,
                    ReleaseUrl: null,
                    Error: $"HTTP {(int)resp.StatusCode}");
            }

            var json = await resp.Content.ReadAsStringAsync(ct).ConfigureAwait(false);
            using var doc = JsonDocument.Parse(json);
            var root = doc.RootElement;

            var tag = root.TryGetProperty("tag_name", out var tagEl) ? tagEl.GetString() : null;
            var htmlUrl = root.TryGetProperty("html_url", out var urlEl) ? urlEl.GetString() : null;
            var latest = NormalizeVersionString(tag);

            if (string.IsNullOrWhiteSpace(latest))
            {
                return new UpdateCheckResult(false, false, cleanCurrent, null, null, "Invalid release metadata.");
            }

            var safeReleaseUrl = SanitizeReleaseUrl(htmlUrl);
            var hasUpdate = IsNewerVersion(cleanCurrent, latest);

            return new UpdateCheckResult(
                Ok: true,
                UpdateAvailable: hasUpdate,
                CurrentVersion: cleanCurrent,
                LatestVersion: latest,
                ReleaseUrl: safeReleaseUrl,
                Error: null);
        }
        catch (OperationCanceledException) when (ct.IsCancellationRequested)
        {
            throw;
        }
        catch (Exception ex)
        {
            return new UpdateCheckResult(false, false, cleanCurrent, null, null, ex.Message);
        }
        finally
        {
            if (ownsClient)
            {
                client.Dispose();
            }
        }
    }

    public static bool IsNewerVersion(string current, string candidate)
    {
        if (!TryParseSemVer(current, out var cur) || !TryParseSemVer(candidate, out var cand))
        {
            return false;
        }

        return cand > cur;
    }

    public static string? SanitizeReleaseUrl(string? rawUrl)
    {
        if (string.IsNullOrWhiteSpace(rawUrl))
        {
            return null;
        }

        var trimmed = rawUrl.Trim();
        if (!Uri.TryCreate(trimmed, UriKind.Absolute, out var uri)
            || !string.Equals(uri.Scheme, Uri.UriSchemeHttps, StringComparison.OrdinalIgnoreCase))
        {
            return null;
        }

        return uri.AbsoluteUri.StartsWith(AllowedReleaseUrlPrefix, StringComparison.OrdinalIgnoreCase)
            ? uri.AbsoluteUri
            : null;
    }

    private static string NormalizeVersionString(string? raw)
    {
        if (string.IsNullOrWhiteSpace(raw))
        {
            return "0.0.0";
        }

        var trimmed = raw.Trim();
        if (trimmed.StartsWith('v') || trimmed.StartsWith('V'))
        {
            trimmed = trimmed[1..];
        }

        var dashIdx = trimmed.IndexOf('-');
        if (dashIdx > 0)
        {
            trimmed = trimmed[..dashIdx];
        }

        return trimmed;
    }

    private static bool TryParseSemVer(string raw, out Version version)
    {
        var clean = NormalizeVersionString(raw);
        if (Version.TryParse(clean, out var parsed))
        {
            version = new Version(
                Math.Max(0, parsed.Major),
                Math.Max(0, parsed.Minor),
                Math.Max(0, parsed.Build));
            return true;
        }

        version = new Version(0, 0, 0);
        return false;
    }

    private static HttpClient CreateDefaultClient()
    {
        var client = new HttpClient { Timeout = TimeSpan.FromSeconds(10) };
        client.DefaultRequestHeaders.UserAgent.ParseAdd("FlashCal/1.2");
        return client;
    }
}
