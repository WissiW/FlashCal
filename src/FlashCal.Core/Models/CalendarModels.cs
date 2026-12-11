namespace FlashCal.Core.Models;

public sealed record CategoryColorTokens(
    string Surface,
    string Border,
    string Accent,
    string Text,
    string MutedText);

public sealed record CalendarSourceInfo(
    string Id,
    string Name,
    bool IsDefault,
    bool CanEdit,
    string? ColorToken = null);

public sealed record CalendarCategory(
    string Name,
    string ColorPreset,
    CategoryColorTokens Dark,
    CategoryColorTokens Light);

public sealed record CalendarAttendee(
    string Name,
    string Email,
    string Response,
    string Type);

public sealed record CalendarEvent(
    string Id,
    string CalendarId,
    string? SeriesMasterId,
    string Title,
    DateTimeOffset StartUtc,
    DateTimeOffset EndUtc,
    bool IsAllDay,
    bool IsCancelled,
    bool IsRecurring,
    string ShowAs,
    string ResponseStatus,
    string Location,
    string OrganizerName,
    string OrganizerEmail,
    IReadOnlyList<CalendarAttendee> Attendees,
    IReadOnlyList<string> Categories,
    string ColorPreset,
    string? JoinUrl,
    string? TeamsDeepLink,
    bool IsOnlineMeeting,
    string? WebLink);

public enum RsvpAction
{
    Accept,
    Tentative,
    Decline
}

public sealed record CreateEventRequest(
    string Title,
    DateTimeOffset StartUtc,
    DateTimeOffset EndUtc,
    bool IsAllDay,
    bool IsOnlineMeeting,
    string? Location = null,
    IReadOnlyList<string>? AttendeeEmails = null,
    string? CalendarId = null);

public sealed record SyncSnapshot(
    DateTimeOffset SyncedAtUtc,
    IReadOnlyList<CalendarSourceInfo> Calendars,
    IReadOnlyList<CalendarCategory> Categories,
    IReadOnlyList<CalendarEvent> Events,
    string? LastError = null)
{
    public static SyncSnapshot Empty { get; } = new(
        DateTimeOffset.MinValue,
        [],
        [],
        [],
        null);
}

public sealed record PositionedTimelineEvent(
    CalendarEvent Event,
    double TopMinutes,
    double DurationMinutes,
    int LaneIndex,
    int LaneCount,
    int LaneSpan);

public sealed record DayLayoutResult(
    DateOnly Date,
    IReadOnlyList<CalendarEvent> AllDayEvents,
    IReadOnlyList<PositionedTimelineEvent> TimedEvents);

public sealed record ContextualNextMeeting(
    CalendarEvent Event,
    bool IsLive,
    int MinutesUntilStart,
    int MinutesRemaining);

public sealed class AppSettings
{
    public string Theme { get; set; } = "dark";
    public string Language { get; set; } = "fr";
    public List<string> EnabledCalendarIds { get; set; } = [];
    public bool ShowDeclined { get; set; } = true;
    public int HotkeyModifiers { get; set; } = 3; // MOD_ALT (1) | MOD_CONTROL (2)
    public string HotkeyKey { get; set; } = "C";
    public bool AutoStart { get; set; } = true;
    public int ReminderLeadMinutes { get; set; } = 10;
    public int SyncIntervalMinutes { get; set; } = 3;
    public bool IsPinned { get; set; }
    public string? WorkIqPath { get; set; }
    public string? TimeZoneId { get; set; }
    public int? DetachedLeft { get; set; }
    public int? DetachedTop { get; set; }
    public int WindowWidth { get; set; } = 460;
    public int WindowHeight { get; set; } = 760;
}
