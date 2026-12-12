using FlashCal.Core.Models;

namespace FlashCal.Core.Services;

public static class TimelineLayoutEngine
{
    public const double MinimumVisualDurationMinutes = 24.0;

    public static DayLayoutResult BuildDayLayout(
        DateOnly date,
        IEnumerable<CalendarEvent> events,
        TimeZoneInfo timeZone,
        bool includeDeclined = true)
    {
        var dayStartLocal = new DateTime(date.Year, date.Month, date.Day, 0, 0, 0, DateTimeKind.Unspecified);
        if (timeZone.IsInvalidTime(dayStartLocal))
        {
            dayStartLocal = dayStartLocal.AddHours(1);
        }

        var dayEndLocal = dayStartLocal.Date.AddDays(1);
        if (timeZone.IsInvalidTime(dayEndLocal))
        {
            dayEndLocal = dayEndLocal.AddHours(1);
        }

        var dayStartUtc = new DateTimeOffset(dayStartLocal, timeZone.GetUtcOffset(dayStartLocal)).ToUniversalTime();
        var dayEndUtc = new DateTimeOffset(dayEndLocal, timeZone.GetUtcOffset(dayEndLocal)).ToUniversalTime();

        var allDay = new List<CalendarEvent>();
        var timedRaw = new List<(CalendarEvent Event, double Top, double EndVisual, double Duration)>();

        foreach (var ev in events)
        {
            if (ev.IsCancelled)
            {
                continue;
            }

            if (!includeDeclined && string.Equals(ev.ResponseStatus, "declined", StringComparison.OrdinalIgnoreCase))
            {
                continue;
            }

            if (ev.IsAllDay)
            {
                // Graph all-day events run midnight-to-midnight in UTC or local date bounds
                var startDate = DateOnly.FromDateTime(TimeZoneInfo.ConvertTime(ev.StartUtc, timeZone).DateTime);
                var endLocalDt = TimeZoneInfo.ConvertTime(ev.EndUtc, timeZone).DateTime;
                var endDateExclusive = endLocalDt.TimeOfDay == TimeSpan.Zero
                    ? DateOnly.FromDateTime(endLocalDt)
                    : DateOnly.FromDateTime(endLocalDt).AddDays(1);

                // Also handle UTC midnight-aligned Graph all-day events
                if (ev.StartUtc.TimeOfDay == TimeSpan.Zero && ev.EndUtc.TimeOfDay == TimeSpan.Zero)
                {
                    startDate = DateOnly.FromDateTime(ev.StartUtc.UtcDateTime);
                    endDateExclusive = DateOnly.FromDateTime(ev.EndUtc.UtcDateTime);
                }

                if (date >= startDate && date < endDateExclusive)
                {
                    allDay.Add(ev);
                }

                continue;
            }

            if (ev.EndUtc <= dayStartUtc || ev.StartUtc >= dayEndUtc)
            {
                continue;
            }

            var clampedStart = ev.StartUtc < dayStartUtc ? dayStartUtc : ev.StartUtc;
            var clampedEnd = ev.EndUtc > dayEndUtc ? dayEndUtc : ev.EndUtc;

            var topMinutes = (clampedStart - dayStartUtc).TotalMinutes;
            var actualDuration = Math.Max(1.0, (clampedEnd - clampedStart).TotalMinutes);
            var visualDuration = Math.Min(1440.0 - topMinutes, Math.Max(actualDuration, MinimumVisualDurationMinutes));

            timedRaw.Add((ev, topMinutes, topMinutes + visualDuration, actualDuration));
        }

        allDay.Sort((a, b) => string.Compare(a.Title, b.Title, StringComparison.OrdinalIgnoreCase));

        timedRaw.Sort((a, b) =>
        {
            var cmp = a.Top.CompareTo(b.Top);
            if (cmp != 0)
            {
                return cmp;
            }

            cmp = b.Duration.CompareTo(a.Duration);
            if (cmp != 0)
            {
                return cmp;
            }

            return string.Compare(a.Event.Title, b.Event.Title, StringComparison.OrdinalIgnoreCase);
        });

        var positioned = new List<PositionedTimelineEvent>(timedRaw.Count);

        // Partition into overlap clusters
        var cluster = new List<(CalendarEvent Event, double Top, double EndVisual, double Duration)>();
        double clusterMaxEnd = -1;

        void FlushCluster()
        {
            if (cluster.Count == 0)
            {
                return;
            }

            var laneEndTimes = new List<double>();
            var assigned = new List<(CalendarEvent Event, double Top, double EndVisual, double Duration, int Lane)>(cluster.Count);

            foreach (var item in cluster)
            {
                int chosenLane = -1;
                for (int i = 0; i < laneEndTimes.Count; i++)
                {
                    if (laneEndTimes[i] <= item.Top + 0.01)
                    {
                        chosenLane = i;
                        break;
                    }
                }

                if (chosenLane == -1)
                {
                    chosenLane = laneEndTimes.Count;
                    laneEndTimes.Add(item.EndVisual);
                }
                else
                {
                    laneEndTimes[chosenLane] = item.EndVisual;
                }

                assigned.Add((item.Event, item.Top, item.EndVisual, item.Duration, chosenLane));
            }

            int totalLanes = laneEndTimes.Count;

            // Expand lane span when adjacent columns right of this item are free during its visual range
            foreach (var item in assigned)
            {
                int span = 1;
                for (int nextLane = item.Lane + 1; nextLane < totalLanes; nextLane++)
                {
                    bool blocked = false;
                    foreach (var other in assigned)
                    {
                        if (other.Lane == nextLane && other.Top < item.EndVisual - 0.01 && other.EndVisual > item.Top + 0.01)
                        {
                            blocked = true;
                            break;
                        }
                    }

                    if (blocked)
                    {
                        break;
                    }

                    span++;
                }

                positioned.Add(new PositionedTimelineEvent(
                    item.Event,
                    item.Top,
                    item.Duration,
                    item.Lane,
                    totalLanes,
                    span));
            }

            cluster.Clear();
            clusterMaxEnd = -1;
        }

        foreach (var item in timedRaw)
        {
            if (cluster.Count == 0 || item.Top < clusterMaxEnd - 0.01)
            {
                cluster.Add(item);
                if (item.EndVisual > clusterMaxEnd)
                {
                    clusterMaxEnd = item.EndVisual;
                }
            }
            else
            {
                FlushCluster();
                cluster.Add(item);
                clusterMaxEnd = item.EndVisual;
            }
        }

        FlushCluster();

        return new DayLayoutResult(date, allDay, positioned);
    }

