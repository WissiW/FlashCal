using System.Text.Json;
using FlashCal.Core.Models;

namespace FlashCal.Core.Storage;

public sealed class LocalCacheStore
{
    private static readonly JsonSerializerOptions JsonOptions = new()
    {
        PropertyNamingPolicy = JsonNamingPolicy.CamelCase,
        WriteIndented = true
    };

    private readonly string _baseDirectory;
    private readonly string _cachePath;
    private readonly string _settingsPath;
    private readonly ISecretProtector _secretProtector;

    public string BaseDirectory => _baseDirectory;
    public ISecretProtector SecretProtector => _secretProtector;

    public LocalCacheStore(string? baseDirectory = null, ISecretProtector? secretProtector = null)
    {
        _baseDirectory = string.IsNullOrWhiteSpace(baseDirectory)
            ? Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "FlashCal")
            : baseDirectory;
        _cachePath = Path.Combine(_baseDirectory, "cache.json");
        _settingsPath = Path.Combine(_baseDirectory, "settings.json");
        _secretProtector = secretProtector ?? new WindowsDpapiSecretProtector();
    }

    public SyncSnapshot LoadCache()
    {
        try
        {
            if (!File.Exists(_cachePath))
            {
                return SyncSnapshot.Empty;
            }

            var json = File.ReadAllText(_cachePath);
            return JsonSerializer.Deserialize<SyncSnapshot>(json, JsonOptions) ?? SyncSnapshot.Empty;
        }
        catch
        {
            return SyncSnapshot.Empty;
        }
    }

    public async Task SaveCacheAsync(SyncSnapshot snapshot, CancellationToken ct = default)
    {
        await WriteAtomicAsync(_cachePath, snapshot, ct).ConfigureAwait(false);
    }

    public AppSettings LoadSettings()
    {
        try
        {
            if (!File.Exists(_settingsPath))
            {
                return new AppSettings();
            }

            var json = File.ReadAllText(_settingsPath);
            var settings = JsonSerializer.Deserialize<AppSettings>(json, JsonOptions) ?? new AppSettings();
            settings.IcsFeeds ??= [];

            if (ProtectPlaintextFeedUrls(settings))
            {
                try
                {
                    WriteAtomicSync(_settingsPath, settings);
                }
                catch
                {
                    // Best-effort migration on load; next save will persist encrypted URLs.
                }
            }

            return settings;
        }
        catch
        {
            return new AppSettings();
        }
    }

    public async Task SaveSettingsAsync(AppSettings settings, CancellationToken ct = default)
    {
        settings.IcsFeeds ??= [];
        ProtectPlaintextFeedUrls(settings);
        await WriteAtomicAsync(_settingsPath, settings, ct).ConfigureAwait(false);
    }

    public string ProtectUrl(string url) => _secretProtector.Protect(url);

    public string? UnprotectFeedUrl(IcsFeedConfig feed)
    {
        if (!string.IsNullOrWhiteSpace(feed.ProtectedUrl))
        {
            return _secretProtector.Unprotect(feed.ProtectedUrl);
        }

        if (!string.IsNullOrWhiteSpace(feed.Url))
        {
            return feed.Url.Trim();
        }

        return null;
    }

    public static string GetHostHint(string? url)
    {
        if (string.IsNullOrWhiteSpace(url))
        {
            return string.Empty;
        }

        var normalized = url.Trim();
        if (normalized.StartsWith("webcals://", StringComparison.OrdinalIgnoreCase))
        {
            normalized = "https://" + normalized["webcals://".Length..];
        }
        else if (normalized.StartsWith("webcal://", StringComparison.OrdinalIgnoreCase))
        {
            normalized = "https://" + normalized["webcal://".Length..];
        }

        if (Uri.TryCreate(normalized, UriKind.Absolute, out var uri) && !string.IsNullOrWhiteSpace(uri.Host))
        {
            return uri.Host.ToLowerInvariant();
        }

        return string.Empty;
    }

    private bool ProtectPlaintextFeedUrls(AppSettings settings)
    {
        var mutated = false;
        foreach (var feed in settings.IcsFeeds)
        {
            if (string.IsNullOrWhiteSpace(feed.Id))
            {
                feed.Id = "ics:" + Guid.NewGuid().ToString("N")[..12];
                mutated = true;
            }

            if (string.IsNullOrWhiteSpace(feed.ColorPreset))
            {
                feed.ColorPreset = "preset4";
                mutated = true;
            }

            if (!string.IsNullOrWhiteSpace(feed.Url))
            {
                if (string.IsNullOrWhiteSpace(feed.ProtectedUrl))
                {
                    feed.ProtectedUrl = _secretProtector.Protect(feed.Url.Trim());
                }

                feed.Url = null;
                mutated = true;
            }
            else if (!string.IsNullOrWhiteSpace(feed.ProtectedUrl) && !_secretProtector.IsProtected(feed.ProtectedUrl))
            {
                feed.ProtectedUrl = _secretProtector.Protect(feed.ProtectedUrl);
                mutated = true;
            }
        }

        return mutated;
    }

    private void WriteAtomicSync<T>(string targetPath, T value)
    {
        Directory.CreateDirectory(_baseDirectory);
        var tempPath = targetPath + "." + Guid.NewGuid().ToString("N") + ".tmp";
        var json = JsonSerializer.Serialize(value, JsonOptions);
        File.WriteAllText(tempPath, json);
        File.Move(tempPath, targetPath, overwrite: true);
    }

    private async Task WriteAtomicAsync<T>(string targetPath, T value, CancellationToken ct)
    {
        Directory.CreateDirectory(_baseDirectory);
        var tempPath = targetPath + "." + Guid.NewGuid().ToString("N") + ".tmp";
        var json = JsonSerializer.Serialize(value, JsonOptions);
        await File.WriteAllTextAsync(tempPath, json, ct).ConfigureAwait(false);
        File.Move(tempPath, targetPath, overwrite: true);
    }
}
