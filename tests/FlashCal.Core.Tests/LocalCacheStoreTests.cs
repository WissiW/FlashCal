using FlashCal.Core.Models;
using FlashCal.Core.Storage;

namespace FlashCal.Core.Tests;

public sealed class LocalCacheStoreTests
{
    [Fact]
    public async Task RoundTripsSettingsAndCacheAtomically()
    {
        var dir = Path.Combine(Path.GetTempPath(), "FlashCalTests_" + Guid.NewGuid().ToString("N"));
        try
        {
            var store = new LocalCacheStore(dir);
            Assert.Equal("en", store.LoadSettings().Language);

            var settings = new AppSettings
            {
                Theme = "light",
                Language = "en",
                EnabledCalendarIds = ["cal-1", "cal-2"],
                IsPinned = true
            };

            await store.SaveSettingsAsync(settings);
            var loadedSettings = store.LoadSettings();

            Assert.Equal("light", loadedSettings.Theme);
            Assert.Equal("en", loadedSettings.Language);
            Assert.True(loadedSettings.IsPinned);
            Assert.Equal(["cal-1", "cal-2"], loadedSettings.EnabledCalendarIds);

            var snapshot = new SyncSnapshot(
                DateTimeOffset.Parse("2026-12-11T12:00:00Z"),
                [new CalendarSourceInfo("cal-1", "Calendar", true, true)],
                [],
                [],
                null);

            await store.SaveCacheAsync(snapshot);
            var loadedSnapshot = store.LoadCache();

            Assert.Equal(snapshot.SyncedAtUtc, loadedSnapshot.SyncedAtUtc);
            Assert.Single(loadedSnapshot.Calendars);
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
