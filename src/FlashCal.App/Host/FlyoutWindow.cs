using System.Drawing;
using System.Text.Json;
using FlashCal.Core.Models;
using Microsoft.Web.WebView2.Core;
using Microsoft.Web.WebView2.WinForms;

namespace FlashCal.App.Host;

internal sealed class FlyoutWindow : Form
{
    private const string VirtualHostName = "app.flashcal.local";

    private static readonly JsonSerializerOptions JsonOptions = new()
    {
        PropertyNamingPolicy = JsonNamingPolicy.CamelCase
    };

    private readonly SyncCoordinator _coordinator;
    private readonly TrayAndHotkeyService _trayService;
    private readonly Action _quitAction;
    private readonly WebView2 _webView;
    private readonly string _wwwrootPath;
    private bool _webReady;
    private DateTimeOffset _lastDeactivatedUtc = DateTimeOffset.MinValue;
    private DateTimeOffset _lastShownUtc = DateTimeOffset.MinValue;
    private bool _allowExit;

    public FlyoutWindow(
        SyncCoordinator coordinator,
        TrayAndHotkeyService trayService,
        Icon appIcon,
        Action quitAction)
    {
        _coordinator = coordinator;
        _trayService = trayService;
        _quitAction = quitAction;
        _wwwrootPath = Path.Combine(AppContext.BaseDirectory, "wwwroot");

        Text = "FlashCal";
        Icon = (Icon)appIcon.Clone();
        FormBorderStyle = FormBorderStyle.None;
        StartPosition = FormStartPosition.Manual;
        ShowInTaskbar = true;
        KeyPreview = true;
        var initScale = DeviceDpi > 0 ? DeviceDpi / 96.0 : 1.0;
        var initW = (int)Math.Round(Math.Clamp(_coordinator.Settings.WindowWidth, 400, 680) * initScale);
        var initH = (int)Math.Round(Math.Clamp(_coordinator.Settings.WindowHeight, 560, 1000) * initScale);
        Size = new Size(initW, initH);
        MinimumSize = new Size((int)Math.Round(380 * initScale), (int)Math.Round(520 * initScale));
        BackColor = IsDarkTheme() ? Color.FromArgb(28, 28, 31) : Color.FromArgb(246, 247, 249);
        TopMost = _coordinator.Settings.IsPinned;

        _webView = new WebView2
        {
            Dock = DockStyle.Fill,
            DefaultBackgroundColor = BackColor
        };
        Controls.Add(_webView);

        _coordinator.StateChanged += () => SafeUi(PushFullState);
        _coordinator.SyncStatusChanged += (syncing, err) => SafeUi(() => PostToWeb(new
        {
            type = "syncStatus",
            isSyncing = syncing,
            error = err
        }));

        // Ensure HWND exists so WebView2 can pre-warm before first click
        _ = Handle;
        ApplyThemeChrome();
    }

    public async Task InitializeWebViewAsync()
    {
        var userDataDir = Path.Combine(
            Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),
            "FlashCal",
            "WebView2");
        Directory.CreateDirectory(userDataDir);

        var env = await CoreWebView2Environment.CreateAsync(null, userDataDir);
        await _webView.EnsureCoreWebView2Async(env);

        var core = _webView.CoreWebView2;
        core.Settings.AreDefaultContextMenusEnabled = false;
        core.Settings.IsStatusBarEnabled = false;
        core.Settings.IsZoomControlEnabled = false;
#if !DEBUG
        core.Settings.AreDevToolsEnabled = false;
#endif
        core.SetVirtualHostNameToFolderMapping(
            VirtualHostName,
            _wwwrootPath,
            CoreWebView2HostResourceAccessKind.Allow);

        core.WebMessageReceived += OnWebMessageReceived;
        core.NavigationCompleted += (_, _) =>
        {
            _webReady = true;
            PushFullState();
        };

