FlashCal 2.0.12 speaks Simplified Chinese, as a beta. Thanks to @gensm for asking in [issue #2](https://github.com/WissiW/FlashCal/issues/2).

## What's new
- **简体中文 (Beta)**: every screen, the tray tooltip, reminders and messages are in Simplified Chinese. Pick it in Settings > Language. A Windows displayed in Simplified Chinese picks it on a new install. Traditional Chinese Windows keeps English for now.
- **AI-drafted, native review in progress**: four AI models translated the 164 strings and a reviewer merged them. No native speaker has checked them yet: 18 strings wait for an answer in [issue #2](https://github.com/WissiW/FlashCal/issues/2), and corrections are welcome there or by pull request ([docs/translations.md](https://github.com/WissiW/FlashCal/blob/main/docs/translations.md)). Until then, copied free slots stay in English, since they go into other people's mails.
- **Typing in Chinese**: Microsoft Pinyin and other input methods work in the search box, the new event fields and the ICS fields. The text being composed shows in the box, the candidate list opens at the caret, and Enter or Escape chooses or cancels a candidate instead of creating the event or closing the flyout.
- **Chinese text drawn with Microsoft YaHei UI**, the Windows Chinese font, with nothing added to the download.

## Fixed
- An ICS feed with non-Latin text in a few rare fields could stop FlashCal while it read the feed.
- An ICS event with a huge length or repeat interval stopped FlashCal at every sync, in earlier versions too. It now reads as busy for at most a hundred years.
- With an input method, a letter could be lost right after a commit, and clicking Create during a composition left the word out of the title.
- The out-of-office emoji are made in the background after start, so the first open never waits for them.

## Update
- From 2.0.x: Settings > Check opens this page. Quit FlashCal from the tray icon, extract the zip over your FlashCal folder and run `FlashCal.exe`. Your settings stay, your language too.
- From 1.3: same steps, see the [2.0.0 notes](https://github.com/WissiW/FlashCal/releases/tag/v2.0.0).
- Scoop: `scoop update flashcal`.

Download `FlashCal-win-x64.zip` for Intel or AMD PCs, `FlashCal-win-arm64.zip` for Snapdragon PCs. Full list in [CHANGELOG.md](https://github.com/WissiW/FlashCal/blob/main/CHANGELOG.md).
