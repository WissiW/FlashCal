# Changelog

All notable changes to FlashCal are documented in this file.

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
