# FlashCal

A fast, compact Windows 11 taskbar calendar flyout for Microsoft 365 and live ICS calendars, built with .NET 10 and Edge WebView2.

![FlashCal preview](docs/preview.png)

## Features
- Instant taskbar flyout anchored above the active monitor taskbar (HiDPI-aware across x64 and ARM64) with click-outside hide, Escape dismiss, pin/detach always-on-top mode, live next-meeting tray tooltip, and customizable global hotkey (default `Ctrl+Alt+C`).
- Multi-source calendars: combine Microsoft 365 (via Work IQ CLI) with one or more live `.ics` / `webcal://` subscriptions (Google Calendar, Apple iCloud, Outlook.com, Proton Calendar, Nextcloud), or run in pure ICS mode without installing Work IQ.
- Two-tier smart sync over a persistent `workiq.exe mcp` stdio session (with automatic 10-minute idle shutdown and CLI fallback): pipelined 3-worker window slicing cuts full 42-day syncs from ~63s to ~8-10s and near-term refreshes to ~2-3s, merged cleanly into a 42-day local cache.
- One-click Copy Free Slots: computes your available windows locally across all enabled Work IQ and ICS calendars (configurable work hours, weekend skipping, timezone label) and copies EN/FR/ES/NL/PT availability straight to your clipboard.
- Real Outlook category colors (all 25 Microsoft Graph presets, pushed directly from Core), per-feed custom Fluent color presets for ICS feeds, tentative diagonal stripes, declined muted styling, and side-by-side overlap lanes.
- One-click Join directly from meeting cards and Windows 11 toast reminders (Teams desktop `msteams:` deep link with HTTPS fallback, plus Google Meet, Zoom, and Webex links with adaptive provider labels), one-click RSVP (Accept / Tentative / Decline), and inline quick event creation on Microsoft 365 calendars.
- Contextual Next-Meeting pill that appears only when a meeting is live or starts within 15 minutes, keeping the panel uncluttered the rest of the day.
- Day and Agenda views, 7-day strip, mini month picker, live search across cached events, multi-calendar toggles, System/Dark/Light Fluent themes (tracks Windows 11 theme live), English (default), French, Spanish, Dutch, and Portuguese UI, and optional manual GitHub update check in Settings.
- Local JSON cache in `%LocalAppData%\FlashCal` so opening never waits on the network, with secret ICS subscription URLs encrypted at rest via Windows DPAPI (`CurrentUser`).

## Supported architectures
- Windows 11 x64 (`win-x64`)
- Windows 11 ARM64 (`win-arm64`)

Both builds are packaged automatically by GitHub Actions on each release tag (`v*`).

## Prerequisites
1. Windows 11 (built-in Microsoft Edge WebView2 Runtime).
2. Choose at least one calendar source (or combine both):
   - **Live ICS subscriptions (no CLI needed):** open **Calendars > Add ICS feed** (or **Settings > ICS feeds**) and paste any `https://` or `webcal://` subscription URL from Google Calendar, Apple iCloud, Outlook.com, Proton, or Nextcloud. FlashCal polls feeds automatically using `ETag` / `Last-Modified` conditional requests and encrypts URLs locally with Windows DPAPI.
   - **Microsoft 365 via [Microsoft Work IQ CLI](https://github.com/microsoft/work-iq)** (enables categories, RSVP, and quick event creation):
     ```powershell
     npm install -g @microsoft/workiq
     workiq accept-eula
     ```
     If `workiq.exe` is installed outside `PATH` or `%APPDATA%\npm`, set `FLASHCAL_WORKIQ_PATH` or `"workIqPath"` in `%LocalAppData%\FlashCal\settings.json`.

## Updating
Your settings, selected calendars, encrypted ICS feeds, and cache live separately under `%LocalAppData%\FlashCal`, so updating never erases your data:
1. Open **Settings > Check** (next to the version) to open the latest GitHub Release and download `FlashCal-win-x64.zip` or `FlashCal-win-arm64.zip`.
2. Right-click the FlashCal tray icon and select **Quit FlashCal**.
3. Extract the new zip over your existing FlashCal folder (replacing the old files) and launch `FlashCal.exe`.

If you installed via Scoop, simply run `scoop update flashcal`.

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
FlashCal isolates calendar access behind `ICalendarProvider` (`src/FlashCal.Core/Providers/ICalendarProvider.cs`) composed through `CompositeCalendarProvider`, with a modular WebView2 frontend (`wwwroot/js/{i18n,palette,layout,preview,app}.js`):
- v1.0: `WorkIqCliProvider` (zero Entra app registration needed for Microsoft 365 Copilot / Work IQ users).
- v1.1: `IcsCalendarProvider` (RFC 5545 live `https://` and `webcal://` feeds with recurrence expansion, timezone conversion, video link detection, conditional ETag caching, and Windows DPAPI URL encryption).
- v1.2: two-tier smart sync (`EventWindowMerger`) with wake-from-sleep refresh, native Windows 11 polish (AUMID toast registration, adaptive toast Join labels, live next-meeting tray tooltip, System theme tracking, editable global hotkey), 1-click Free Slots copy (`FreeSlotsCalculator`), modular frontend, and manual GitHub release check + Scoop manifest.
- v1.3: persistent `workiq.exe mcp` stdio sync engine (`WorkIqMcpClient`) with 10-minute idle auto-shutdown, 3-worker pipelined window slicing (~6-7x faster full sync), batched metadata fetch, fast MCP writes, and 5 UI languages (EN default, FR, ES, NL, PT). See [`CHANGELOG.md`](CHANGELOG.md).
- Planned: bring-your-own-Client-ID Microsoft Graph provider.

## Privacy
All settings and calendar caches remain strictly local under `%LocalAppData%\FlashCal`. Secret ICS subscription URLs are encrypted on disk with Windows DPAPI (`DataProtectionScope.CurrentUser`) and are never exposed to the WebView2 UI or error logs. Update checks only run when you click **Check** in Settings (one HTTPS request to GitHub Releases API). No telemetry, no external servers.

## License
MIT
