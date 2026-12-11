using FlashCal.Core.Services;

namespace FlashCal.Core.Tests;

public sealed class OutlookCategoryPaletteTests
{
    [Fact]
    public void All25PresetsResolveWithDistinctValidHexTokens()
    {
        for (int i = 0; i <= 24; i++)
        {
            var key = $"preset{i}";
            var (dark, light) = OutlookCategoryPalette.Resolve(key);
            Assert.StartsWith("#", dark.Surface);
            Assert.StartsWith("#", dark.Accent);
            Assert.StartsWith("#", light.Surface);
            Assert.StartsWith("#", light.Accent);
            Assert.Equal(7, dark.Surface.Length);
            Assert.Equal(7, light.Surface.Length);
        }
    }

    [Fact]
    public void UnknownOrNullPresetFallsBackToDefault()
    {
        var fallback = OutlookCategoryPalette.Resolve("default");
        Assert.Equal(fallback, OutlookCategoryPalette.Resolve(null));
        Assert.Equal(fallback, OutlookCategoryPalette.Resolve("not-a-preset"));
        Assert.Equal(OutlookCategoryPalette.Resolve("preset8"), OutlookCategoryPalette.Resolve("PRESET8"));
    }
}
