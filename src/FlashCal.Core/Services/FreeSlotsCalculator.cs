using System.Globalization;
using System.Text;
using FlashCal.Core.Models;

namespace FlashCal.Core.Services;

public sealed record FreeSlot(DateTimeOffset StartLocal, DateTimeOffset EndLocal)
{
    public int DurationMinutes => (int)Math.Round((EndLocal - StartLocal).TotalMinutes);
}

public sealed record DayFreeSlots(DateOnly Date, IReadOnlyList<FreeSlot> Slots);

public sealed record FreeSlotsOptions(
    int WorkdayStartHour = 9,
    int WorkdayEndHour = 18,
    int MinSlotMinutes = 30,
    bool SkipWeekends = true);

public static class FreeSlotsCalculator
{
    public static IReadOnlyList<DayFreeSlots> Compute(
        IReadOnlyList<CalendarEvent> events,
        IReadOnlyCollection<string>? enabledCalendarIds,
        DateOnly startDate,
        int dayCount,
        DateTimeOffset nowUtc,
        TimeZoneInfo timeZone,
        FreeSlotsOptions? options = null)
    {
        var opts = options ?? new FreeSlotsOptions();
        var startHour = Math.Clamp(opts.WorkdayStartHour, 0, 22);
        var endHour = Math.Clamp(opts.WorkdayEndHour, startHour + 1, 24);
        var minMins = Math.Clamp(opts.MinSlotMinutes, 15, 240);
        var targetDays = Math.Clamp(dayCount, 1, 14);

        var enabledSet = enabledCalendarIds is { Count: > 0 }
            ? new HashSet<string>(enabledCalendarIds, StringComparer.Ordinal)
            : null;

        var busyEvents = events
            .Where(e =>
                !e.IsCancelled
                && !string.Equals(e.ResponseStatus, "declined", StringComparison.OrdinalIgnoreCase)
                && !string.Equals(e.ShowAs, "free", StringComparison.OrdinalIgnoreCase)
                && !string.Equals(e.ShowAs, "workingElsewhere", StringComparison.OrdinalIgnoreCase)
                && (enabledSet is null || enabledSet.Contains(e.CalendarId)))
            .ToList();

        var nowLocal = TimeZoneInfo.ConvertTime(nowUtc, timeZone);
        var todayLocal = DateOnly.FromDateTime(nowLocal.DateTime);
        var roundedNowLocal = RoundUpToQuarterHour(nowLocal);

        var dates = new List<DateOnly>(targetDays);
        var cursor = startDate;
        // When computing multi-day slots late in the day after workday end, start from tomorrow so "3 workdays" returns 3 actionable days
        if (targetDays > 1 && cursor == todayLocal)
        {
            var todayWorkEnd = endHour == 24
                ? ToLocalOffset(todayLocal.AddDays(1), 0, 0, timeZone)
                : ToLocalOffset(todayLocal, endHour, 0, timeZone);
            if (roundedNowLocal >= todayWorkEnd)
            {
                cursor = cursor.AddDays(1);
            }
        }
        while (dates.Count < targetDays)
        {
            var isWeekend = cursor.DayOfWeek is DayOfWeek.Saturday or DayOfWeek.Sunday;
            if (!opts.SkipWeekends || targetDays == 1 || !isWeekend)
            {
                dates.Add(cursor);
            }

            cursor = cursor.AddDays(1);
        }

        var result = new List<DayFreeSlots>(dates.Count);

        foreach (var date in dates)
        {
            var workStart = ToLocalOffset(date, startHour, 0, timeZone);
            var workEnd = endHour == 24
                ? ToLocalOffset(date.AddDays(1), 0, 0, timeZone)
                : ToLocalOffset(date, endHour, 0, timeZone);

            if (date < todayLocal)
            {
                result.Add(new DayFreeSlots(date, []));
                continue;
            }

            var effectiveStart = date == todayLocal && roundedNowLocal > workStart
                ? roundedNowLocal
                : workStart;

            if (effectiveStart >= workEnd)
            {
                result.Add(new DayFreeSlots(date, []));
                continue;
            }

            var intervals = new List<(DateTimeOffset Start, DateTimeOffset End)>();
            foreach (var ev in busyEvents)
            {
                if (ev.IsAllDay)
                {
                    if (AllDayCoversDate(ev, date, timeZone))
                    {
                        intervals.Add((effectiveStart, workEnd));
                    }

                    continue;
                }

                var s = TimeZoneInfo.ConvertTime(ev.StartUtc, timeZone);
                var e = TimeZoneInfo.ConvertTime(ev.EndUtc, timeZone);
                if (e <= effectiveStart || s >= workEnd)
                {
                    continue;
                }

                var cs = s < effectiveStart ? effectiveStart : s;
                var ce = e > workEnd ? workEnd : e;
                if (ce > cs)
                {
                    intervals.Add((cs, ce));
                }
            }

            intervals.Sort((a, b) => a.Start.CompareTo(b.Start));
            var merged = new List<(DateTimeOffset Start, DateTimeOffset End)>();
            foreach (var iv in intervals)
            {
                if (merged.Count == 0 || iv.Start > merged[^1].End)
                {
                    merged.Add(iv);
                }
                else if (iv.End > merged[^1].End)
                {
                    merged[^1] = (merged[^1].Start, iv.End);
                }
            }

            var slots = new List<FreeSlot>();
            var freeStart = effectiveStart;
            foreach (var busy in merged)
            {
                if (busy.Start > freeStart && (busy.Start - freeStart).TotalMinutes >= minMins)
                {
                    slots.Add(new FreeSlot(freeStart, busy.Start));
                }

                if (busy.End > freeStart)
                {
                    freeStart = busy.End;
                }
            }

            if (workEnd > freeStart && (workEnd - freeStart).TotalMinutes >= minMins)
            {
                slots.Add(new FreeSlot(freeStart, workEnd));
            }

            result.Add(new DayFreeSlots(date, slots));
        }

        return result;
    }

