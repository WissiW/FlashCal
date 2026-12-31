FlashCal 2.0.16 is faster with ICS feeds and Microsoft 365, and an answer to an invitation no longer waits for a sync.

## What's new
- **Faster ICS feeds**: a 10 MB Outlook feed is read in 1.7 ms instead of 20 ms, and with less than 1.2 MB of memory instead of a copy of every line.
- **Faster Microsoft 365 sync**: up to 16 calendar pages per Work IQ call instead of 3. A full sync took about 4.2 s instead of 6.0 s on the test PC, with the same events.
- **Answers go first**: Accept, Tentative, Decline and a new event no longer wait behind a sync running in the background. The sync starts again right after.
- **A last check before each answer**: FlashCal asks Microsoft 365 for the meeting's current time and status right before it answers. A meeting moved, cancelled or removed a few seconds earlier gets no answer, and FlashCal says why. This adds about half a second to each answer.

## Update
- From 2.0.x: Settings > Check opens this page. Quit FlashCal from the tray icon, extract the zip over your FlashCal folder and run `FlashCal.exe`. Your settings stay, your language too.
- From 1.3: same steps, see the [2.0.0 notes](https://github.com/WissiW/FlashCal/releases/tag/v2.0.0).
- Scoop: `scoop update flashcal`.

Download `FlashCal-win-x64.zip` for Intel or AMD PCs, `FlashCal-win-arm64.zip` for Snapdragon PCs. Full list in [CHANGELOG.md](https://github.com/WissiW/FlashCal/blob/main/CHANGELOG.md).
