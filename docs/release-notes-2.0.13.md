FlashCal 2.0.13 brings the Simplified Chinese review by @gensm and fixes the two bugs he reported in [issue #2](https://github.com/WissiW/FlashCal/issues/2). Thank you, @gensm.

## What's new
- **Simplified Chinese, reviewed**: 日程 for events, 日期 on the Day view button, 重复 for recurring meetings, 默认 for the main calendar, 未回复 for invitations not answered yet, and a clearer warning when a sync fails (上次同步失败，数据截至 14:15). Settings still says Beta until the rest of the strings are reviewed.
- **Copied free slots in Chinese**: with the UI in Simplified Chinese, Copy free slots now gives `有空 (GMT)：` and one line per day.
- **Tooltips on the header**: rest the pointer on the header or one of its buttons to see what it does.

## Fixed
- **The flyout can be moved**: drag it by its header, pinned or not. Once moved, it stays open where you drop it, and FlashCal remembers the place, also on a monitor with another display scale. Reported by @gensm.
- **A way back after a click outside**: the first time the flyout hides that way, a notification says how to open it again (its icon near the clock, the shortcut, or starting FlashCal again), with a button to the taskbar settings when the icon is hidden under ^. If another app already uses the shortcut, FlashCal now says so once in a notification and in Settings. Reported by @gensm.

## Update
- From 2.0.x: Settings > Check opens this page. Quit FlashCal from the tray icon, extract the zip over your FlashCal folder and run `FlashCal.exe`. Your settings stay, your language too.
- From 1.3: same steps, see the [2.0.0 notes](https://github.com/WissiW/FlashCal/releases/tag/v2.0.0).
- Scoop: `scoop update flashcal`.

Download `FlashCal-win-x64.zip` for Intel or AMD PCs, `FlashCal-win-arm64.zip` for Snapdragon PCs. Full list in [CHANGELOG.md](https://github.com/WissiW/FlashCal/blob/main/CHANGELOG.md).
