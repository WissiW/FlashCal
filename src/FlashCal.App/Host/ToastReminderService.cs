using System.Security;
using FlashCal.Core.Models;
using FlashCal.Core.Services;
using Microsoft.Win32;
using Windows.Data.Xml.Dom;
using Windows.UI.Notifications;

namespace FlashCal.App.Host;

internal sealed class ToastReminderService : IDisposable
{
    public const string AppUserModelId = "FlashCal.App";

    private readonly Func<SyncSnapshot> _getSnapshot;
    private readonly Func<AppSettings> _getSettings;
    private readonly Action<string, string> _fallbackNotify;
    private readonly HashSet<string> _notifiedKeys = new(StringComparer.Ordinal);
    private readonly System.Threading.Timer _timer;

    public ToastReminderService(
        Func<SyncSnapshot> getSnapshot,
        Func<AppSettings> getSettings,
        Action<string, string> fallbackNotify)
    {
        _getSnapshot = getSnapshot;
        _getSettings = getSettings;
        _fallbackNotify = fallbackNotify;
        EnsureAumidRegistered();
        _timer = new System.Threading.Timer(_ => CheckReminders(), null, TimeSpan.FromSeconds(15), TimeSpan.FromSeconds(30));
    }

    public static void EnsureAumidRegistered()
    {
        try
        {
            using var key = Registry.CurrentUser.CreateSubKey($@"Software\Classes\AppUserModelId\{AppUserModelId}");
            if (key is null)
            {
                return;
            }

            key.SetValue("DisplayName", "FlashCal", RegistryValueKind.String);
            var iconPath = Path.Combine(AppContext.BaseDirectory, "Assets", "flashcal.ico");
            if (File.Exists(iconPath))
            {
                key.SetValue("IconUri", iconPath, RegistryValueKind.String);
            }
        }
        catch
        {
            // Keep reminders functional via tray balloon fallback if registry write is blocked
        }
    }

    private void CheckReminders()
    {
        try
        {
            var settings = _getSettings();
            if (settings.ReminderLeadMinutes <= 0)
            {
                return;
            }

            var snapshot = _getSnapshot();
            if (snapshot.Events.Count == 0)
            {
                return;
            }

            var nowUtc = DateTimeOffset.UtcNow;
            var lead = TimeSpan.FromMinutes(settings.ReminderLeadMinutes);
            var enabledSet = settings.EnabledCalendarIds.Count > 0
                ? new HashSet<string>(settings.EnabledCalendarIds, StringComparer.Ordinal)
                : null;

            foreach (var ev in snapshot.Events)
            {
                if (ev.IsCancelled || ev.IsAllDay)
                {
                    continue;
                }

                if (string.Equals(ev.ResponseStatus, "declined", StringComparison.OrdinalIgnoreCase))
                {
                    continue;
                }

                if (enabledSet is not null && !enabledSet.Contains(ev.CalendarId))
                {
                    continue;
                }

                var delta = ev.StartUtc - nowUtc;
                if (delta <= TimeSpan.Zero || delta > lead)
                {
                    continue;
                }

                var key = $"{ev.Id}|{ev.StartUtc.UtcTicks}";
                if (!_notifiedKeys.Add(key))
                {
                    continue;
                }

                ShowReminder(ev, settings.Language);
            }

            if (_notifiedKeys.Count > 400)
            {
                _notifiedKeys.Clear();
            }
        }
        catch
        {
            // Keep reminder loop resilient
        }
    }

    private void ShowReminder(CalendarEvent ev, string language)
    {
        var lang = language?.Trim().ToLowerInvariant() switch
        {
            "fr" => "fr",
            "es" => "es",
            "nl" => "nl",
            "pt" => "pt",
            _ => "en"
        };
        var localStart = ev.StartUtc.ToLocalTime();
        var localEnd = ev.EndUtc.ToLocalTime();
        var timeLine = $"{localStart:HH:mm} - {localEnd:HH:mm}";
        var subtitle = string.IsNullOrWhiteSpace(ev.Location) ? timeLine : $"{timeLine} | {ev.Location}";
        var safeHttps = MeetingLinkResolver.SanitizeHttpsUrl(ev.JoinUrl);
        var providerName = MeetingLinkResolver.GetMeetingProviderName(safeHttps);
        var joinText = providerName is not null
            ? lang switch
            {
                "fr" => $"Rejoindre {providerName}",
                "es" => $"Unirse a {providerName}",
                "nl" => $"Deelnemen aan {providerName}",
                "pt" => $"Entrar em {providerName}",
                _ => $"Join {providerName}"
            }
            : lang switch
            {
                "fr" => "Rejoindre",
                "es" => "Unirse",
                "nl" => "Deelnemen",
                "pt" => "Entrar",
                _ => "Join"
            };
        var safeDeep = MeetingLinkResolver.ToTeamsDeepLink(safeHttps);
        var joinTarget = safeDeep ?? safeHttps;

        try
        {
            var safeTitle = SecurityElement.Escape(ev.Title) ?? "Meeting";
            var safeSub = SecurityElement.Escape(subtitle) ?? timeLine;
            var safeJoinText = SecurityElement.Escape(joinText) ?? "Join";
            var actionXml = string.Empty;

            if (!string.IsNullOrWhiteSpace(joinTarget))
            {
                var safeTarget = SecurityElement.Escape(joinTarget);
                actionXml = $"""
                    <actions>
                      <action content="{safeJoinText}" activationType="protocol" arguments="{safeTarget}" />
                    </actions>
                """;
            }

            var xmlString = $"""
                <toast scenario="reminder">
                  <visual>
                    <binding template="ToastGeneric">
                      <text>{safeTitle}</text>
                      <text>{safeSub}</text>
                    </binding>
                  </visual>
                  {actionXml}
                </toast>
                """;

            var doc = new XmlDocument();
            doc.LoadXml(xmlString);
            var toast = new ToastNotification(doc);
            ToastNotificationManager.CreateToastNotifier(AppUserModelId).Show(toast);
        }
        catch
        {
            _fallbackNotify(ev.Title, subtitle);
        }
    }

    public void Dispose()
    {
        _timer.Dispose();
    }
}
