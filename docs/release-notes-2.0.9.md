FlashCal 2.0.9 gives clearer messages when an answer to an invitation can't be sent.

## What's new
- **A message for each case**: when an answer is not sent, FlashCal says why in plain words. A meeting that moved, or that may have moved into a week Outlook did not return, no longer reads as "cancelled or removed". An answer that waited too long, or that could not go out because Microsoft 365 could not be reached, no longer reads as "Microsoft 365 sync failed". When FlashCal can't tell whether the answer went out, it asks you to check the meeting in Outlook.
- **"Answer sent"** when Outlook confirms the answer.
- **Refresh tries again**: after Work IQ failed to start, a refresh by hand or a new Work IQ path in Settings tries it again at once. Before, they failed for 60 s.
- **Quieter while you wait**: the waiting ring's timer stops when the meeting's sheet is closed, and starts again if you open it before the reply.

## Update
- From 2.0.x: Settings > Check opens this page. Quit FlashCal from the tray icon, extract the zip over your FlashCal folder and run `FlashCal.exe`. Your settings stay.
- From 1.3: same steps, see the [2.0.0 notes](https://github.com/WissiW/FlashCal/releases/tag/v2.0.0).
- Scoop: `scoop update flashcal`.

Download `FlashCal-win-x64.zip` for Intel or AMD PCs, `FlashCal-win-arm64.zip` for Snapdragon PCs. Full list in [CHANGELOG.md](https://github.com/WissiW/FlashCal/blob/main/CHANGELOG.md).
