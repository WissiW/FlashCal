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

    public string BaseDirectory => _baseDirectory;

    public LocalCacheStore(string? baseDirectory = null)
    {
        _baseDirectory = string.IsNullOrWhiteSpace(baseDirectory)
            ? Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "FlashCal")
            : baseDirectory;
        _cachePath = Path.Combine(_baseDirectory, "cache.json");
        _settingsPath = Path.Combine(_baseDirectory, "settings.json");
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
            return JsonSerializer.Deserialize<AppSettings>(json, JsonOptions) ?? new AppSettings();
        }
        catch
        {
            return new AppSettings();
        }
    }

    public async Task SaveSettingsAsync(AppSettings settings, CancellationToken ct = default)
    {
        await WriteAtomicAsync(_settingsPath, settings, ct).ConfigureAwait(false);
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
