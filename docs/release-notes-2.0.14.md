FlashCal 2.0.14 drops the Beta label from Simplified Chinese and brings small fixes from the 2.0.13 review. Thank you, @gensm, for the review in [issue #2](https://github.com/WissiW/FlashCal/issues/2); wording feedback is still welcome there.

## What's new
- **Simplified Chinese, no longer Beta**: Settings lists it as 简体中文, as on the Store listing.
- **Chinese keyboard input**: search finds ABC when you type ＡＢＣ (and the other way round); new event attendees can be separated with `､`, `|` or `。`, an attendee typed as `张三 <a@example.com>` gets the address alone, and an address typed with a full-width `＠` works.
- **Older Windows language name**: a Windows that reports zh-CHS gets Simplified Chinese.
- **Command Palette**: Join works for ICS meetings whose id holds `@` or `/`, a meeting that has ended is no longer joined, and the Join action shows only when the meeting has a link the Join button opens. The JSON fields and exit codes do not change.

## Fixed
- On a first run, the notification that says the shortcut is taken is no longer lost.
- The notifications shown once (how to reopen the flyout, shortcut taken) are counted as shown only when Windows or the tray balloon really showed them.
- A quick click on a header button no longer leaves its tooltip behind the menu it opens.
- "No reply from Outlook yet, still waiting" and "not confirmed" now stay 4 s on screen instead of 1.8 s.
- An answer to an invitation that Outlook refused in some reply formats no longer reads as sent.
- In the Agenda, an ICS event with no location or organizer now shows its time and title on the same line (an empty second line pushed the time down). Thanks to @gensm for spotting it.

## Update
- From 2.0.x: Settings > Check opens this page. Quit FlashCal from the tray icon, extract the zip over your FlashCal folder and run `FlashCal.exe`. Your settings stay, your language too.
- From 1.3: same steps, see the [2.0.0 notes](https://github.com/WissiW/FlashCal/releases/tag/v2.0.0).
- Scoop: `scoop update flashcal`.

Download `FlashCal-win-x64.zip` for Intel or AMD PCs, `FlashCal-win-arm64.zip` for Snapdragon PCs. Full list in [CHANGELOG.md](https://github.com/WissiW/FlashCal/blob/main/CHANGELOG.md).
