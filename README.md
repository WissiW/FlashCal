# FlashCal

A fast, compact Windows 11 taskbar calendar flyout for Microsoft 365 schedules, built with .NET 10 and Edge WebView2.

![FlashCal preview](docs/preview.png)

## Features
- Instant taskbar flyout anchored above the active monitor taskbar (HiDPI-aware across x64 and ARM64) with click-outside hide, Escape dismiss, pin/detach always-on-top mode, system tray menu and global hotkey (`Ctrl+Alt+C`).
- Real Outlook category colors (all 25 Microsoft Graph presets), tentative diagonal stripes, declined muted styling, and side-by-side overlap lanes.
- One-click Join Teams directly from meeting cards (`msteams:` desktop deep link with HTTPS fallback), one-click RSVP (Accept / Tentative / Decline), and inline quick event creation.
- Contextual Next-Meeting pill that appears only when a meeting is live or starts within 15 minutes, keeping the panel uncluttered the rest of the day.
- Day and Agenda views, 7-day strip, mini month picker, live search across cached events, multi-calendar toggles, Dark and Light Fluent themes, English and French UI, and Windows 11 toast reminders.
- Local JSON cache in `%LocalAppData%\FlashCal` so opening never waits on the network.

## Supported architectures
- Windows 11 x64 (`win-x64`)
- Windows 11 ARM64 (`win-arm64`)

Both builds are packaged automatically by GitHub Actions on each release tag (`v*`).

## Prerequisites
1. Windows 11 (built-in Microsoft Edge WebView2 Runtime).
2. [Microsoft Work IQ CLI](https://github.com/microsoft/work-iq) installed and signed in:
   ```powershell
   npm install -g @microsoft/workiq
   workiq accept-eula
   ```
   If `workiq.exe` is installed outside `PATH` or `%APPDATA%\npm`, set `FLASHCAL_WORKIQ_PATH` or `"workIqPath"` in `%LocalAppData%\FlashCal\settings.json`.

## Build from source
Requires [.NET 10 SDK](https://dotnet.microsoft.com/download/dotnet/10.0).

```powershell
# Run unit tests
dotnet test tests\FlashCal.Core.Tests\FlashCal.Core.Tests.csproj -c Release

# Build and publish for your Windows architecture (auto-detects win-x64 or win-arm64)
.\scripts\Publish-FlashCal.ps1

# Or build a standalone self-contained x64 package
.\scripts\Publish-FlashCal.ps1 -Runtime win-x64 -SelfContained -NoLaunch
```

## Architecture and roadmap
FlashCal isolates calendar access behind `ICalendarProvider` (`src/FlashCal.Core/Providers/ICalendarProvider.cs`):
- v1: `WorkIqCliProvider` (zero Entra app registration needed for Microsoft 365 Copilot / Work IQ users).
- Planned: universal read-only ICS provider (Outlook / Google / Apple) and bring-your-own-Client-ID Microsoft Graph provider.

## Privacy
All settings and calendar caches remain strictly local under `%LocalAppData%\FlashCal`. No telemetry, no external servers, no credentials stored in the app.

## License
MIT
