Fixes from a strict review of 2.0.3. No new features.

## What's fixed
- **Your calendar stays complete**: a bad answer from Microsoft 365 no longer empties a week, and a new install now loads the full 42 days right after the first quick sync.
- **Buttons hit the right meeting**: Join, Chat and RSVP act on the meeting you clicked, even when a sync lands at that moment.
- **Free slots never guess**: dates that were never synced say "Not synced yet" instead of showing a free day.
- **Settings survive a bad value**: one wrong value in `settings.json` no longer resets everything. The original file is kept next to it.
- **Fits the screen**: on 1080p at 150 % the flyout fits above the taskbar, and the tray icon comes back after Explorer restarts.
- **Safer ICS feeds**: limits on recurrence rules and download time, internal addresses refused in every form, and one strict check for every meeting link before it opens.

## Numbers
Measured again on the same ARM64 PC: 1.06 MB, 62 ms cold start, 9 ms open from the tray, 17 MB idle, 7 MB asleep. The README has the method and the x64 values.

## Update
- From 2.0.x: Settings > Check opens this page. Quit FlashCal from the tray icon, extract the zip over your FlashCal folder and run `FlashCal.exe`. Your settings stay.
- From 1.3: same steps, see the [2.0.0 notes](https://github.com/WissiW/FlashCal/releases/tag/v2.0.0).
- Scoop: `scoop update flashcal`.

Download `FlashCal-win-x64.zip` for Intel or AMD PCs, `FlashCal-win-arm64.zip` for Snapdragon PCs. Full list in [CHANGELOG.md](https://github.com/WissiW/FlashCal/blob/main/CHANGELOG.md).