        core.Navigate($"https://{VirtualHostName}/index.html");
    }

    public void ToggleFlyout(Point? anchorPoint)
    {
        // Prevent hide-then-immediate-reshow bounce when user clicks tray/taskbar icon while open
        if (!Visible && (DateTimeOffset.UtcNow - _lastDeactivatedUtc).TotalMilliseconds < 240)
        {
            return;
        }

        if (Visible && !_coordinator.Settings.IsPinned)
        {
            HideFlyout();
            return;
        }

        if (Visible && _coordinator.Settings.IsPinned)
        {
            if (Form.ActiveForm == this)
            {
                HideFlyout();
                return;
            }
        }

        ShowFlyout(anchorPoint);
    }

    public void ShowFlyout(Point? anchorPoint = null)
    {
        ApplyThemeChrome();
        PositionWindow(anchorPoint);

        _lastShownUtc = DateTimeOffset.UtcNow;
        if (!Visible)
        {
            Show();
        }

        if (WindowState == FormWindowState.Minimized)
        {
            WindowState = FormWindowState.Normal;
        }

        _ = NativeWin32.ShowWindow(Handle, NativeWin32.SW_SHOW);
        Activate();
        _ = NativeWin32.SetForegroundWindow(Handle);
        _webView.Focus();

        PostToWeb(new { type = "windowShown" });
    }

    public void HideFlyout()
    {
        if (Visible)
        {
            Hide();
        }
    }

    public void PrepareForExit()
    {
        _allowExit = true;
        Close();
    }

    protected override void OnDeactivate(EventArgs e)
    {
        base.OnDeactivate(e);
        if (_coordinator.Settings.IsPinned)
        {
            return;
        }

        if ((DateTimeOffset.UtcNow - _lastShownUtc).TotalMilliseconds < 250)
        {
            return;
        }

        _lastDeactivatedUtc = DateTimeOffset.UtcNow;
        HideFlyout();
    }

    protected override void OnFormClosing(FormClosingEventArgs e)
    {
        if (!_allowExit && e.CloseReason == CloseReason.UserClosing)
        {
            e.Cancel = true;
            HideFlyout();
            return;
        }

        base.OnFormClosing(e);
    }

    protected override void OnLocationChanged(EventArgs e)
    {
        base.OnLocationChanged(e);
        if (Visible && _coordinator.Settings.IsPinned)
        {
            var left = Left;
            var top = Top;
            _ = _coordinator.SaveSettingsAsync(s =>
            {
                s.DetachedLeft = left;
                s.DetachedTop = top;
            });
        }
    }

    private void PositionWindow(Point? anchorPoint)
    {
        if (_coordinator.Settings.IsPinned
            && _coordinator.Settings.DetachedLeft is int savedX
            && _coordinator.Settings.DetachedTop is int savedY)
        {
            var screenForSaved = Screen.FromPoint(new Point(savedX, savedY));
            var workSaved = screenForSaved.WorkingArea;
            var cx = Math.Clamp(savedX, workSaved.Left, Math.Max(workSaved.Left, workSaved.Right - Width));
            var cy = Math.Clamp(savedY, workSaved.Top, Math.Max(workSaved.Top, workSaved.Bottom - Height));
            Location = new Point(cx, cy);
            return;
        }

        var refPoint = anchorPoint ?? Cursor.Position;
        var screen = Screen.FromPoint(refPoint);
        var work = screen.WorkingArea;
        var bounds = screen.Bounds;
        var scale = DeviceDpi > 0 ? DeviceDpi / 96.0 : 1.0;
        var gap = (int)Math.Round(10 * scale);

        // Scale logical DIPs to physical pixels for crisp HiDPI sizing matching Windows 11 taskbar flyouts
        var logicalWidth = Math.Clamp(_coordinator.Settings.WindowWidth, 400, 680);
        var logicalHeight = Math.Clamp(_coordinator.Settings.WindowHeight, 560, 1000);
        var targetWidth = Math.Min((int)Math.Round(logicalWidth * scale), work.Width - gap * 2);
        var targetHeight = Math.Min((int)Math.Round(logicalHeight * scale), work.Height - gap * 2);
        if (Width != targetWidth || Height != targetHeight)
        {
            Size = new Size(targetWidth, targetHeight);
        }

        int x;
        int y;

        if (work.Top > bounds.Top)
        {
            // Taskbar on top
            x = anchorPoint.HasValue ? anchorPoint.Value.X - Width / 2 : work.Right - Width - gap;
            y = work.Top + gap;
        }
        else if (work.Left > bounds.Left)
        {
            // Taskbar on left
            x = work.Left + gap;
            y = anchorPoint.HasValue ? anchorPoint.Value.Y - Height / 2 : work.Bottom - Height - gap;
        }
        else if (work.Right < bounds.Right)
        {
            // Taskbar on right
            x = work.Right - Width - gap;
            y = anchorPoint.HasValue ? anchorPoint.Value.Y - Height / 2 : work.Bottom - Height - gap;
        }
        else
        {
            // Standard bottom taskbar
            x = anchorPoint.HasValue ? anchorPoint.Value.X - Width / 2 : work.Right - Width - gap;
            y = work.Bottom - Height - gap;
        }

        x = Math.Clamp(x, work.Left + gap, Math.Max(work.Left + gap, work.Right - Width - gap));
        y = Math.Clamp(y, work.Top + gap, Math.Max(work.Top + gap, work.Bottom - Height - gap));
        Location = new Point(x, y);
    }

    private void ApplyThemeChrome()
    {
        var dark = IsDarkTheme();
        var bg = dark ? Color.FromArgb(28, 28, 31) : Color.FromArgb(246, 247, 249);
        BackColor = bg;
        _webView.DefaultBackgroundColor = bg;
        NativeWin32.ApplyWin11Style(Handle, dark);
    }

    private bool IsDarkTheme() =>
        !string.Equals(_coordinator.Settings.Theme, "light", StringComparison.OrdinalIgnoreCase);

    private void PushFullState()
    {
        if (!_webReady)
        {
            return;
        }

        ApplyThemeChrome();
        TopMost = _coordinator.Settings.IsPinned;
        _trayService.UpdateLanguage(_coordinator.Settings.Language);

        var s = _coordinator.Settings;
        PostToWeb(new
        {
            type = "state",
            settings = new
            {
                theme = s.Theme,
                language = s.Language,
                enabledCalendarIds = s.EnabledCalendarIds,
                showDeclined = s.ShowDeclined,
                autoStart = s.AutoStart,
                reminderLeadMinutes = s.ReminderLeadMinutes,
                syncIntervalMinutes = s.SyncIntervalMinutes,
                isPinned = s.IsPinned
            },
            icsFeeds = _coordinator.GetIcsFeedSummaries(),
            snapshot = _coordinator.Snapshot,
            isSyncing = _coordinator.IsSyncing,
            providerName = _coordinator.ProviderDisplayName,
            canWrite = _coordinator.SupportsWrite,
            hotkeyDisplay = TrayAndHotkeyService.FormatHotkey(
                s.HotkeyModifiers,
                s.HotkeyKey)
        });
    }

    private void PostToWeb(object message)
    {
        if (!_webReady || _webView.CoreWebView2 is null)
        {
            return;
        }

        var json = JsonSerializer.Serialize(message, JsonOptions);
        _webView.CoreWebView2.PostWebMessageAsJson(json);
    }

    private void OnWebMessageReceived(object? sender, CoreWebView2WebMessageReceivedEventArgs e)
    {
        try
        {
            using var doc = JsonDocument.Parse(e.WebMessageAsJson);
            var root = doc.RootElement;
            if (!root.TryGetProperty("type", out var typeProp))
            {
                return;
            }

            var type = typeProp.GetString() ?? string.Empty;

            switch (type)
            {
                case "ready":
                    _webReady = true;
                    PushFullState();
                    break;

                case "sync":
                    _ = _coordinator.SyncAsync(forceMetadata: true);
                    break;

                case "hide":
                    HideFlyout();
                    break;

                case "quit":
                    _quitAction();
                    break;

                case "beginDrag":
                    if (_coordinator.Settings.IsPinned)
                    {
                        _ = NativeWin32.ReleaseCapture();
                        _ = NativeWin32.SendMessage(Handle, NativeWin32.WM_NCLBUTTONDOWN, (IntPtr)NativeWin32.HTCAPTION, IntPtr.Zero);
                    }
                    break;

                case "setPinned":
                    var pinned = root.TryGetProperty("isPinned", out var p) && p.ValueKind == JsonValueKind.True;
                    TopMost = pinned;
                    _ = _coordinator.SaveSettingsAsync(s =>
                    {
                        s.IsPinned = pinned;
                        if (pinned)
                        {
                            s.DetachedLeft = Left;
                            s.DetachedTop = Top;
                        }
                    });
                    break;

                case "setEnabledCalendars":
                    if (root.TryGetProperty("calendarIds", out var calsEl) && calsEl.ValueKind == JsonValueKind.Array)
                    {
                        var ids = calsEl.EnumerateArray()
                            .Select(x => x.GetString() ?? string.Empty)
                            .Where(x => !string.IsNullOrWhiteSpace(x))
                            .ToList();
                        _ = _coordinator.SetEnabledCalendarsAsync(ids);
                    }
                    break;

                case "updateSettings":
                    _ = HandleUpdateSettingsAsync(root.Clone());
                    break;

                case "joinMeeting":
                    var deep = root.TryGetProperty("deepLink", out var dl) ? dl.GetString() : null;
                    var fb = root.TryGetProperty("fallbackUrl", out var fl) ? fl.GetString() : null;
                    if (ExternalLauncher.JoinMeeting(deep, fb) && !_coordinator.Settings.IsPinned)
                    {
                        HideFlyout();
                    }
                    break;

                case "openExternal":
                    var url = root.TryGetProperty("url", out var ul) ? ul.GetString() : null;
                    if (ExternalLauncher.OpenHttpsUrl(url) && !_coordinator.Settings.IsPinned)
                    {
                        HideFlyout();
                    }
                    break;

                case "copyText":
                    var txt = root.TryGetProperty("text", out var tl) ? tl.GetString() : null;
                    if (!string.IsNullOrWhiteSpace(txt))
                    {
                        Clipboard.SetText(txt);
                    }
                    break;

                case "rsvp":
                    var evId = root.TryGetProperty("eventId", out var eid) ? eid.GetString() : null;
                    var actStr = root.TryGetProperty("action", out var act) ? act.GetString() : null;
                    if (!string.IsNullOrWhiteSpace(evId) && !string.IsNullOrWhiteSpace(actStr))
                    {
                        var rsvp = actStr.ToLowerInvariant() switch
                        {
                            "accept" => RsvpAction.Accept,
                            "tentative" => RsvpAction.Tentative,
                            "decline" => RsvpAction.Decline,
                            _ => (RsvpAction?)null
                        };
                        if (rsvp.HasValue)
                        {
                            _ = _coordinator.RespondToEventAsync(evId, rsvp.Value);
                        }
                    }
                    break;

                case "createEvent":
                    _ = HandleCreateEventAsync(root.Clone());
                    break;

                case "addIcsFeed":
                    _ = HandleAddIcsFeedAsync(root.Clone());
                    break;

                case "updateIcsFeed":
                    _ = HandleUpdateIcsFeedAsync(root.Clone());
                    break;

                case "removeIcsFeed":
                    var removeId = root.TryGetProperty("id", out var ridEl) ? ridEl.GetString() : null;
                    if (!string.IsNullOrWhiteSpace(removeId))
                    {
                        _ = _coordinator.RemoveIcsFeedAsync(removeId);
                    }
                    break;
            }
        }
        catch
        {
            // Ignore malformed bridge messages
        }
    }

    private async Task HandleUpdateSettingsAsync(JsonElement root)
    {
        bool? autoStartChange = null;
        await _coordinator.SaveSettingsAsync(s =>
        {
            if (root.TryGetProperty("theme", out var th) && th.GetString() is { Length: > 0 } theme)
            {
                s.Theme = theme;
            }
            if (root.TryGetProperty("language", out var lg) && lg.GetString() is { Length: > 0 } lang)
            {
                s.Language = lang;
            }
            if (root.TryGetProperty("showDeclined", out var sd) && (sd.ValueKind == JsonValueKind.True || sd.ValueKind == JsonValueKind.False))
            {
                s.ShowDeclined = sd.GetBoolean();
            }
            if (root.TryGetProperty("reminderLeadMinutes", out var rl) && rl.TryGetInt32(out var lead))
            {
                s.ReminderLeadMinutes = Math.Clamp(lead, 0, 60);
            }
            if (root.TryGetProperty("autoStart", out var aus) && (aus.ValueKind == JsonValueKind.True || aus.ValueKind == JsonValueKind.False))
            {
                s.AutoStart = aus.GetBoolean();
                autoStartChange = s.AutoStart;
            }
        });

        if (autoStartChange.HasValue)
        {
            AutoStartManager.Apply(autoStartChange.Value);
        }
    }

    private async Task HandleCreateEventAsync(JsonElement root)
    {
        var title = root.TryGetProperty("title", out var tEl) ? tEl.GetString() ?? string.Empty : string.Empty;
        var startStr = root.TryGetProperty("startUtc", out var sEl) ? sEl.GetString() : null;
        var endStr = root.TryGetProperty("endUtc", out var eEl) ? eEl.GetString() : null;
        var isAllDay = root.TryGetProperty("isAllDay", out var adEl) && adEl.ValueKind == JsonValueKind.True;
        var isOnline = root.TryGetProperty("isOnlineMeeting", out var omEl) && omEl.ValueKind == JsonValueKind.True;
        var location = root.TryGetProperty("location", out var locEl) ? locEl.GetString() : null;

        var attendees = new List<string>();
        if (root.TryGetProperty("attendeeEmails", out var attEl) && attEl.ValueKind == JsonValueKind.Array)
        {
            foreach (var item in attEl.EnumerateArray())
            {
                var em = item.GetString();
                if (!string.IsNullOrWhiteSpace(em))
                {
                    attendees.Add(em);
                }
            }
        }

        if (!DateTimeOffset.TryParse(startStr, out var startUtc) || !DateTimeOffset.TryParse(endStr, out var endUtc))
        {
            SafeUi(() => PostToWeb(new { type = "createResult", ok = false, error = "Invalid date range." }));
            return;
        }

        var (ok, err) = await _coordinator.CreateEventAsync(new CreateEventRequest(
            title,
            startUtc,
            endUtc,
            isAllDay,
            isOnline,
            location,
            attendees));

        SafeUi(() => PostToWeb(new { type = "createResult", ok, error = err }));
    }

    private async Task HandleAddIcsFeedAsync(JsonElement root)
    {
        var rawUrl = root.TryGetProperty("url", out var uEl) ? uEl.GetString() ?? string.Empty : string.Empty;
        var name = root.TryGetProperty("name", out var nEl) ? nEl.GetString() : null;
        var colorPreset = root.TryGetProperty("colorPreset", out var cEl) ? cEl.GetString() : null;

        var (ok, feed, eventCount, err) = await _coordinator.AddIcsFeedAsync(rawUrl, name, colorPreset);
        SafeUi(() => PostToWeb(new
        {
            type = "icsFeedResult",
            action = "add",
            ok,
            feed,
            eventCount,
            error = err
        }));
    }

    private async Task HandleUpdateIcsFeedAsync(JsonElement root)
    {
        var id = root.TryGetProperty("id", out var idEl) ? idEl.GetString() : null;
        if (string.IsNullOrWhiteSpace(id))
        {
            return;
        }

        var name = root.TryGetProperty("name", out var nEl) ? nEl.GetString() : null;
        var colorPreset = root.TryGetProperty("colorPreset", out var cEl) ? cEl.GetString() : null;
        bool? enabled = null;
        if (root.TryGetProperty("enabled", out var enEl)
            && (enEl.ValueKind == JsonValueKind.True || enEl.ValueKind == JsonValueKind.False))
        {
            enabled = enEl.GetBoolean();
        }

        await _coordinator.UpdateIcsFeedAsync(id, name, colorPreset, enabled);
    }

    private void SafeUi(Action action)
    {
        if (IsDisposed || !IsHandleCreated)
        {
            return;
        }

        if (InvokeRequired)
        {
            BeginInvoke(action);
        }
        else
        {
            action();
        }
    }
}
