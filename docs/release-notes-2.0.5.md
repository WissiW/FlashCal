Fixes from a second strict review of 2.0.4, and one small change: after you answer an invitation, FlashCal syncs at once, so the changes Outlook makes show within seconds.

## What's fixed
- **Free slots only claim what was synced**: per calendar and per date. A calendar you just turned on, a week that failed to load, or the first start after updating says "Not synced yet" until the sync has run (a few seconds).
- **A click does what you pressed**: if a sync redraws another meeting under the mouse before you release, nothing happens. Hidden ICS feeds and cut-off buttons cannot be clicked, and Join and answer buttons act only on the meeting they show.
- **Deleted feeds stay deleted**, even when you quit right after. A feed is removed only once your settings are saved.
- **Shortcut**: only Ctrl or Alt combinations with one key are accepted, so a plain letter can never become a global shortcut.
- **Fits every screen**: moving between monitors with different scales keeps the flyout inside the work area, and the shortcut opens above the pinned icon of the monitor you are on.
- **Safer ICS feeds**: every text is capped, recurrence limits are tighter and a feed cut by them shows an error instead of free time, international host names must use their xn-- form, and one 60 s deadline covers the whole download. A busy feed, or one busy series, with more than 1,000 meetings is not an error: its dates are known up to the 1,000th meeting.
- **No build paths**: release builds no longer carry the build machine's folder paths.

## Numbers
Measured again on the same ARM64 PC: 1.13 MB, 65 ms cold start, 13 ms open from the tray, 21 MB idle, 7 MB asleep. The README has the method and the x64 values (1.32 MB).

## Update
- From 2.0.x: Settings > Check opens this page. Quit FlashCal from the tray icon, extract the zip over your FlashCal folder and run `FlashCal.exe`. Your settings stay. Free slots say "Not synced yet" for a few seconds after the first start.
- From 1.3: same steps, see the [2.0.0 notes](https://github.com/WissiW/FlashCal/releases/tag/v2.0.0).
- Scoop: `scoop update flashcal`.

Download `FlashCal-win-x64.zip` for Intel or AMD PCs, `FlashCal-win-arm64.zip` for Snapdragon PCs. Full list in [CHANGELOG.md](https://github.com/WissiW/FlashCal/blob/main/CHANGELOG.md).