    public static ContextualNextMeeting? FindContextualNextMeeting(
        IEnumerable<CalendarEvent> events,
        DateTimeOffset nowUtc,
        int leadWindowMinutes = 15)
    {
        var eligible = events
            .Where(e =>
                !e.IsCancelled
                && !e.IsAllDay
                && !string.Equals(e.ResponseStatus, "declined", StringComparison.OrdinalIgnoreCase)
                && e.EndUtc > nowUtc)
            .ToList();

        // Priority 1: currently live meeting (started <= now < end), prefer joinable meetings
        var live = eligible
            .Where(e => e.StartUtc <= nowUtc && e.EndUtc > nowUtc)
            .OrderByDescending(e => !string.IsNullOrEmpty(e.JoinUrl))
            .ThenBy(e => e.EndUtc)
            .FirstOrDefault();

        // Priority 2: starting within leadWindowMinutes (if something starts in <= 5 min, it beats a long background live block)
        var upcoming = eligible
            .Where(e => e.StartUtc > nowUtc && (e.StartUtc - nowUtc).TotalMinutes <= leadWindowMinutes)
            .OrderBy(e => e.StartUtc)
            .ThenByDescending(e => !string.IsNullOrEmpty(e.JoinUrl))
            .FirstOrDefault();

        if (upcoming is not null && (live is null || (upcoming.StartUtc - nowUtc).TotalMinutes <= 5.0))
        {
            var minsUntil = Math.Max(1, (int)Math.Ceiling((upcoming.StartUtc - nowUtc).TotalMinutes));
            var minsRem = Math.Max(1, (int)Math.Ceiling((upcoming.EndUtc - upcoming.StartUtc).TotalMinutes));
            return new ContextualNextMeeting(upcoming, false, minsUntil, minsRem);
        }

        if (live is not null)
        {
            var minsRem = Math.Max(1, (int)Math.Ceiling((live.EndUtc - nowUtc).TotalMinutes));
            return new ContextualNextMeeting(live, true, 0, minsRem);
        }

        return null;
    }
}
