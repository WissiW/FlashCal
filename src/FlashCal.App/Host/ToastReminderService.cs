using System.Security;
using FlashCal.Core.Models;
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
        _timer = new System.Threading.Timer(_ => CheckReminders(), null, TimeSpan.FromSeconds(15), TimeSpan.FromSeconds(30));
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
        var isFr = !string.Equals(language, "en", StringComparison.OrdinalIgnoreCase);
        var localStart = ev.StartUtc.ToLocalTime();
        var localEnd = ev.EndUtc.ToLocalTime();
        var timeLine = $"{localStart:HH:mm} - {localEnd:HH:mm}";
        var subtitle = string.IsNullOrWhiteSpace(ev.Location) ? timeLine : $"{timeLine} | {ev.Location}";
        var joinText = isFr ? "Rejoindre Teams" : "Join Teams";
        var joinTarget = ev.TeamsDeepLink ?? ev.JoinUrl;

        try
        {
            var safeTitle = SecurityElement.Escape(ev.Title) ?? "Meeting";
            var safeSub = SecurityElement.Escape(subtitle) ?? timeLine;
            var actionXml = string.Empty;

            if (!string.IsNullOrWhiteSpace(joinTarget))
            {
                var safeTarget = SecurityElement.Escape(joinTarget);
                actionXml = $"""
                    <actions>
                      <action content="{joinText}" activationType="protocol" arguments="{safeTarget}" />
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
