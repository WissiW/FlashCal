FlashCal 2.0.6 is lighter in the background and its exe is smaller. Nothing changes in how it looks or works.

## What's new
- **Less memory while hidden**: the Work IQ helper now closes after each background sync while the flyout is hidden, and stays ready while the flyout is open. Hidden, FlashCal and its helper use about 8 MB between syncs instead of about 97 MB.
- **Smaller exe**: the test modes moved to a separate test build, so the exe is 1.03 MB on ARM64 (was 1.13 MB) and 1.20 MB on x64 (was 1.32 MB), and it can never leave test files in your data folder.
- **Removed**: `--takeover` and `--handback`, maintainer tools from the 2.0 previews. Updating from 1.3 works as before.

## Numbers
Measured on the same ARM64 PC: 1.03 MB, 65 ms cold start, 13 ms open from the tray, 21 MB idle, 7 MB asleep, and 8 MB hidden with the Work IQ helper between syncs (97 MB in 2.0.5). Start-up and drawing are unchanged from 2.0.5. The README has the method and the x64 values (1.20 MB).

## Update
- From 2.0.x: Settings > Check opens this page. Quit FlashCal from the tray icon, extract the zip over your FlashCal folder and run `FlashCal.exe`. Your settings stay.
- From 1.3: same steps, see the [2.0.0 notes](https://github.com/WissiW/FlashCal/releases/tag/v2.0.0).
- Scoop: `scoop update flashcal`.

Download `FlashCal-win-x64.zip` for Intel or AMD PCs, `FlashCal-win-arm64.zip` for Snapdragon PCs. Full list in [CHANGELOG.md](https://github.com/WissiW/FlashCal/blob/main/CHANGELOG.md).
