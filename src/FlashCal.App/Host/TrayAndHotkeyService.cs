using System.Drawing;

namespace FlashCal.App.Host;

internal sealed class TrayAndHotkeyService : IDisposable
{
    private const int HotkeyId = 0xFC01;

    private readonly NotifyIcon _notifyIcon;
    private readonly HotkeyMessageWindow _hotkeyWindow;
    private readonly ToolStripMenuItem _toggleItem;
    private readonly ToolStripMenuItem _syncItem;
    private readonly ToolStripMenuItem _quitItem;
    private int _currentModifiers;
    private string _currentKey = "C";

    public event Action<Point?>? ToggleRequested;
    public event Action? SyncRequested;
    public event Action? QuitRequested;

    public TrayAndHotkeyService(Icon appIcon, int hotkeyModifiers, string hotkeyKey, string language)
    {
        _toggleItem = new ToolStripMenuItem();
        _syncItem = new ToolStripMenuItem();
        _quitItem = new ToolStripMenuItem();

        _toggleItem.Click += (_, _) => ToggleRequested?.Invoke(null);
        _syncItem.Click += (_, _) => SyncRequested?.Invoke();
        _quitItem.Click += (_, _) => QuitRequested?.Invoke();

        var menu = new ContextMenuStrip();
        menu.Items.AddRange([_toggleItem, _syncItem, new ToolStripSeparator(), _quitItem]);

        _notifyIcon = new NotifyIcon
        {
            Text = "FlashCal",
            Icon = (Icon)appIcon.Clone(),
            ContextMenuStrip = menu,
            Visible = true
        };

        _notifyIcon.MouseClick += (_, e) =>
        {
            if (e.Button == MouseButtons.Left)
            {
                ToggleRequested?.Invoke(Cursor.Position);
            }
        };

        _hotkeyWindow = new HotkeyMessageWindow();
        _hotkeyWindow.HotkeyPressed += () => ToggleRequested?.Invoke(null);

        UpdateLanguage(language);
        RegisterHotkey(hotkeyModifiers, hotkeyKey);
    }

    public void UpdateLanguage(string language)
    {
        var lang = language?.Trim().ToLowerInvariant() switch
        {
            "fr" => "fr",
            "es" => "es",
            "nl" => "nl",
            "pt" => "pt",
            _ => "en"
        };
        _toggleItem.Text = lang switch
        {
            "fr" => "Afficher / Masquer FlashCal",
            "es" => "Mostrar / Ocultar FlashCal",
            "nl" => "FlashCal tonen / verbergen",
            "pt" => "Mostrar / Ocultar FlashCal",
            _ => "Show / Hide FlashCal"
        };
        _syncItem.Text = lang switch
        {
            "fr" => "Actualiser maintenant",
            "es" => "Actualizar ahora",
            "nl" => "Nu vernieuwen",
            "pt" => "Atualizar agora",
            _ => "Refresh now"
        };
        _quitItem.Text = lang switch
        {
            "fr" => "Quitter FlashCal",
            "es" => "Salir de FlashCal",
            "nl" => "FlashCal afsluiten",
            "pt" => "Sair do FlashCal",
            _ => "Quit FlashCal"
        };
    }

    public bool RegisterHotkey(int modifiers, string keyName)
    {
        _ = NativeWin32.UnregisterHotKey(_hotkeyWindow.Handle, HotkeyId);

        if (!Enum.TryParse<Keys>(keyName, ignoreCase: true, out var key))
        {
            key = Keys.C;
            keyName = "C";
        }

        uint mods = (uint)(modifiers <= 0 ? 3 : modifiers); // default Alt+Ctrl
        var ok = NativeWin32.RegisterHotKey(_hotkeyWindow.Handle, HotkeyId, mods, (uint)key);
        if (ok)
        {
            _currentModifiers = (int)mods;
            _currentKey = keyName.ToUpperInvariant();
        }

        return ok;
    }

    public bool TryUpdateHotkey(int modifiers, string keyName)
    {
        if (modifiers <= 0 || string.IsNullOrWhiteSpace(keyName) || !Enum.TryParse<Keys>(keyName, ignoreCase: true, out _))
        {
            return false;
        }

        var prevMods = _currentModifiers > 0 ? _currentModifiers : 3;
        var prevKey = string.IsNullOrWhiteSpace(_currentKey) ? "C" : _currentKey;

        if (RegisterHotkey(modifiers, keyName))
        {
            return true;
        }

        // Restore previous working shortcut if Windows rejected the new combination
        _ = RegisterHotkey(prevMods, prevKey);
        return false;
    }

    public void UpdateTooltip(string tooltipText)
    {
        try
        {
            var safe = FlashCal.Core.Services.TrayTooltipFormatter.ClampWithEllipsis(
                string.IsNullOrWhiteSpace(tooltipText) ? "FlashCal" : tooltipText);
            if (!string.Equals(_notifyIcon.Text, safe, StringComparison.Ordinal))
            {
                _notifyIcon.Text = safe;
            }
        }
        catch
        {
            // Ignore transient shell icon update issues
        }
    }

    public static string FormatHotkey(int modifiers, string keyName)
    {
        var parts = new List<string>();
        if ((modifiers & 2) != 0) parts.Add("Ctrl");
        if ((modifiers & 1) != 0) parts.Add("Alt");
        if ((modifiers & 4) != 0) parts.Add("Shift");
        if ((modifiers & 8) != 0) parts.Add("Win");
        parts.Add(string.IsNullOrWhiteSpace(keyName) ? "C" : keyName.ToUpperInvariant());
        return string.Join("+", parts);
    }

    public void ShowBalloon(string title, string message)
    {
        _notifyIcon.ShowBalloonTip(5000, title, message, ToolTipIcon.Info);
    }

    public void Dispose()
    {
        _ = NativeWin32.UnregisterHotKey(_hotkeyWindow.Handle, HotkeyId);
        _hotkeyWindow.DestroyHandle();
        _notifyIcon.Visible = false;
        _notifyIcon.ContextMenuStrip?.Dispose();
        _notifyIcon.Icon?.Dispose();
        _notifyIcon.Dispose();
    }

    private sealed class HotkeyMessageWindow : NativeWindow
    {
        public event Action? HotkeyPressed;

        public HotkeyMessageWindow()
        {
            CreateHandle(new CreateParams());
        }

        protected override void WndProc(ref Message m)
        {
            if (m.Msg == NativeWin32.WM_HOTKEY && m.WParam.ToInt32() == HotkeyId)
            {
                HotkeyPressed?.Invoke();
                return;
            }

            base.WndProc(ref m);
        }
    }
}
