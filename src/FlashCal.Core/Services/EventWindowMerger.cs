using FlashCal.Core.Models;

namespace FlashCal.Core.Services;

public static class EventWindowMerger
{
    /// <summary>
    /// Replaces cached events inside [windowStartUtc, windowEndUtc) for the refreshed calendars
    /// while preserving cached events outside that window (and events from other calendars).
    /// </summary>
    public static List<CalendarEvent> MergeWindow(
        IReadOnlyList<CalendarEvent> existingEvents,
        IReadOnlyList<CalendarEvent> freshEvents,
        DateTimeOffset windowStartUtc,
        DateTimeOffset windowEndUtc,
        IReadOnlyCollection<string>? refreshedCalendarIds = null)
    {
        var refreshedSet = refreshedCalendarIds is { Count: > 0 }
            ? new HashSet<string>(refreshedCalendarIds, StringComparer.Ordinal)
            : null;

        var merged = new List<CalendarEvent>(existingEvents.Count + freshEvents.Count);
        var seen = new HashSet<string>(StringComparer.Ordinal);

        // 1. Add fresh events first so updated versions win on boundary overlaps
        foreach (var ev in freshEvents)
        {
            var key = BuildKey(ev);
            if (seen.Add(key))
            {
                merged.Add(ev);
            }
        }

        // 2. Keep existing events that are outside the refreshed window or belong to non-refreshed calendars
        foreach (var ev in existingEvents)
        {
            var overlapsWindow = ev.EndUtc > windowStartUtc && ev.StartUtc < windowEndUtc;
            var calendarRefreshed = refreshedSet is null || refreshedSet.Contains(ev.CalendarId);

            if (overlapsWindow && calendarRefreshed)
            {
                continue;
            }

            var key = BuildKey(ev);
            if (seen.Add(key))
            {
                merged.Add(ev);
            }
        }

        return merged
            .OrderBy(e => e.StartUtc)
            .ThenBy(e => e.EndUtc)
            .ThenBy(e => e.Title, StringComparer.OrdinalIgnoreCase)
            .ToList();
    }

    private static string BuildKey(CalendarEvent ev) => $"{ev.CalendarId}::{ev.Id}";
}
