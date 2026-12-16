![Why we rebuilt FlashCal in Rust](https://raw.githubusercontent.com/WissiW/FlashCal/main/docs/why-rust-comparison.png)

FlashCal 2.0 is a native rewrite in Rust. Same flyout, same features, without WebView2 or .NET: one `FlashCal.exe` of 0.99 MB, 1.17 MB for x64 (1.3: 28.8 MB in 27 files, plus .NET and Edge WebView2).

## Update from 1.x
1. Right-click the FlashCal tray icon > Quit FlashCal.
2. Extract the zip over your FlashCal folder and run `FlashCal.exe`.

Your settings, calendars, ICS feeds, shortcut and reminders are imported from 1.3 on first start, and notifications and start with Windows carry on. Scoop: `scoop update flashcal`.

Download `FlashCal-win-x64.zip` for Intel or AMD PCs, `FlashCal-win-arm64.zip` for Snapdragon PCs.

## What changes for you
- Starts in 90 ms (1.3: 540 ms) and opens from the tray in 9 ms.
- 26 MB of memory when idle, 8 MB asleep in the tray, in 1 process (1.3: 347 MB, 8 processes).
- Refresh takes a few seconds again, and the full 42-day sync now repeats every 20 minutes during long sessions.
- Free slots tell you when the data is old or a calendar failed to sync.
- The tray tooltip shows your next meeting.
- ICS feeds are more forgiving: a feed with one broken event keeps the others.

Measured on the same Windows 11 ARM64 PC, December 2026. Work IQ CLI not counted: both versions use it (method and exact runs in the README). Full list in [CHANGELOG.md](https://github.com/WissiW/FlashCal/blob/main/CHANGELOG.md).

Going back: extract the 1.3 zip over the folder again. 2.0 keeps its own data in `%LocalAppData%\FlashCal-Rust` and never changes the 1.3 files.
