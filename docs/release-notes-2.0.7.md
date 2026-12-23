FlashCal 2.0.7 shows that an answer to an invitation is on its way, and usually sends it faster.

## What's new
- **A ring while Outlook answers**: after you click Accept, Tentative or Decline, the button shows a small turning ring until Outlook replies, and the other two fade. A double click sends one answer. A quick reply (under 250 ms) shows no ring at all. With Windows animations turned off, the button shows an ellipsis instead.
- **Faster first answer**: opening the flyout starts the Work IQ helper in the background, so an answer clicked a few seconds after opening no longer waits for it to start (0.8 s instead of 3.0 s in our test). Hidden, the helper still closes, so memory while hidden stays under 9 MB between syncs.

## Update
- From 2.0.x: Settings > Check opens this page. Quit FlashCal from the tray icon, extract the zip over your FlashCal folder and run `FlashCal.exe`. Your settings stay.
- From 1.3: same steps, see the [2.0.0 notes](https://github.com/WissiW/FlashCal/releases/tag/v2.0.0).
- Scoop: `scoop update flashcal`.

Download `FlashCal-win-x64.zip` for Intel or AMD PCs, `FlashCal-win-arm64.zip` for Snapdragon PCs. Full list in [CHANGELOG.md](https://github.com/WissiW/FlashCal/blob/main/CHANGELOG.md).
