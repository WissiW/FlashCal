using FlashCal.Core.Models;
using FlashCal.Core.Storage;

namespace FlashCal.Core.Tests;

public sealed class SecretProtectorTests
{
    [Fact]
    public void DpapiProtectsAndRoundTripsSecretWithoutPlaintextLeak()
    {
        if (!OperatingSystem.IsWindows())
        {
            return;
        }

        const string secretUrl = "https://calendar.google.com/calendar/ical/alice%40example.com/private-SUPERSECRET999/basic.ics";
        var protector = new WindowsDpapiSecretProtector();

        var protectedVal = protector.Protect(secretUrl);

        Assert.StartsWith("dpapi:", protectedVal);
        Assert.DoesNotContain("SUPERSECRET999", protectedVal, StringComparison.OrdinalIgnoreCase);
        Assert.DoesNotContain("calendar.google.com", protectedVal, StringComparison.OrdinalIgnoreCase);
        Assert.Equal(secretUrl, protector.Unprotect(protectedVal));

        // Idempotent when already protected
        Assert.Equal(protectedVal, protector.Protect(protectedVal));

        // Corrupt ciphertext returns null instead of throwing
        Assert.Null(protector.Unprotect("dpapi:not-valid-base64!!!"));
    }

    [Fact]
    public async Task LocalCacheStoreMigratesPlaintextFeedUrlToProtectedOnDisk()
    {
        if (!OperatingSystem.IsWindows())
        {
            return;
        }

        var dir = Path.Combine(Path.GetTempPath(), "FlashCalSecretTests_" + Guid.NewGuid().ToString("N"));
        try
        {
            Directory.CreateDirectory(dir);
            const string secretToken = "private-TOKEN_XYZ_778899";
            var settingsJson = $$"""
            {
              "theme": "dark",
              "language": "en",
              "icsFeeds": [
                {
                  "id": "ics:manual1",
                  "name": "Personal",
                  "url": "https://calendar.google.com/calendar/ical/{{secretToken}}/basic.ics",
                  "colorPreset": "preset4",
                  "enabled": true
                }
              ]
            }
            """;
            await File.WriteAllTextAsync(Path.Combine(dir, "settings.json"), settingsJson);

            var store = new LocalCacheStore(dir);
            var loaded = store.LoadSettings();

            Assert.Single(loaded.IcsFeeds);
            var feed = loaded.IcsFeeds[0];
            Assert.Null(feed.Url);
            Assert.StartsWith("dpapi:", feed.ProtectedUrl);

            var onDisk = await File.ReadAllTextAsync(Path.Combine(dir, "settings.json"));
            Assert.DoesNotContain(secretToken, onDisk, StringComparison.Ordinal);

            var decrypted = store.UnprotectFeedUrl(feed);
            Assert.Contains(secretToken, decrypted);
            Assert.Equal("calendar.google.com", LocalCacheStore.GetHostHint(decrypted));
        }
        finally
        {
            if (Directory.Exists(dir))
            {
                Directory.Delete(dir, true);
            }
        }
    }

    [Fact]
    public void GetHostHintNormalizesWebcalAndStripsSecretPath()
    {
        Assert.Equal(
            "p123-caldav.icloud.com",
            LocalCacheStore.GetHostHint("webcal://p123-caldav.icloud.com/published/2/VERY_SECRET_PATH?token=abc"));
        Assert.Equal(
            "outlook.live.com",
            LocalCacheStore.GetHostHint("webcals://outlook.live.com/owa/calendar/secret/reachcalendar.ics"));
        Assert.Equal(string.Empty, LocalCacheStore.GetHostHint("not-a-url"));
    }
}
