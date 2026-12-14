using System.Drawing;
using System.Globalization;
using System.Runtime.InteropServices;
using System.Text.Json;
using FlashCal.Core.Models;
using FlashCal.Core.Services;
using Microsoft.Web.WebView2.Core;
using Microsoft.Web.WebView2.WinForms;
using Microsoft.Win32;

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
    private System.Threading.Timer? _locationSaveTimer;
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
        SystemEvents.UserPreferenceChanged += OnUserPreferenceChanged;
        SystemEvents.PowerModeChanged += OnPowerModeChanged;
    }

    private void OnPowerModeChanged(object? sender, PowerModeChangedEventArgs e)
    {
        if (e.Mode == PowerModes.Resume)
        {
            _coordinator.TriggerResumeSync();
        }
    }

    private void OnUserPreferenceChanged(object? sender, UserPreferenceChangedEventArgs e)
    {
        if (e.Category == UserPreferenceCategory.General
            && string.Equals(_coordinator.Settings.Theme, "system", StringComparison.OrdinalIgnoreCase))
        {
            SafeUi(PushFullState);
        }
    }

    protected override void OnFormClosed(FormClosedEventArgs e)
    {
        SystemEvents.UserPreferenceChanged -= OnUserPreferenceChanged;
        SystemEvents.PowerModeChanged -= OnPowerModeChanged;
        _locationSaveTimer?.Dispose();
        _locationSaveTimer = null;
        base.OnFormClosed(e);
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
        core.NavigationStarting += (_, args) =>
        {
            var expectedPrefix = $"https://{VirtualHostName}/";
            if (string.IsNullOrWhiteSpace(args.Uri)
                || !args.Uri.StartsWith(expectedPrefix, StringComparison.OrdinalIgnoreCase))
            {
                args.Cancel = true;
            }
        };
        core.NewWindowRequested += (_, args) => args.Handled = true;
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

        PostToWeb(new
        {
            type = "windowShown",
            isSyncing = _coordinator.IsSyncing,
            syncedAtUtc = _coordinator.Snapshot.SyncedAtUtc,
            lastError = _coordinator.Snapshot.LastError
        });
        _ = _coordinator.SyncIfStaleAsync(maxAgeMinutes: 5);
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
            _locationSaveTimer?.Dispose();
            _locationSaveTimer = new System.Threading.Timer(
                _ => _ = _coordinator.SaveSettingsAsync(s =>
                {
                    s.DetachedLeft = left;
                    s.DetachedTop = top;
                }, notifyStateChanged: false),
                null,
                TimeSpan.FromMilliseconds(350),
                Timeout.InfiniteTimeSpan);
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

    private bool IsDarkTheme()
    {
        var pref = _coordinator.Settings.Theme ?? "dark";
        if (string.Equals(pref, "system", StringComparison.OrdinalIgnoreCase))
        {
            return NativeWin32.IsWindowsDarkMode();
        }

        return !string.Equals(pref, "light", StringComparison.OrdinalIgnoreCase);
    }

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
        var resolvedTheme = IsDarkTheme() ? "dark" : "light";
        PostToWeb(new
        {
            type = "state",
            settings = new
            {
                theme = s.Theme,
                resolvedTheme,
                language = s.Language,
                enabledCalendarIds = _coordinator.GetEnabledCalendarIdsSnapshot(),
                showDeclined = s.ShowDeclined,
                autoStart = s.AutoStart,
                reminderLeadMinutes = s.ReminderLeadMinutes,
                syncIntervalMinutes = s.SyncIntervalMinutes,
                workdayStartHour = s.WorkdayStartHour,
                workdayEndHour = s.WorkdayEndHour,
                minFreeSlotMinutes = s.MinFreeSlotMinutes,
                isPinned = s.IsPinned
            },
            palette = OutlookCategoryPalette.AllPresets.ToDictionary(
                kv => kv.Key,
                kv => new
                {
                    dark = new[] { kv.Value.Dark.Surface, kv.Value.Dark.Border, kv.Value.Dark.Accent, kv.Value.Dark.Text, kv.Value.Dark.MutedText },
                    light = new[] { kv.Value.Light.Surface, kv.Value.Light.Border, kv.Value.Light.Accent, kv.Value.Light.Text, kv.Value.Light.MutedText }
                }),
            icsFeeds = _coordinator.GetIcsFeedSummaries(),
            snapshot = _coordinator.Snapshot,
            isSyncing = _coordinator.IsSyncing,
            providerName = _coordinator.ProviderDisplayName,
            canWrite = _coordinator.SupportsWrite,
            appVersion = typeof(FlyoutWindow).Assembly.GetName().Version?.ToString(3) ?? "1.2.0",
            hotkeyDisplay = TrayAndHotkeyService.FormatHotkey(
                s.HotkeyModifiers,
                s.HotkeyKey)
        });
    }

    private void PostToWeb(object message)
    {
        if (!_webReady || _webView.CoreWebView2 is null || IsDisposed)
        {
            return;
        }

        try
        {
            var json = JsonSerializer.Serialize(message, JsonOptions);
            _webView.CoreWebView2.PostWebMessageAsJson(json);
        }
        catch (Exception ex)
        {
            _coordinator.Log.Write("bridge", $"PostToWeb failed: {ex.GetType().Name}: {ex.Message}");
        }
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
                    _ = HandleManualSyncAsync();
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
                            .Where(x => x.ValueKind == JsonValueKind.String)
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
                    var deep = TryGetString(root, "deepLink");
                    var fb = TryGetString(root, "fallbackUrl");
                    if (ExternalLauncher.JoinMeeting(deep, fb) && !_coordinator.Settings.IsPinned)
                    {
                        HideFlyout();
                    }
                    break;

                case "openExternal":
                    var url = TryGetString(root, "url");
                    if (ExternalLauncher.OpenHttpsUrl(url) && !_coordinator.Settings.IsPinned)
                    {
                        HideFlyout();
                    }
                    break;

                case "copyText":
                    var txt = TryGetString(root, "text");
                    if (!string.IsNullOrWhiteSpace(txt))
                    {
                        TrySetClipboardText(txt);
                    }
                    break;

                case "rsvp":
                    var evId = TryGetString(root, "eventId");
                    var actStr = TryGetString(root, "action");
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
                            _ = HandleRsvpAsync(evId, rsvp.Value);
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
                    var removeId = TryGetString(root, "id");
                    if (!string.IsNullOrWhiteSpace(removeId))
                    {
                        _ = _coordinator.RemoveIcsFeedAsync(removeId);
                    }
                    break;

                case "updateHotkey":
                    _ = HandleUpdateHotkeyAsync(root.Clone());
                    break;

                case "copyFreeSlots":
                    HandleCopyFreeSlots(root);
                    break;

                case "checkUpdates":
                    _ = HandleCheckUpdatesAsync();
                    break;

                case "openRelease":
                    var relUrl = TryGetString(root, "url");
                    if (ExternalLauncher.OpenReleaseUrl(relUrl) && !_coordinator.Settings.IsPinned)
                    {
                        HideFlyout();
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
            if (TryGetString(root, "theme") is { Length: > 0 } theme)
            {
                s.Theme = theme;
            }
            if (TryGetString(root, "language") is { Length: > 0 } lang)
            {
                s.Language = lang.Trim().ToLowerInvariant() switch
                {
                    "fr" => "fr",
                    "es" => "es",
                    "nl" => "nl",
                    "pt" => "pt",
                    _ => "en"
                };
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
            if (root.TryGetProperty("workdayStartHour", out var ws) && ws.TryGetInt32(out var wsVal))
            {
                s.WorkdayStartHour = Math.Clamp(wsVal, 5, 14);
            }
            if (root.TryGetProperty("workdayEndHour", out var we) && we.TryGetInt32(out var weVal))
            {
                s.WorkdayEndHour = Math.Clamp(weVal, Math.Max(s.WorkdayStartHour + 1, 12), 23);
            }
            if (root.TryGetProperty("minFreeSlotMinutes", out var ms) && ms.TryGetInt32(out var msVal))
            {
                s.MinFreeSlotMinutes = Math.Clamp(msVal, 15, 180);
            }
        });

        if (autoStartChange.HasValue)
        {
            AutoStartManager.Apply(autoStartChange.Value);
        }
    }

    private async Task HandleManualSyncAsync()
    {
        var (started, alreadyRunning, err) = await _coordinator.RequestManualRefreshAsync();
        SafeUi(() => PostToWeb(new
        {
            type = "syncResult",
            started,
            alreadyRunning,
            ok = string.IsNullOrWhiteSpace(err),
            error = err
        }));
    }

    private async Task HandleRsvpAsync(string eventId, RsvpAction action)
    {
        var (ok, err) = await _coordinator.RespondToEventAsync(eventId, action);
        if (!ok && !string.IsNullOrWhiteSpace(err))
        {
            SafeUi(() => PostToWeb(new { type = "toast", message = err }));
        }
    }

    private async Task HandleCreateEventAsync(JsonElement root)
    {
        var title = TryGetString(root, "title") ?? string.Empty;
        var startStr = TryGetString(root, "startUtc");
        var endStr = TryGetString(root, "endUtc");
        var isAllDay = root.TryGetProperty("isAllDay", out var adEl) && adEl.ValueKind == JsonValueKind.True;
        var isOnline = root.TryGetProperty("isOnlineMeeting", out var omEl) && omEl.ValueKind == JsonValueKind.True;
        var location = TryGetString(root, "location");

        var attendees = new List<string>();
        if (root.TryGetProperty("attendeeEmails", out var attEl) && attEl.ValueKind == JsonValueKind.Array)
        {
            foreach (var item in attEl.EnumerateArray())
            {
                if (item.ValueKind != JsonValueKind.String)
                {
                    continue;
                }

                var em = item.GetString();
                if (!string.IsNullOrWhiteSpace(em))
                {
                    attendees.Add(em);
                }
            }
        }

        if (!DateTimeOffset.TryParse(startStr, CultureInfo.InvariantCulture, DateTimeStyles.RoundtripKind, out var startUtc)
            || !DateTimeOffset.TryParse(endStr, CultureInfo.InvariantCulture, DateTimeStyles.RoundtripKind, out var endUtc))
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
        var rawUrl = TryGetString(root, "url") ?? string.Empty;
        var name = TryGetString(root, "name");
        var colorPreset = TryGetString(root, "colorPreset");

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
        var id = TryGetString(root, "id");
        if (string.IsNullOrWhiteSpace(id))
        {
            return;
        }

        var name = TryGetString(root, "name");
        var colorPreset = TryGetString(root, "colorPreset");
        bool? enabled = null;
        if (root.TryGetProperty("enabled", out var enEl)
            && (enEl.ValueKind == JsonValueKind.True || enEl.ValueKind == JsonValueKind.False))
        {
            enabled = enEl.GetBoolean();
        }

        await _coordinator.UpdateIcsFeedAsync(id, name, colorPreset, enabled);
    }

    private async Task HandleUpdateHotkeyAsync(JsonElement root)
    {
        var key = TryGetString(root, "key");
        if (!root.TryGetProperty("modifiers", out var mEl) || !mEl.TryGetInt32(out var mods)
            || string.IsNullOrWhiteSpace(key))
        {
            SafeUi(() => PostToWeb(new { type = "hotkeyResult", ok = false, error = "Invalid shortcut." }));
            return;
        }

        var normalizedKey = key.Trim().ToUpperInvariant();
        var currentDisplay = TrayAndHotkeyService.FormatHotkey(
            _coordinator.Settings.HotkeyModifiers,
            _coordinator.Settings.HotkeyKey);

        // RegisterHotKey must run on the UI thread that owns the HotkeyMessageWindow HWND
        var tcs = new TaskCompletionSource<bool>(TaskCreationOptions.RunContinuationsAsynchronously);
        if (IsDisposed || !IsHandleCreated)
        {
            tcs.TrySetResult(false);
        }
        else
        {
            SafeUi(() =>
            {
                var registered = !IsDisposed && _trayService.TryUpdateHotkey(mods, normalizedKey);
                tcs.TrySetResult(registered);
            });
        }

        var ok = await tcs.Task.ConfigureAwait(false);

        if (ok)
        {
            await _coordinator.SaveSettingsAsync(s =>
            {
                s.HotkeyModifiers = mods;
                s.HotkeyKey = normalizedKey;
            }).ConfigureAwait(false);
            currentDisplay = TrayAndHotkeyService.FormatHotkey(mods, normalizedKey);
        }

        SafeUi(() => PostToWeb(new
        {
            type = "hotkeyResult",
            ok,
            hotkeyDisplay = currentDisplay,
            error = ok ? null : "Shortcut is already in use by another app."
        }));
    }

    private void HandleCopyFreeSlots(JsonElement root)
    {
        var mode = TryGetString(root, "mode") ?? "day";
        var dateStr = TryGetString(root, "dateKey");
        var startDate = DateOnly.TryParseExact(dateStr, "yyyy-MM-dd", CultureInfo.InvariantCulture, DateTimeStyles.None, out var parsed)
            ? parsed
            : DateOnly.FromDateTime(DateTime.Now);

        var dayCount = string.Equals(mode, "week", StringComparison.OrdinalIgnoreCase) ? 3 : 1;
        var s = _coordinator.Settings;
        var opts = new FreeSlotsOptions(
            WorkdayStartHour: s.WorkdayStartHour,
            WorkdayEndHour: s.WorkdayEndHour,
            MinSlotMinutes: s.MinFreeSlotMinutes,
            SkipWeekends: true);

        var days = FreeSlotsCalculator.Compute(
            _coordinator.Snapshot.Events,
            _coordinator.GetEnabledCalendarIdsSnapshot(),
            startDate,
            dayCount,
            DateTimeOffset.UtcNow,
            TimeZoneInfo.Local,
            opts);

        var text = FreeSlotsCalculator.Format(days, TimeZoneInfo.Local, s.Language);
        var slotCount = days.Sum(d => d.Slots.Count);

        var copied = slotCount > 0 && TrySetClipboardText(text);

        PostToWeb(new
        {
            type = "freeSlotsResult",
            ok = copied,
            slotCount,
            text
        });
    }

    private static string? TryGetString(JsonElement parent, string propertyName) =>
        parent.TryGetProperty(propertyName, out var el) && el.ValueKind == JsonValueKind.String
            ? el.GetString()
            : null;

    private static bool TrySetClipboardText(string text)
    {
        try
        {
            Clipboard.SetDataObject(text, copy: true, retryTimes: 3, retryDelay: 40);
            return true;
        }
        catch (ExternalException)
        {
            return false;
        }
        catch (ThreadStateException)
        {
            return false;
        }
    }

    private async Task HandleCheckUpdatesAsync()
    {
        var current = typeof(FlyoutWindow).Assembly.GetName().Version?.ToString(3) ?? "1.2.0";
        var res = await UpdateChecker.CheckLatestAsync(current).ConfigureAwait(false);
        SafeUi(() => PostToWeb(new
        {
            type = "updateResult",
            ok = res.Ok,
            updateAvailable = res.UpdateAvailable,
            currentVersion = res.CurrentVersion,
            latestVersion = res.LatestVersion,
            releaseUrl = res.ReleaseUrl,
            error = res.Error
        }));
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