    public static string Format(
        IReadOnlyList<DayFreeSlots> days,
        TimeZoneInfo timeZone,
        string language)
    {
        var lang = NormalizeLanguage(language);
        var culture = lang switch
        {
            "fr" => CultureInfo.GetCultureInfo("fr-FR"),
            "es" => CultureInfo.GetCultureInfo("es-ES"),
            "nl" => CultureInfo.GetCultureInfo("nl-NL"),
            "pt" => CultureInfo.GetCultureInfo("pt-PT"),
            _ => CultureInfo.GetCultureInfo("en-GB")
        };
        var withSlots = days.Where(d => d.Slots.Count > 0).ToList();
        if (withSlots.Count == 0)
        {
            return lang switch
            {
                "fr" => "Aucun créneau libre sur cette période.",
                "es" => "No hay huecos libres en este periodo.",
                "nl" => "Geen vrije tijdsloten in deze periode.",
                "pt" => "Sem horários livres neste período.",
                _ => "No free slots in this period."
            };
        }

        var sampleLocal = withSlots[0].Slots[0].StartLocal;
        var tzLabel = FormatTimeZoneLabel(timeZone, sampleLocal);
        var sb = new StringBuilder();
        sb.AppendLine(lang switch
        {
            "fr" => $"Disponibilités ({tzLabel}) :",
            "es" => $"Disponibilidad ({tzLabel}):",
            "nl" => $"Beschikbaarheid ({tzLabel}):",
            "pt" => $"Disponibilidade ({tzLabel}):",
            _ => $"Availability ({tzLabel}):"
        });

        foreach (var day in withSlots)
        {
            var dt = day.Date.ToDateTime(TimeOnly.MinValue);
            var dayLabel = dt.ToString("ddd d MMM", culture).TrimEnd('.');
            if (dayLabel.Length > 0)
            {
                dayLabel = char.ToUpper(dayLabel[0], culture) + dayLabel[1..];
            }

            var ranges = string.Join(", ", day.Slots.Select(s => $"{s.StartLocal:HH:mm}-{s.EndLocal:HH:mm}"));
            sb.AppendLine(lang == "fr" ? $"- {dayLabel} : {ranges}" : $"- {dayLabel}: {ranges}");
        }

        return sb.ToString().TrimEnd();
    }

    private static string NormalizeLanguage(string? language) =>
        language?.Trim().ToLowerInvariant() switch
        {
            "fr" => "fr",
            "es" => "es",
            "nl" => "nl",
            "pt" => "pt",
            _ => "en"
        };

    public static string FormatTimeZoneLabel(TimeZoneInfo tz, DateTimeOffset sample)
    {
        var isUkTz = tz.Id.Equals("GMT Standard Time", StringComparison.OrdinalIgnoreCase)
            || tz.Id.Equals("Europe/London", StringComparison.OrdinalIgnoreCase)
            || tz.StandardName.Contains("GMT", StringComparison.OrdinalIgnoreCase)
            || tz.StandardName.Contains("Greenwich", StringComparison.OrdinalIgnoreCase);

        if (isUkTz)
        {
            return tz.IsDaylightSavingTime(sample.DateTime) ? "BST" : "GMT";
        }

        var offset = tz.GetUtcOffset(sample.DateTime);
        if (offset == TimeSpan.Zero && tz.Id.Equals("UTC", StringComparison.OrdinalIgnoreCase))
        {
            return "UTC";
        }

        var sign = offset < TimeSpan.Zero ? "-" : "+";
        var abs = offset.Duration();
        return abs.Minutes == 0
            ? $"UTC{sign}{abs.Hours:00}:00"
            : $"UTC{sign}{abs.Hours:00}:{abs.Minutes:00}";
    }

    private static DateTimeOffset RoundUpToQuarterHour(DateTimeOffset dt)
    {
        var mod = dt.Minute % 15;
        var addMins = (mod == 0 && dt.Second == 0 && dt.Millisecond == 0) ? 0 : (15 - mod);
        var trimmed = dt.AddSeconds(-dt.Second).AddMilliseconds(-dt.Millisecond);
        return trimmed.AddMinutes(addMins);
    }

    private static DateTimeOffset ToLocalOffset(DateOnly date, int hour, int minute, TimeZoneInfo tz)
    {
        var dt = date.ToDateTime(new TimeOnly(hour, minute));
        if (tz.IsInvalidTime(dt))
        {
            dt = dt.AddHours(1);
        }

        return new DateTimeOffset(dt, tz.GetUtcOffset(dt));
    }

    private static bool AllDayCoversDate(CalendarEvent ev, DateOnly date, TimeZoneInfo tz)
    {
        var sDate = ev.StartUtc.Offset == TimeSpan.Zero && ev.StartUtc.TimeOfDay == TimeSpan.Zero
            ? DateOnly.FromDateTime(ev.StartUtc.UtcDateTime)
            : DateOnly.FromDateTime(TimeZoneInfo.ConvertTime(ev.StartUtc, tz).DateTime);
        var eDate = ev.EndUtc.Offset == TimeSpan.Zero && ev.EndUtc.TimeOfDay == TimeSpan.Zero
            ? DateOnly.FromDateTime(ev.EndUtc.UtcDateTime)
            : DateOnly.FromDateTime(TimeZoneInfo.ConvertTime(ev.EndUtc, tz).DateTime);
        return date >= sDate && date < eDate;
    }
}
