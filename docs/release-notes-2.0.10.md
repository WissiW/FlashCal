FlashCal 2.0.10 adds a Command Palette contract and makes answer messages easier to read.

## What's new
- **Command Palette contract** (from pull request #1): `FlashCal.exe --cmdpal-json` prints your next meeting, the coming week and today's free slots as JSON, and `FlashCal.exe --cmdpal-join <event id>` joins a meeting from FlashCal's cache. Both are read-only, open no window and leave the running FlashCal alone. Free slots follow the flyout's rules: after a failed, partial or old sync they are refused, never shown as free time. FlashCal notes its folder in the registry, so the extension finds it wherever it is installed.
- **A failed sync is remembered**: after a failure, FlashCal's next start and the Command Palette say the last sync failed until a sync succeeds. Your events stay.
- **Messages you can read**: a message about an answer that was not sent stays 4 s, and a long one wraps instead of being cut on a narrow flyout.
- **Try again works**: after Work IQ failed to start, clicking an answer again tries it at once.
- **No false "Answer sent"**: when Outlook refuses an answer, FlashCal asks you to check the meeting in Outlook.

## Update
- From 2.0.x: Settings > Check opens this page. Quit FlashCal from the tray icon, extract the zip over your FlashCal folder and run `FlashCal.exe`. Your settings stay.
- From 1.3: same steps, see the [2.0.0 notes](https://github.com/WissiW/FlashCal/releases/tag/v2.0.0).
- Scoop: `scoop update flashcal`.

Download `FlashCal-win-x64.zip` for Intel or AMD PCs, `FlashCal-win-arm64.zip` for Snapdragon PCs. Full list in [CHANGELOG.md](https://github.com/WissiW/FlashCal/blob/main/CHANGELOG.md).
