FlashCal 2.0.8 keeps answers to invitations right when Outlook is slow, and the waiting ring now costs almost nothing.

## What's new
- **Nothing sent to a changed meeting**: an answer clicked while a sync runs is checked against that sync before it goes out. If the meeting was cancelled, removed or moved, nothing is sent and FlashCal says why.
- **No error while the answer may still go out**: after 30 s without a reply, FlashCal says "No reply from Outlook yet, still waiting" and keeps the buttons locked until the real result, so a second click never sends the answer twice.
- **A lighter ring**: while an answer waits, only the small ring is redrawn, not the whole flyout: 3 % of one processor core instead of 38 % in our test. It looks the same.
- **Work IQ stuck at start**: after a failed start, the requests queued behind it get its error at once instead of waiting for one more start each.

## Update
- From 2.0.x: Settings > Check opens this page. Quit FlashCal from the tray icon, extract the zip over your FlashCal folder and run `FlashCal.exe`. Your settings stay.
- From 1.3: same steps, see the [2.0.0 notes](https://github.com/WissiW/FlashCal/releases/tag/v2.0.0).
- Scoop: `scoop update flashcal`.

Download `FlashCal-win-x64.zip` for Intel or AMD PCs, `FlashCal-win-arm64.zip` for Snapdragon PCs. Full list in [CHANGELOG.md](https://github.com/WissiW/FlashCal/blob/main/CHANGELOG.md).
