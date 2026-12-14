using System.Diagnostics;
using System.Drawing;
using System.IO.Pipes;
using System.Text;
using FlashCal.App.Host;
using FlashCal.Core.Providers;
using FlashCal.Core.Services;
using FlashCal.Core.Storage;

namespace FlashCal.App;

internal static class Program
{
    private const string MutexName = @"Local\FlashCal_SingleInstance_v1";
    private const string PipeName = "FlashCal_TogglePipe_v1";

    [STAThread]
    private static int Main(string[] args)
    {
        _ = NativeWin32.SetCurrentProcessExplicitAppUserModelID(ToastReminderService.AppUserModelId);

        if (args.Any(a => string.Equals(a, "--smoke-check", StringComparison.OrdinalIgnoreCase)))
        {
            return RunSmokeCheck();
        }

        var startBackground = args.Any(a => string.Equals(a, "--background", StringComparison.OrdinalIgnoreCase));

        using var mutex = new Mutex(initiallyOwned: true, MutexName, out var createdNew);
        if (!createdNew)
        {
            SignalExistingInstance(Cursor.Position);
            return 0;
        }

        ApplicationConfiguration.Initialize();

        var store = new LocalCacheStore();
        var log = new DiagnosticLog(store.BaseDirectory);
        var initialSettings = store.LoadSettings();
        SyncCoordinator? coordinatorRef = null;
        var workIqProvider = new WorkIqCliProvider(
            executableResolver: () => WorkIqLocator.FindExecutable(initialSettings.WorkIqPath),
            usePersistentMcp: true,
            log: log);
        var icsProvider = new IcsCalendarProvider(
            feedConfigResolver: () => coordinatorRef?.GetIcsFeedsSnapshot() ?? initialSettings.IcsFeeds.ToList(),
            urlUnprotector: store.UnprotectFeedUrl);
        var provider = new CompositeCalendarProvider(workIqProvider, icsProvider);

        using var coordinator = new SyncCoordinator(store, provider, initialSettings, icsProvider, log);
        coordinatorRef = coordinator;
        AutoStartManager.Apply(coordinator.Settings.AutoStart);

        using var appIcon = LoadAppIcon();
        using var trayService = new TrayAndHotkeyService(
            appIcon,
            coordinator.Settings.HotkeyModifiers,
            coordinator.Settings.HotkeyKey,
            coordinator.Settings.Language);

        FlyoutWindow? window = null;
        using var pipeCts = new CancellationTokenSource();

        void QuitApp()
        {
            pipeCts.Cancel();
            window?.PrepareForExit();
            Application.ExitThread();
        }

        window = new FlyoutWindow(coordinator, trayService, appIcon, QuitApp);

        trayService.ToggleRequested += anchor => window.ToggleFlyout(anchor);
        trayService.SyncRequested += () => _ = coordinator.RequestManualRefreshAsync();
        trayService.QuitRequested += QuitApp;

        using var reminders = new ToastReminderService(
            () => coordinator.Snapshot,
            () => coordinator.Settings,
            (title, msg) => trayService.ShowBalloon(title, msg));

        void RefreshTrayTooltip()
        {
            try
            {
                var tip = TrayTooltipFormatter.Format(
                    coordinator.Snapshot.Events,
                    coordinator.GetEnabledCalendarIdsSnapshot(),
                    DateTimeOffset.UtcNow,
                    TimeZoneInfo.Local,
                    coordinator.Settings.Language);
                if (!window.IsDisposed && window.IsHandleCreated)
                {
                    window.BeginInvoke(() =>
                    {
                        if (!window.IsDisposed)
                        {
                            trayService.UpdateTooltip(tip);
                        }
                    });
                }
            }
            catch (ObjectDisposedException)
            {
                // Window closed while timer tick fired
            }
            catch (InvalidOperationException)
            {
                // Handle torn down during shutdown
            }
        }

        coordinator.StateChanged += RefreshTrayTooltip;
        using var tooltipTimer = new System.Threading.Timer(
            _ => RefreshTrayTooltip(),
            null,
            TimeSpan.FromSeconds(5),
            TimeSpan.FromSeconds(60));

        StartPipeListener(window, pipeCts.Token);

        _ = InitializeAndStartAsync(window, coordinator, startBackground);

        Application.Run();
        return 0;
    }

    private static async Task InitializeAndStartAsync(
        FlyoutWindow window,
        SyncCoordinator coordinator,
        bool startBackground)
    {
        try
        {
            await window.InitializeWebViewAsync();
            coordinator.StartBackgroundSchedule();

            if (!startBackground)
            {
                window.ShowFlyout(null);
            }
        }
        catch (Exception ex)
        {
            MessageBox.Show(
                $"FlashCal failed to initialize WebView2: {ex.Message}",
                "FlashCal",
                MessageBoxButtons.OK,
                MessageBoxIcon.Error);
        }
    }

