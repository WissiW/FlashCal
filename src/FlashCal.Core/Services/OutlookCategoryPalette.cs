using FlashCal.Core.Models;

namespace FlashCal.Core.Services;

public static class OutlookCategoryPalette
{
    private static readonly Dictionary<string, (CategoryColorTokens Dark, CategoryColorTokens Light)> Presets =
        new(StringComparer.OrdinalIgnoreCase)
        {
            // Default Outlook blue (when event has no category)
            ["default"] = (
                new CategoryColorTokens("#1B3858", "#2B5B8E", "#4DA3FF", "#EEF5FC", "#B8D3F0"),
                new CategoryColorTokens("#EBF3FC", "#BDD8F4", "#0F6CBD", "#13293F", "#3B5B7A")),

            // preset0: Red
            ["preset0"] = (
                new CategoryColorTokens("#4D2024", "#7D343A", "#F26B72", "#FDEEEF", "#E8B7BA"),
                new CategoryColorTokens("#FDECEF", "#F4C2C7", "#C4314B", "#42131B", "#7A3440")),

            // preset1: Orange
            ["preset1"] = (
                new CategoryColorTokens("#4D2C16", "#844B24", "#F48D44", "#FDF2EA", "#E9C3A8"),
                new CategoryColorTokens("#FDF1E8", "#F4CBAF", "#CA5010", "#421E08", "#7A4524")),

            // preset2: Brown
            ["preset2"] = (
                new CategoryColorTokens("#422D1E", "#6F4C33", "#C78E65", "#FAF2EC", "#D8BFB0"),
                new CategoryColorTokens("#F7EFEA", "#E3C9B8", "#8E562E", "#382012", "#6A4834")),

            // preset3: Yellow
            ["preset3"] = (
                new CategoryColorTokens("#473B12", "#7A641E", "#E6BC3C", "#FBF6E6", "#DFD09D"),
                new CategoryColorTokens("#FCF7E3", "#EBDC9B", "#9A7400", "#3D2F05", "#6E5A1E")),

            // preset4: Green
            ["preset4"] = (
                new CategoryColorTokens("#1B3E28", "#2E6A44", "#4EC978", "#ECF9F0", "#B2DCBF"),
                new CategoryColorTokens("#EBF7EE", "#BBE3C6", "#107C10", "#12381A", "#35643F")),

            // preset5: Teal
            ["preset5"] = (
                new CategoryColorTokens("#153C40", "#24666D", "#3DC1CC", "#EBF9FA", "#AFDCE0"),
                new CategoryColorTokens("#E8F6F7", "#B3DFE3", "#038387", "#0F3438", "#2F6166")),

            // preset6: Olive
            ["preset6"] = (
                new CategoryColorTokens("#323D1B", "#56692E", "#99BA4D", "#F4F8EA", "#CAD8A9"),
                new CategoryColorTokens("#F2F6E8", "#D3E0B2", "#5A7317", "#27330C", "#4E5F27")),

            // preset7: Blue
            ["preset7"] = (
                new CategoryColorTokens("#1B3858", "#2B5B8E", "#4DA3FF", "#EEF5FC", "#B8D3F0"),
                new CategoryColorTokens("#EBF3FC", "#BDD8F4", "#0F6CBD", "#13293F", "#3B5B7A")),

            // preset8: Purple
            ["preset8"] = (
                new CategoryColorTokens("#372452", "#5D3E8A", "#A87BF2", "#F3EEFC", "#CEBBE9"),
                new CategoryColorTokens("#F3EEFB", "#D6C2F2", "#744DA9", "#2C1847", "#593E7D")),

            // preset9: Cranberry
            ["preset9"] = (
                new CategoryColorTokens("#4B1F36", "#7E335A", "#E86AA8", "#FCEEF5", "#E5B5CE"),
                new CategoryColorTokens("#FCEBF4", "#F0BED8", "#B4009E", "#42112B", "#783257")),

            // preset10: Steel
            ["preset10"] = (
                new CategoryColorTokens("#283542", "#43596E", "#7FA3C4", "#EEF3F7", "#BAC9D6"),
                new CategoryColorTokens("#EEF2F6", "#C8D5E2", "#4E6A85", "#1E2B38", "#485C6F")),

            // preset11: DarkSteel
            ["preset11"] = (
                new CategoryColorTokens("#222B36", "#3A495C", "#6C89AB", "#ECF1F6", "#B3C1D1"),
                new CategoryColorTokens("#EAEFF4", "#BFCBD9", "#3B4F66", "#1A232E", "#425366")),

            // preset12: Gray
            ["preset12"] = (
                new CategoryColorTokens("#323336", "#54565B", "#9A9DA3", "#F1F2F3", "#C2C4C8"),
                new CategoryColorTokens("#F1F2F3", "#D2D4D8", "#61646B", "#24262A", "#52555C")),

            // preset13: DarkGray
            ["preset13"] = (
                new CategoryColorTokens("#2A2B2E", "#484A4F", "#84878E", "#ECEEEF", "#B9BBC0"),
                new CategoryColorTokens("#ECEEEF", "#C8CBCF", "#4C4F55", "#1F2124", "#4A4D53")),

            // preset14: Black
            ["preset14"] = (
                new CategoryColorTokens("#242426", "#45454A", "#7A7A82", "#F2F2F4", "#B8B8C0"),
                new CategoryColorTokens("#EAEAEF", "#C4C4CC", "#323130", "#18181A", "#48484D")),

            // preset15: DarkRed
            ["preset15"] = (
                new CategoryColorTokens("#471A1E", "#732930", "#D9535E", "#FCECED", "#E0B0B5"),
                new CategoryColorTokens("#FAE9EB", "#EBB8BD", "#A4262C", "#3D1014", "#702C32")),

            // preset16: DarkOrange
            ["preset16"] = (
                new CategoryColorTokens("#472614", "#783F21", "#DE7B3A", "#FCF0E8", "#E0BC9F"),
                new CategoryColorTokens("#FAEEE6", "#ECC4A8", "#A8430D", "#3B1A08", "#6E3F24")),

            // preset17: DarkBrown
            ["preset17"] = (
                new CategoryColorTokens("#3A2518", "#613E29", "#B07B54", "#F8F0EA", "#D1B8A6"),
                new CategoryColorTokens("#F4ECE6", "#DAC1AF", "#734422", "#301B0E", "#5E3F2B")),

            // preset18: DarkYellow
            ["preset18"] = (
                new CategoryColorTokens("#3F3411", "#6B581C", "#CFA832", "#FAF5E4", "#D8C996"),
                new CategoryColorTokens("#F9F3DF", "#E4D392", "#836200", "#332704", "#63511B")),

            // preset19: DarkGreen
            ["preset19"] = (
                new CategoryColorTokens("#173623", "#26593A", "#3EAD65", "#EAF7EE", "#AED4BA"),
                new CategoryColorTokens("#E8F4EB", "#B4DABF", "#0B6A0B", "#0F2F15", "#2F5938")),

            // preset20: DarkTeal
            ["preset20"] = (
                new CategoryColorTokens("#133338", "#1F565E", "#32A8B3", "#E9F7F8", "#AAD4D9"),
                new CategoryColorTokens("#E6F3F5", "#ADD7DC", "#00696E", "#0D2C30", "#2A565C")),

            // preset21: DarkOlive
            ["preset21"] = (
                new CategoryColorTokens("#2B3517", "#495927", "#85A342", "#F2F6E8", "#C2D1A1"),
                new CategoryColorTokens("#EFF3E5", "#CBD8AA", "#4B6113", "#222B0A", "#455422")),

            // preset22: DarkBlue
            ["preset22"] = (
                new CategoryColorTokens("#182E4C", "#274D7E", "#4B8CE0", "#ECF3FB", "#B2C9E8"),
                new CategoryColorTokens("#E8F0FA", "#B6CEF0", "#004E8C", "#10233B", "#345075")),

            // preset23: DarkPurple
            ["preset23"] = (
                new CategoryColorTokens("#2E1D47", "#4E3278", "#9468DB", "#F2ECFB", "#C7B5E3"),
                new CategoryColorTokens("#F0EBF9", "#CEB9EC", "#5C2D91", "#25143D", "#4F3673")),

            // preset24: DarkCranberry
            ["preset24"] = (
                new CategoryColorTokens("#421A2F", "#702B4F", "#D45896", "#FBEBF3", "#DFB0C8"),
                new CategoryColorTokens("#FAE9F2", "#EBB6D2", "#881798", "#3B0E26", "#6D2B4E")),
        };

    public static (CategoryColorTokens Dark, CategoryColorTokens Light) Resolve(string? preset)
    {
        if (!string.IsNullOrWhiteSpace(preset) && Presets.TryGetValue(preset.Trim(), out var pair))
        {
            return pair;
        }

        return Presets["default"];
    }

    public static IReadOnlyDictionary<string, (CategoryColorTokens Dark, CategoryColorTokens Light)> AllPresets => Presets;
}
