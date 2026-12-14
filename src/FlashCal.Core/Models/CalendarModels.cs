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
    string? ColorToken = null,
    string ProviderId = "workiq");

public sealed class IcsFeedConfig
{
    public string Id { get; set; } = string.Empty;
    public string Name { get; set; } = string.Empty;
    public string? ProtectedUrl { get; set; }
    public string? Url { get; set; }
    public string ColorPreset { get; set; } = "preset4";
    public bool Enabled { get; set; } = true;
}

public sealed record IcsFeedSummary(
    string Id,
    string Name,
    string ColorPreset,
    bool Enabled,
    string HostHint,
    string? LastError = null);

public sealed record IcsFeedValidationResult(
    bool Ok,
    string? NormalizedUrl,
    string? SuggestedName,
    string? HostHint,
    int EventCount,
    string? Error = null);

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
    string? WebLink,
    int TotalAttendeeCount = 0);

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
    public string Language { get; set; } = "en";
    public List<string> EnabledCalendarIds { get; set; } = [];
    public bool ShowDeclined { get; set; } = true;
    public int HotkeyModifiers { get; set; } = 3; // MOD_ALT (1) | MOD_CONTROL (2)
    public string HotkeyKey { get; set; } = "C";
    public bool AutoStart { get; set; } = true;
    public int ReminderLeadMinutes { get; set; } = 10;
    public int SyncIntervalMinutes { get; set; } = 5;
    public int FullSyncIntervalMinutes { get; set; } = 20;
    public int WorkdayStartHour { get; set; } = 9;
    public int WorkdayEndHour { get; set; } = 18;
    public int MinFreeSlotMinutes { get; set; } = 30;
    public bool IsPinned { get; set; }
    public string? WorkIqPath { get; set; }
    public string? TimeZoneId { get; set; }
    public int? DetachedLeft { get; set; }
    public int? DetachedTop { get; set; }
    public int WindowWidth { get; set; } = 460;
    public int WindowHeight { get; set; } = 760;
    public List<IcsFeedConfig> IcsFeeds { get; set; } = [];
}