    private static void StartPipeListener(FlyoutWindow window, CancellationToken ct)
    {
        _ = Task.Run(async () =>
        {
            while (!ct.IsCancellationRequested)
            {
                try
                {
                    using var server = new NamedPipeServerStream(
                        PipeName,
                        PipeDirection.In,
                        1,
                        PipeTransmissionMode.Message,
                        PipeOptions.Asynchronous);

                    await server.WaitForConnectionAsync(ct).ConfigureAwait(false);
                    using var reader = new StreamReader(server, Encoding.UTF8);
                    var payload = await reader.ReadToEndAsync(ct).ConfigureAwait(false);

                    Point? anchor = null;
                    var parts = payload.Split('|');
                    if (parts.Length == 3 && int.TryParse(parts[1], out var x) && int.TryParse(parts[2], out var y))
                    {
                        anchor = new Point(x, y);
                    }

                    if (!window.IsDisposed && window.IsHandleCreated)
                    {
                        window.BeginInvoke(() => window.ToggleFlyout(anchor));
                    }
                }
                catch (OperationCanceledException)
                {
                    break;
                }
                catch
                {
                    await Task.Delay(150, ct).ConfigureAwait(false);
                }
            }
        }, ct);
    }

    private static void SignalExistingInstance(Point cursor)
    {
        try
        {
            using var client = new NamedPipeClientStream(".", PipeName, PipeDirection.Out);
            client.Connect(600);
            var bytes = Encoding.UTF8.GetBytes($"toggle|{cursor.X}|{cursor.Y}");
            client.Write(bytes, 0, bytes.Length);
            client.Flush();
        }
        catch
        {
            // Ignore if primary instance is shutting down
        }
    }

    private static Icon LoadAppIcon()
    {
        var icoPath = Path.Combine(AppContext.BaseDirectory, "Assets", "flashcal.ico");
        if (File.Exists(icoPath))
        {
            return new Icon(icoPath);
        }

        return SystemIcons.Application;
    }

    private static int RunSmokeCheck()
    {
        var sw = Stopwatch.StartNew();
        var store = new LocalCacheStore();
        var settings = store.LoadSettings();
        var exe = WorkIqLocator.FindExecutable(settings.WorkIqPath);
        var wwwrootIndex = Path.Combine(AppContext.BaseDirectory, "wwwroot", "index.html");

        var report = new StringBuilder();
        report.AppendLine($"workiq_found={(!string.IsNullOrWhiteSpace(exe))}");
        report.AppendLine($"ics_feeds={settings.IcsFeeds.Count(f => f.Enabled)}");
        report.AppendLine($"wwwroot_found={File.Exists(wwwrootIndex)}");

        if (string.IsNullOrWhiteSpace(exe) && settings.IcsFeeds.All(f => !f.Enabled))
        {
            Directory.CreateDirectory(store.BaseDirectory);
            File.WriteAllText(Path.Combine(store.BaseDirectory, "smoke-check.txt"), report.ToString());
            return 2;
        }

        var log = new DiagnosticLog(store.BaseDirectory);
        var workIqProvider = new WorkIqCliProvider(
            executableResolver: () => exe,
            usePersistentMcp: true,
            log: log);
        var icsProvider = new IcsCalendarProvider(
            feedConfigResolver: () => settings.IcsFeeds,
            urlUnprotector: store.UnprotectFeedUrl);
        var provider = new CompositeCalendarProvider(workIqProvider, icsProvider);
        using var coordinator = new SyncCoordinator(store, provider, settings, icsProvider, log);
        var snapshot = coordinator.SyncAsync(forceMetadata: true).GetAwaiter().GetResult();

        var joinCount = snapshot.Events.Count(e => !string.IsNullOrWhiteSpace(e.JoinUrl));
        var catCount = snapshot.Events.Count(e => e.Categories.Count > 0);
        report.AppendLine($"provider={provider.DisplayName}");
        report.AppendLine($"calendars={snapshot.Calendars.Count}");
        report.AppendLine($"categories={snapshot.Categories.Count}");
        report.AppendLine($"events={snapshot.Events.Count}");
        report.AppendLine($"events_with_join={joinCount}");
        report.AppendLine($"events_with_category={catCount}");
        report.AppendLine($"last_error={(snapshot.LastError ?? "none")}");
        report.AppendLine($"elapsed_ms={sw.ElapsedMilliseconds}");

        Directory.CreateDirectory(store.BaseDirectory);
        File.WriteAllText(Path.Combine(store.BaseDirectory, "smoke-check.txt"), report.ToString());
        return string.IsNullOrWhiteSpace(snapshot.LastError) ? 0 : 1;
    }
}
