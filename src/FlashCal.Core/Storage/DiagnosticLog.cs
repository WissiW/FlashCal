using System.Text;
using System.Text.RegularExpressions;

namespace FlashCal.Core.Storage;

public sealed partial class DiagnosticLog
{
    private const long MaxBytes = 128 * 1024;
    private readonly string _logPath;
    private readonly object _lock = new();

    public string LogPath => _logPath;

    public DiagnosticLog(string? baseDirectory = null)
    {
        var dir = string.IsNullOrWhiteSpace(baseDirectory)
            ? Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "FlashCal")
            : baseDirectory;
        _logPath = Path.Combine(dir, "flashcal.log");
    }

    public void Write(string category, string message)
    {
        try
        {
            var safeCat = string.IsNullOrWhiteSpace(category) ? "app" : category.Trim();
            var safeMsg = ScrubSensitiveUrls(message ?? string.Empty).Replace('\r', ' ').Replace('\n', ' ');
            if (safeMsg.Length > 400)
            {
                safeMsg = safeMsg[..400] + "...";
            }

            var line = $"[{DateTimeOffset.UtcNow:yyyy-MM-ddTHH:mm:ssZ}] [{safeCat}] {safeMsg}{Environment.NewLine}";

            lock (_lock)
            {
                var dir = Path.GetDirectoryName(_logPath);
                if (!string.IsNullOrEmpty(dir))
                {
                    Directory.CreateDirectory(dir);
                }

                if (File.Exists(_logPath))
                {
                    var fi = new FileInfo(_logPath);
                    if (fi.Length > MaxBytes)
                    {
                        var existing = File.ReadAllBytes(_logPath);
                        var keepStart = existing.Length / 2;
                        var nlIdx = Array.IndexOf(existing, (byte)'\n', keepStart);
                        var sliceStart = nlIdx >= 0 && nlIdx + 1 < existing.Length ? nlIdx + 1 : keepStart;
                        using var fs = new FileStream(_logPath, FileMode.Create, FileAccess.Write, FileShare.Read);
                        fs.Write(existing, sliceStart, existing.Length - sliceStart);
                    }
                }

                File.AppendAllText(_logPath, line, Encoding.UTF8);
            }
        }
        catch
        {
            // Logging must never disrupt app operation
        }
    }

    public static string ScrubSensitiveUrls(string input)
    {
        if (string.IsNullOrEmpty(input))
        {
            return string.Empty;
        }

        return SensitiveUrlRegex().Replace(input, m =>
        {
            var raw = m.Value;
            var normalized = raw;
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
                return $"{uri.Scheme}://{uri.Host}/<redacted>";
            }

            return "<redacted-url>";
        });
    }

    [GeneratedRegex(@"(?:https?|webcals?)://[^\s""'<>]+", RegexOptions.IgnoreCase)]
    private static partial Regex SensitiveUrlRegex();
}
