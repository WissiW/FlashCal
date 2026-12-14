# Changelog

All notable changes to FlashCal are documented in this file.

## [v1.3.0] - 2026-12-14

### Added
- **Persistent Work IQ MCP sync engine (`WorkIqMcpClient`)**: keeps a single silent `workiq.exe mcp` stdio session alive instead of spawning cold CLI processes per page, with automatic idle shutdown after 10 minutes (0 MB resident RAM when idle), automatic crash/EOF recovery, and transparent fallback to one-shot CLI mode.
- **Pipelined disjoint-window event fetching**: splits 42-day full syncs into 6 x 7-day slices (and 7-day manual refreshes into 2 x 4-day slices) streamed across 3 concurrent workers (1 slot safely below Exchange Online's `MailboxConcurrency = 4` ceiling), with per-page `429 Retry-After` handling and cross-slice deduplication.
- **Batched metadata fetch (`GetMetadataAsync`)**: fetches calendars and Outlook master categories in a single MCP request (~0.5s instead of ~7s).
- **Dutch (NL) and Portuguese (PT)** localization alongside English (default), French, and Spanish (5 languages total), using a clean native-name dropdown in Settings (`English`, `Français`, `Español`, `Nederlands`, `Português`).
- **Faster writes**: RSVP responses (`do_action`) and quick event creation (`create_entity`) now execute over the warm MCP session (~0.6s instead of ~3.5s).

### Performance
- Full 42-day sync on a 256-event corporate mailbox: **~63s -> ~10.7s cold / ~8.6s warm** (~6-7x faster).
- Near-term Fast sync / manual Refresh: **~15-20s -> ~2-3s**.

## [v1.2.1] - 2026-12-14

### Added
- **Multilingual UI (EN / FR / ES)** with **English as the default** for new installs; covers the flyout UI, localized dates, copied Free Slots text, tray menu, tray tooltip, and Windows toast reminder buttons.
- **One-click Copy Free Slots**: computes available windows locally across all enabled Microsoft 365 and ICS calendars with configurable work hours (`WorkdayStartHour` / `WorkdayEndHour`), weekend skipping, and timezone label.
- **Two-tier smart sync**: fast near-term refresh merged into the 42-day local cache, automatic wake-from-sleep refresh, delay-after-completion scheduling, and fast 7-day manual refresh with instant toast feedback.
- **Customizable global hotkey** right inside Settings (supports AZERTY / QWERTZ / QWERTY layouts, with automatic rollback if Windows rejects a conflicting shortcut).
- **System / Dark / Light theme** (`Auto` follows Windows 11 light/dark mode live), live next-meeting tray tooltip, and optional manual GitHub update checker in Settings.
- **Privacy-safe local diagnostic log** (`%LocalAppData%\FlashCal\flashcal.log`, 128 KB ring buffer) that automatically redacts URLs and never writes event titles, attendees, or secrets.
- **Modular frontend** (`wwwroot/js/{palette,i18n,layout,preview,app}.js`) and expanded automated test suite (`43` unit tests including full `SyncCoordinator` state-machine coverage).

### Fixed
- Fixed a race condition where `SyncCoordinator` could emit `StateChanged` before clearing `IsSyncing`, leaving the footer stuck on "Syncing..." even after sync completed.
- Fixed warm restarts and manual Refresh clicks silently escalating into a full 42-day crawl when metadata refreshed.
- Fixed Outlook all-day "Working elsewhere" banners (`showAs=workingElsewhere`) blocking Free Slots availability.
- Capped cached attendees to 25 per event while preserving the exact `TotalAttendeeCount` in the event detail sheet, cutting cache size by ~6x on large corporate calendars.
- Hardened WebView2 navigation (`NavigationStarting` locked to `https://app.flashcal.local/`, `NewWindowRequested` blocked) and ICS redirect validation (SSRF / HTTP downgrade protection).

## [v1.1.0] - 2026-12-11

### Added
- Universal live `.ics` / `webcal://` / `webcals://` calendar subscriptions (Google Calendar, Apple iCloud, Outlook.com, Proton Calendar, Nextcloud) with conditional ETag caching and pure-ICS mode without Work IQ CLI.
- At-rest encryption of private ICS subscription URLs using Windows DPAPI (`CurrentUser`).
- Per-feed custom Fluent color presets and provider-adaptive meeting join labels (Teams, Google Meet, Zoom, Webex).

### Fixed
- Cleaned `dist\FlashCal` before every publish in `scripts\Publish-FlashCal.ps1` to prevent mixed x64/ARM64 `WebView2Loader.dll` mismatches.

## [v1.0.0] - 2026-12-11

### Added
- Initial open-source release of FlashCal for Windows 11 (`win-x64` and `win-arm64`).
- Taskbar-anchored WebView2 calendar flyout with Day & Agenda views, 7-day strip, mini month picker, live search, real Outlook category colors (all 25 Microsoft Graph presets), one-click Teams join, RSVP, quick event creation, and Windows 11 toast reminders.
