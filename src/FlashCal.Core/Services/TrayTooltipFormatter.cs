using FlashCal.Core.Models;

namespace FlashCal.Core.Services;

public static class TrayTooltipFormatter
{
    public const int MaxWinFormsNotifyIconTextLength = 63;

    public static string Format(
        IReadOnlyList<CalendarEvent> events,
        IReadOnlyCollection<string>? enabledCalendarIds,
        DateTimeOffset nowUtc,
        TimeZoneInfo timeZone,
        string language)
    {
        var lang = language?.Trim().ToLowerInvariant() switch
        {
            "fr" => "fr",
            "es" => "es",
            "nl" => "nl",
            "pt" => "pt",
            _ => "en"
        };
        var enabledSet = enabledCalendarIds is { Count: > 0 }
            ? new HashSet<string>(enabledCalendarIds, StringComparer.Ordinal)
            : null;

        var nowLocal = TimeZoneInfo.ConvertTime(nowUtc, timeZone);
        var today = DateOnly.FromDateTime(nowLocal.DateTime);

        var eligible = events
            .Where(e =>
                !e.IsCancelled
                && !e.IsAllDay
                && !string.Equals(e.ResponseStatus, "declined", StringComparison.OrdinalIgnoreCase)
                && (enabledSet is null || enabledSet.Contains(e.CalendarId))
                && e.EndUtc > nowUtc)
            .ToList();

        var live = eligible
            .Where(e => e.StartUtc <= nowUtc)
            .OrderByDescending(e => !string.IsNullOrWhiteSpace(e.JoinUrl))
            .ThenBy(e => e.EndUtc)
            .FirstOrDefault();

        var nextToday = eligible
            .Where(e =>
            {
                if (e.StartUtc <= nowUtc) return false;
                var startLocal = TimeZoneInfo.ConvertTime(e.StartUtc, timeZone);
                return DateOnly.FromDateTime(startLocal.DateTime) == today;
            })
            .OrderBy(e => e.StartUtc)
            .FirstOrDefault();

        // Prefer imminent next meeting (<= 5 min) over an ending live meeting
        if (nextToday is not null && (live is null || (nextToday.StartUtc - nowUtc).TotalMinutes <= 5))
        {
            var startLocal = TimeZoneInfo.ConvertTime(nextToday.StartUtc, timeZone);
            var mins = (int)Math.Ceiling((nextToday.StartUtc - nowUtc).TotalMinutes);
            var prefix = mins is > 0 and <= 60
                ? $"FlashCal · {startLocal:HH:mm} ({mins}m) "
                : $"FlashCal · {startLocal:HH:mm} ";
            return ClampWithEllipsis(prefix + nextToday.Title.Trim());
        }

        if (live is not null)
        {
            var prefix = lang switch
            {
                "fr" => "FlashCal · En cours: ",
                "es" => "FlashCal · En curso: ",
                "nl" => "FlashCal · Bezig: ",
                "pt" => "FlashCal · Em curso: ",
                _ => "FlashCal · Live: "
            };
            return ClampWithEllipsis(prefix + live.Title.Trim());
        }

        return lang switch
        {
            "fr" => "FlashCal · Aucun autre RDV",
            "es" => "FlashCal · Sin más reuniones",
            "nl" => "FlashCal · Geen afspraken meer",
            "pt" => "FlashCal · Sem mais reuniões",
            _ => "FlashCal · Clear for today"
        };
    }

    public static string ClampWithEllipsis(string text, int maxLength = MaxWinFormsNotifyIconTextLength)
    {
        if (string.IsNullOrEmpty(text) || text.Length <= maxLength)
        {
            return text;
        }

        if (maxLength <= 1)
        {
            return text[..maxLength];
        }

        return text[..(maxLength - 1)].TrimEnd() + "…";
    }
}
