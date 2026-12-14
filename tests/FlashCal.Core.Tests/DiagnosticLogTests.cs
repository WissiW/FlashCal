using FlashCal.Core.Storage;

namespace FlashCal.Core.Tests;

public sealed class DiagnosticLogTests
{
    [Fact]
    public void ScrubsSecretUrlsAndRotatesOversizedLog()
    {
        var dir = Path.Combine(Path.GetTempPath(), "FlashCalLogTests_" + Guid.NewGuid().ToString("N"));
        try
        {
            var log = new DiagnosticLog(dir);
            log.Write("ics", "Failed loading https://calendar.google.com/calendar/ical/private-SECRET_TOKEN_999/basic.ics and webcal://p99.icloud.com/secret/2");

            var text = File.ReadAllText(log.LogPath);
            Assert.DoesNotContain("SECRET_TOKEN_999", text, StringComparison.Ordinal);
            Assert.Contains("https://calendar.google.com/<redacted>", text, StringComparison.Ordinal);
            Assert.Contains("https://p99.icloud.com/<redacted>", text, StringComparison.Ordinal);

            // Force rotation over 128 KB cap
            var pad = new string('x', 350);
            for (int i = 0; i < 450; i++)
            {
                log.Write("sync", $"line-{i}-{pad}");
            }

            var finalSize = new FileInfo(log.LogPath).Length;
            Assert.True(finalSize <= 140 * 1024, $"Expected rotated log <= 140 KB, got {finalSize}");
            Assert.Contains("line-449-", File.ReadAllText(log.LogPath), StringComparison.Ordinal);
        }
        finally
        {
            if (Directory.Exists(dir))
            {
                Directory.Delete(dir, true);
            }
        }
    }
}
