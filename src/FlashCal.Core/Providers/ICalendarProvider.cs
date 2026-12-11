using FlashCal.Core.Models;

namespace FlashCal.Core.Providers;

public interface ICalendarProvider
{
    string ProviderId { get; }
    string DisplayName { get; }
    bool SupportsWrite { get; }

    Task<bool> IsAvailableAsync(CancellationToken ct = default);
    Task<IReadOnlyList<CalendarSourceInfo>> GetCalendarsAsync(CancellationToken ct = default);
    Task<IReadOnlyList<CalendarCategory>> GetCategoriesAsync(CancellationToken ct = default);
    Task<IReadOnlyList<CalendarEvent>> GetEventsAsync(
        DateTimeOffset startUtc,
        DateTimeOffset endUtc,
        IReadOnlyCollection<string>? calendarIds = null,
        IReadOnlyDictionary<string, string>? categoryPresetMap = null,
        CancellationToken ct = default);
    Task RespondToEventAsync(string eventId, RsvpAction action, bool sendResponse = true, CancellationToken ct = default);
    Task<CalendarEvent?> CreateEventAsync(CreateEventRequest request, CancellationToken ct = default);
}
