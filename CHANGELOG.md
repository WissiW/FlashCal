# Changelog

All notable changes to FlashCal are documented in this file.

## [Unreleased]

- Only the answer ring follows the Windows setting that turns animations off; the sheets, menus and smooth scrolling still animate.
- When the flyout hides, the Work IQ helper closes at the next once-a-minute check, so it can stay up to 60 s longer than needed.
- The answer ring sits in its own layer, which Windows may show one frame after or before the rest of the flyout when the sheet closes or a message appears. A fix draws that view in a layer too, a change to the drawing code.
- "Calendar could not be checked" looks only at the last sync: a clean quick sync after a partial full sync turns a missing meeting into "may have moved or been removed". Nothing is sent in either case.
- When settings.json is corrupt or locked, `--cmdpal-json` answers with the default settings (default calendar, default working hours), so its free slots can differ from what the user set.
- Emoji typed in a title (a Christmas tree in "Annual Leave") are still drawn in one colour; only the out-of-office emoji are in colour.
- The "Live now" banner shows an out-of-office block without the palm tree, sea and sun.
- The out-of-office emoji are kept after a Windows update that redraws the emoji font; deleting `emoji-*.bin` in the data folder makes them again.
- The notification that explains how to reopen the flyout cannot tell whether the tray icon is really hidden under ^: it is shown once in any case.
- Traditional Chinese (zh-TW, zh-HK, zh-MO) is not offered; those Windows languages keep English.
- Typing with Microsoft Pinyin was tested with its message sequence, not with the IME on a real keyboard on the release PC (the Chinese language features need an administrator).
- Free slots skip weekends as before: China's public holidays and make-up workdays (调休) are not known.

## [v2.0.16] - 2026-12-31

Faster ICS feeds and Microsoft 365 sync, and answers to invitations that no longer wait for a sync.

### Performance
- ICS feeds are read 4 to 12 times faster on the test PC: a 10 MB Outlook feed in 1.7 ms instead of 20 ms, a typical feed in 0.5 ms instead of 2.2 ms. A 10 MB feed now needs less than 1.2 MB of memory while it is read, instead of a copy of every line.
- Microsoft 365 sync asks Work IQ for up to 16 calendar pages per call instead of 3, and Work IQ starts without listing its tools first. On the test PC a full sync took about 4.2 s instead of 6.0 s, with the same events. When Microsoft 365 asks FlashCal to slow down, the pages asked again go 3 per call.

### Changed
- An answer to an invitation (Accept, Tentative, Decline) or a new event no longer waits for a sync running in the background: the sync stops after the page in progress, the answer or event goes out, then the sync starts again. Nothing from the stopped sync is saved, so it never shows a day as free.
- Right before an answer is sent, FlashCal asks Microsoft 365 for the meeting's current start and status. A meeting moved, cancelled or removed since the last sync gets no answer, and FlashCal says why. When Microsoft 365 cannot be asked, nothing is sent either. This adds about 0.3 to 0.5 s to each answer.

## [v2.0.15] - 2026-12-29

FlashCal used with ICS feeds only no longer offers Outlook links it cannot open.

### Fixed
- With ICS feeds only (no Microsoft 365 account set up through the Work IQ CLI), the footer no longer shows "Open Outlook" and the new event form no longer shows "More options in Outlook". With Microsoft 365 both stay, also when a sync failed or the sign-in expired.

## [v2.0.14] - 2026-12-28

Simplified Chinese without the Beta label, and small fixes from the 2.0.13 review.

### Changed
- Simplified Chinese is no longer marked Beta in Settings, as on the Store listing. Wording feedback on any string is still welcome in [issue #2](https://github.com/WissiW/FlashCal/issues/2).
- Search matches full-width letters and digits with half-width ones: ＡＢＣ finds ABC and the other way round. The titles shown do not change.
- New event attendees: `､`, `|` and `。` separate addresses too, `张三 <a@example.com>` sends the address alone, and an address typed with a full-width `＠` works (it was dropped without a message).
- A Windows that reports its language with the old name zh-CHS gets Simplified Chinese (zh-CHT and the Traditional Chinese regions keep English).
- "No reply from Outlook yet, still waiting" and the 10-minute "not confirmed" message stay 4 s on screen, like the other answer messages (1.8 s before).
- Command Palette: `--cmdpal-join` accepts event ids with `@` or `/`, used by some ICS feeds, and still refuses any raw URL or path and any id not in FlashCal's cache. A meeting that has ended is refused with exit code 2 (`"reason": "meeting-ended"`), as the live banner drops ended meetings. `hasJoinLink` is now true exactly when the Join button has a meeting link to open (a link found in the invitation counts, a plain web page does not). Field names, schemaVersion 1 and exit codes 0, 2 and 3 do not change.

### Fixed
- On a first run, the notification that says the shortcut is taken could be dropped by Windows: FlashCal now registers its notification name first.
- The one-time notifications (how to reopen the flyout, shortcut taken) were marked as shown even when Windows showed nothing. They are now marked only once a notification or the tray balloon said them, and the log says which.
- A header button's tooltip could appear behind the menu opened by a click less than 600 ms after the pointer rested on it. A click now cancels it, and no header tooltip shows while a menu or the free slots panel is open.
- An answer to an invitation refused with a status given as text, an error on one item, or a reply given only as text could read as sent. It now says it was not confirmed.
- In the Agenda, an ICS event with no location and no organizer got a card with room for an empty second line, so its time sat lower than its title. It is now a one-line card with the time and title side by side. Reported by [@gensm](https://github.com/gensm).

## [v2.0.13] - 2026-12-28

Simplified Chinese reviewed by @gensm, and two fixes he reported.

### Changed
- Simplified Chinese reviewed by [@gensm](https://github.com/gensm) (issue #2): 日程 for events (新建日程, 日程标题, 当天没有日程), 日期 on the Day view button, 重复 for a recurring meeting (as on iOS), 默认 for the main calendar, 深红色, 外出工作, 未回复 for an invitation not answered yet, and 上次同步失败，数据截至 14:15 when the last sync failed. Settings still says Beta: the other strings are not reviewed yet.
- Copied free slots now follow a Chinese UI too: 有空 (GMT)： then one line per day. The Command Palette's free slots stay in English for a Chinese UI, as before.
- The flyout's header has tooltips (move, free slots, calendars, refresh, pin, settings) when the pointer rests on it.

### Fixed
- The flyout could not be moved: only the "FlashCal" name of a pinned flyout was a handle, under a hand cursor. The whole header, from the name to the first button, now moves it, pinned or not, with the move cursor. A flyout moved while not pinned stays open where it is dropped (pinned), and its place is kept. Dropped on a monitor with another display scale, it takes that scale's size at the place it was dropped. Reported by [@gensm](https://github.com/gensm).
- After a click outside, a hidden flyout had no visible way back when the tray icon sits under the hidden icons (^) or the shortcut is taken by another app. The first time it hides that way, a notification says how to open it again (its icon near the clock, the shortcut when it works, or starting FlashCal again) with a button to the taskbar settings. A shortcut taken by another app is now said once in a notification (it was only shown inside the flyout, which is hidden when FlashCal starts with Windows) and in red in Settings. Reported by [@gensm](https://github.com/gensm).

## [v2.0.12] - 2026-12-28

Simplified Chinese, as a beta. Requested in issue #2 by @gensm.

### Added
- Simplified Chinese (简体中文, beta): every screen, the tray tooltip, reminders and messages. Settings lists it as "简体中文 (Beta)", and a Windows displayed in Simplified Chinese (zh-CN, zh-SG, zh-Hans) picks it on a new install. Traditional Chinese Windows (zh-TW, zh-HK, zh-MO) keeps English. A native speaker's review is in progress in issue #2. Dates follow Chinese usage (12月23日 星期三, 24-hour times, 14:15–15:03).
- Chinese text is drawn with Microsoft YaHei UI (the zh-CN locale, never a Japanese face), with nothing bundled.
- Typing with an input method (Microsoft Pinyin and others) in the search box, the new event fields and the ICS fields: the text being composed shows underlined in the box, the candidate list opens at the caret, Enter and Escape choose or cancel the candidate instead of creating the event or closing the flyout, and the chosen text is inserted once.
- Emoji typed from the Windows emoji panel (Win + .) reach the text boxes.
- Attendees typed with a Chinese keyboard can be separated with ，；、 too.
- [docs/translations.md](docs/translations.md): which languages ship, the Chinese glossary, review status and how to send a correction.

### Changed
- Copied free slots and the Command Palette's free slots stay in English while the UI is in Chinese, until the native review.
- Each Chinese string keeps a fingerprint of its English: when the English changes, that string shows in English until someone checks the Chinese again.
- The out-of-office emoji are made in the background a few seconds after start, so the first open never waits for them, and a failure to make them is remembered until FlashCal restarts.

### Fixed
- An ICS feed with non-Latin text in a recurrence day list or an organizer address could stop FlashCal while it read the feed. An all-day date with non-Latin text in the cache could do the same.
- A tray balloon (the fallback when notifications are off) could end with half of an emoji.
- An emoji cache file that was damaged but well formed was used as it was, without its emoji, and never made again.
- An ICS event with a huge length (a DURATION of millions of days) or a repeat rule with a huge interval stopped FlashCal at every sync. Earlier versions had the same bug. Such an event now lasts at most a hundred years, so the rest of the calendar still reads as busy, never as free time.
- With an input method, a letter committed as typed could eat the same letter typed next: "a" committed, then "aron@example.com" typed, gave "aron@example.com".
- An input method could still type into the search box or the new event form after the flyout was hidden.
- Clicking Create while a word was still being composed sent the title without that word.

## [v2.0.11] - 2026-12-23

Out-of-office blocks are easy to spot.

### Added
- A palm tree, sea and sun, in colour, before the title of every block that Outlook shows as "Out of office" (holidays, sick days, any title): the all-day chips, the blocks of the Day view, the Agenda rows and the title of the event sheet. When a block is too narrow, only the palm tree is shown, then the title alone. The title itself does not change: search, copied free slots, the tray tooltip, reminders and the Command Palette JSON keep the calendar's own title. On a PC without the colour emoji font, the title is shown alone, as before. The emoji are drawn once per display scale by a short hidden run of FlashCal and kept in its data folder (`emoji-<scale>.bin`), so the flyout opens as fast and uses as little memory as before.

## [v2.0.10] - 2026-12-23

A Command Palette contract, and answer messages that are easier to read.

### Added
- Command Palette contract, from pull request #1: `FlashCal.exe --cmdpal-json` prints your next meeting, the coming week's events and today's free slots as one JSON object, and `FlashCal.exe --cmdpal-join <event id>` joins a cached meeting. Both are read-only: they answer and exit without a window, without disturbing the running FlashCal, and `--cmdpal-json` writes nothing (no settings, cache or log). Free slots come with the flyout's own rules: when the last sync failed, was partial or is old, or today was not fetched for every calendar, they are refused with a reason, never shown as free time. The JSON holds only what the flyout shows (titles, times, places, calendars it shows), never attendees, organisers or invitation text. `--cmdpal-join` takes only an event id from FlashCal's cache, opens what that meeting's Join button opens, refuses a cancelled meeting, and exits with code 2 for an unknown id and 3 for a meeting without a link it may open, as pull request #1 defined them. When a good sync finds no free slot today, the free-slots text is empty. A test pins every field name, JSON type and exit code of the contract, so a later version cannot break the extension.
- At each start FlashCal notes its folder in `HKCU\Software\WissiW\FlashCal\InstallPath` (only when it moved), so the Command Palette extension finds it wherever it is installed.

### Changed
- A message about an answer that was not sent stays 4 s on screen (was 1.8 s). A message too long for one line wraps, so each one fits at every flyout width, 400 DIP included.
- Clearer wording: "Answer not sent in time, try again" in English, and reviewed Dutch, Spanish and Portuguese messages (one Spanish verb for "try again").
- After Work IQ failed to start, clicking an answer again tries Work IQ again at once, as the message says. Before, a second click within 60 s failed without trying.

### Fixed
- A failed sync is now saved. After a failure, the next start of FlashCal says the last sync failed, and `--cmdpal-json` says `failed` with no free slots, until a sync succeeds. The events of the last good sync stay. Before, the failure was only on screen: a restart, or the JSON, showed the last good data as current.
- An answer that Outlook refused is never reported as "Answer sent": FlashCal checks every status in the reply and says "Answer not confirmed: check the meeting in Outlook".

## [v2.0.9] - 2026-12-23

Clearer messages when an answer to an invitation can't be sent.

### Changed
- Each way an answer can end now has its own plain message, in the 5 languages:
  - "Answer sent" when Outlook confirms it (before: "Response saved").
  - A meeting that is no longer in the calendar after a complete sync says "the meeting may have moved or been removed". After a sync that missed some weeks, it says "calendar could not be checked, refresh and try again": the meeting may have moved into one of those weeks. Before, both said "cancelled or removed". A cancelled meeting says "the meeting was cancelled".
  - An answer that waited more than 3 minutes behind other work says "it waited too long, try again", and one that could not go out because Work IQ did not start says "Microsoft 365 could not be reached, try again". Before, both said "Microsoft 365 sync failed".
  - Any other error, or no result after 10 minutes, says "Answer not confirmed: check the meeting in Outlook", since the answer may have gone out.
- A refresh by hand, or a new Work IQ path in Settings, tries Work IQ again at once. Before, for 60 s after a failed start, they failed at once.
- The answer ring's timer runs only while its ring can be seen. Before, with the meeting's sheet closed, it woke FlashCal 30 times a second until the reply (10 minutes at most).

## [v2.0.8] - 2026-12-23

Answers to invitations stay right when Outlook is slow, and the waiting ring costs almost nothing.

### Changed
- While an answer waits, FlashCal draws only the small turning ring, not the whole flyout: 3 % of one processor core instead of 38 % (median of 3 runs each, test builds, 150 % scale; idle is 2 %). It looks the same.
- When Outlook has not replied after 30 s, FlashCal says "No reply from Outlook yet, still waiting" and keeps the answer buttons locked until the real result. Before, the buttons came back with an error while the answer could still be sent, and a second click sent it again. If no result ever comes, the buttons come back after 10 minutes. An answer that waited more than 3 minutes behind other work is not sent, so it can never go out after its buttons are free.

### Docs
- The README opens with what you get (an annotated picture of the flyout) and a release-by-release road, with the Rust comparison below them.

### Fixed
- An answer clicked while a sync was running is checked against that sync just before it is sent: when the meeting was cancelled, removed or moved, nothing is sent and FlashCal says why.
- A late reply to an earlier answer of the same meeting no longer stops the ring of a newer answer or briefly shows the old answer.
- When Work IQ hangs at start, the requests behind it no longer wait for one more start each. After a failed start, FlashCal waits 60 s before it starts Work IQ again, and several openings of the flyout ask for one start. In the 2.0.7 review, three openings while Work IQ hung made an answer fail after 180 s; it now fails when the first start gives up (45 s at most).

## [v2.0.7] - 2026-12-22

Answers to invitations show that they are on their way, and usually arrive faster.

### Changed
- After you click Accept, Tentative or Decline, the button shows a small turning ring until Outlook replies, and the other two fade. No answer button of that meeting takes a click until then, so a double click sends one answer. The ring shows only when the reply takes more than 250 ms, so a quick reply never flickers. If no reply comes in 30 s, the buttons come back with the usual error message. With Windows animations turned off (Settings > Accessibility > Visual effects > Animation effects), the button shows the label and an ellipsis instead of the ring. Creating a meeting already showed "Creating…" and is unchanged.
- Opening the flyout starts the Work IQ helper in the background when it is closed (since 2.0.6 it closes while the flyout is hidden). An answer clicked 3 s or more after opening no longer waits for the helper to start: 0.8 s instead of 3.0 s with a test helper that starts in 2.1 s, the median start time measured on the test PC. Hidden, the helper still closes, so the memory while hidden does not change. Each opening that finds the helper closed costs its start (about 1.3 s of processor time, unseen).

### Fixed
- 2.0.6 said the helper stays ready for 90 s after an answer or a new meeting. It closes at the next once-a-minute check after that, so 90 to 120 s.

## [v2.0.6] - 2026-12-22

Lighter in the background and a smaller exe.

### Changed
- The Work IQ helper (`workiq.exe`) now runs only while you can use it. It closes after each background sync while the flyout is hidden, and stays ready while the flyout is open and for 90 s after you answer an invitation or create a meeting. Before, its 10-minute idle stop never came, because a sync runs every 3 minutes: the helper kept 40 to 100 MB in memory all day. Hidden, FlashCal and its helper now use 7.7 MB between syncs instead of 97 MB (median over 10 minutes, 2.0.5 and 2.0.6 side by side on the same data). Each background sync starts the helper again: about 2 s that you do not see, and more processor time (8.3 s instead of 3.2 s over the same 10 minutes).
- The released exe no longer holds the test modes (`--selftest`, `--bench`, `--snapshot`, `--dump-layout`, `--sync-once`, `--test-recovery`, `--ics-dump`, `--ics-probe`): run by hand, they could leave test files in your data folder. They are in a separate test build (`cargo build --features proof`) that runs them only with `LOCALAPPDATA` pointed at a temporary folder, and the release check fails an exe that still holds them. The ARM64 exe goes from 1,189,888 to 1,079,808 bytes (1.13 to 1.03 MB), the x64 exe from 1,386,496 to 1,257,472 bytes (1.32 to 1.20 MB).

### Removed
- `--takeover` and `--handback`, maintainer tools that moved a PC from the 2.0 previews to 2.0 and back to 1.3. Updating from 1.3 by extracting the zip over the old folder works as before.

### Development
- The comparisons with FlashCal 1.3 (the layout of every day, free slots, agenda, search, and the ICS parser on the test feeds) are frozen outputs in `tests/golden/`, checked by `cargo test --features proof`. Each one was checked against 1.3 itself before it was frozen, with 0 differences apart from the intentional ones listed in this changelog (2.0.4 meeting links, 2.0.5 UTC offsets of free slots across a clock change), so the proofs no longer need the .NET SDK, Node.js or the 1.3 source tree. A new fictional calendar (`tests/fixtures/layout_synth.json`, 684 meetings over 125 days, the spring clock change included) covers dense days, short meetings and all-day spans.
- `scripts/prove_all.sh` runs every functional check in about 2 minutes plus the build, instead of about 30 minutes. `--full` adds the 40-round memory soak and the benchmarks, and a run turns full by itself when the rendering code changed since the last full run. The upgrade test waits for the first sync instead of a fixed 45 s.
- The layout dump used for the 1.3 comparison now applies the flyout's own calendar rule (no calendar selected = the default calendar).

## [v2.0.5] - 2026-12-22

Fixes from a second strict review (2.0.4).

### Changed
- After you answer an invitation, FlashCal runs one fast sync (after the one in progress, if any), so the changes Outlook makes to the meeting show within seconds.

### Fixed
- Free slots know, per calendar, which dates were fetched completely. A calendar you just turned on, a week that failed to load, a selected calendar the calendar list leaves out, or a cache from an older version says "Not synced yet" instead of a free day. A selected calendar the list leaves out stays in the list, so you can turn it off. The 3-workday view checks the 3 days it shows, and copied slots carry the UTC offset of their own dates across a clock change. After you change your default calendar in Outlook, its meetings and dates go to the new default at the next sync, and a saved choice that lists "default" or a calendar twice is read correctly.
- A click acts on what was under the mouse when you pressed: if a sync redraws a different meeting under the pointer before you release, nothing happens. Calendar toggles and ICS feed buttons name their calendar, not a position in a list. Join, Chat and answer buttons act only on the meeting at the time they show, and an answer is sent only while you can still give one. In the scrolled list the highlight and the click agree on every pixel row.
- An ICS feed below the visible part of the list can no longer be deleted by clicking under the list, and the list scrolls. A feed's delete and colour buttons and a meeting's Join, Chat and answer buttons work only when you can see all of them, and always when you can, at any scroll position and scale. On a short screen the feed list keeps the whole rows that fit and scrolls the others, and on a very short window the feeds sheet keeps its title and its Add button on screen while the part between them scrolls, and the field that gets the keyboard (on open, Tab or a click) scrolls into view.
- A deleted ICS feed never comes back after quitting: the cache is brought in line with the settings at start, the sync thread removes stored copies, and exit waits up to 1 s for it. A feed is removed only once `settings.json` is saved, and FlashCal says so when it cannot save. When `settings.json` could not be read at start, nothing is removed. A change you make while a feed is being added no longer drops that feed. Two feeds saved with the same id, or with ids that differ only by case or punctuation, each get their own at start (the original file is kept aside). A feed saved with an empty id or without the `ics:` prefix gets one too, and a repaired feed keeps its cached meetings. A feed added while `settings.json` could not be read leaves the older feeds in place.
- Adding the first ICS feed clears the "no calendar source" warning and, when it is the only source, gives the data its time. A cancelled meeting closes its sheet and takes no action. A sync thread that stopped can no longer leave a button busy, and a request that never gets an answer frees its button after 10 minutes, counted from that request. A new meeting is never sent twice: its form waits for the answer, and you can close it. A late answer to a form you closed never touches the form you opened since. A meeting created while its date picker was open closes the form, also when the flyout lost focus in between.
- The global shortcut only accepts Ctrl or Alt combinations with one key, everywhere (settings, the 1.3 import, the shortcut field). A plain letter can never become a global shortcut. The shortcut FlashCal owns is the one it skips, checks and releases. The shortcut field records the keys held when you press it, Win included. A shortcut Windows could not release is released again later.
- Moving to a monitor with another scale uses each move's own size, cut to the work area, and the layout follows the window's real size. A failed frame (a failed resize or layer change included) leaves nothing clickable. The pinned taskbar icon is looked up per monitor, and the shortcut opens above the icon of the monitor you are on, never at a position read before Explorer restarted.
- The "No events" message of an empty day stays in place when the day is scrolled, without rebuilding the day on every frame. A second launch while the first one is still starting is no longer dropped: it opens the flyout where you clicked, without closing it. The first tray click after start is no longer taken for a bounce.
- Error texts kept by older versions are shown as "Sync incomplete", never verbatim, also when they contain a colon. The warning that no source is active follows a language switch. The reminder "Off" label is translated. The tray tooltip says "Sync incomplete" instead of "Clear for today" when today is not known, the data is old or the last sync was partial, and it follows failed syncs too.
- `--handback` reads its recovery record once and checks it before changing anything. `--takeover` and `--handback` report every registry, copy and start failure, and the new exe is swapped in only after a complete copy. `--takeover` stops before any change when its record could not restart 1.3, when a start entry cannot be read or when 1.3 cannot be stopped. It reads the 1.3 exe with Windows command-line rules, finds it behind any 1.3 shortcut, counts a Work IQ helper that already exited as stopped, and stages the new exe in a file of its own.

### Security
- ICS feeds: every text is capped (names, emails, links, long UIDs, time zone names), recurrence limits count each candidate date and each occurrence left in the days read once excluded and repeated dates are gone (20,000 per feed, past it the later series are skipped and the feed is known up to the first meeting they leave out, single meetings are still read), a feed cut by a limit shows an error instead of silent free time (when it is added too), and RDATE/EXDATE lists are capped while they are read and matched in constant time. A busy feed with more than 1,000 meetings in the window, or one busy series, is not an error: its dates are known up to the 1,000th meeting (a meeting sent twice counts once, an all-day event on its own date).
- Feed hosts must be plain ASCII (international names in their xn-- form): full-width letters and ideographic dots are refused. A private address is accepted only when it is a proxy Windows is configured to use for that URL.
- One 60 s deadline covers the whole download (name lookup, connection, headers, body, every redirect, every read). Network errors name the host that failed.
- A feed URL stored in plain text in `settings.json` is refused instead of used.
- Release builds no longer carry the build machine's folder paths.

## [v2.0.4] - 2026-12-21

Fixes from a strict review of 2.0.3.

### Fixed
- A malformed or incomplete answer from Work IQ no longer reads as an empty week: only a page that carries its event list counts, so cached events are never deleted by a bad page.
- A new install (and a cache from 1.3) now runs the full 42-day sync right after the first fast sync. Before, the fast sync's time counted as a full sync, so dates past the next 8 days stayed empty until the next timer.
- Join, Chat, Copy link, Outlook and RSVP act on the meeting they were drawn for, even when a sync lands between the frame and the click. A meeting that left the calendar does nothing.
- Free slots for dates that were never synced say so ("Not synced yet") instead of showing a free day, and the copy button is off. Free slots and the tray tooltip use the same calendars as the day view.
- One wrong value in `settings.json` no longer resets every setting: the other values, and the other ICS feeds with their encrypted URLs, are kept. The original file is kept as `settings.json.bad-<time>`.
- An ICS feed deleted during a sync no longer comes back with that sync's events. Only the sync thread writes `cache.json`, through a temp file of its own.
- Reopening after 2 minutes also closes the event sheet, the free-slots panel, menus and forms, and no longer jumps to midnight on its first frame. The first open after a `--background` start is on today at the current hour.
- Error messages in the warning bar are short sentences in your language, instead of raw Work IQ text (which could hold paths, ids or subjects). The log keeps only short codes.
- The tray icon comes back after Explorer restarts. Moving the flyout to a monitor with another scale uses the size Windows suggests.
- The flyout fits the screen: on 1080p at 150 % the default 460 x 760 size is reduced to the work area instead of running under the taskbar.
- A new shortcut is registered before the old one is released: a combination Windows refuses keeps the working one. Alt combinations can be recorded.
- The Auto theme follows Windows for any value other than Dark or Light. The first launch from a pinned icon is no longer taken for a bounce.
- Copy reports a clipboard failure instead of claiming success, and paste respects the field length.

### Security
- ICS recurrence rules have work limits (per period, per event, per feed): a small hostile feed can no longer keep the sync thread busy for minutes. Titles and locations are capped at 512 characters, categories at 16 per event.
- ICS downloads have an overall deadline of 60 s (15 s for the update check), not only a per-read timeout.
- Private, loopback and link-local addresses are refused in every form Windows accepts (`127.1`, `0x7f000001`, `localhost.`, IPv4 inside IPv6), for names that resolve to them, and for the address actually connected when no proxy is in between.
- One set of rules for meeting links: Work IQ join links and web links, ICS links and invitation links all go through the same check. Only https links with a real host, or the Teams links FlashCal builds, are opened. Relative ICS redirects keep the port.
- DPAPI never shows a prompt. The Work IQ client reports the real FlashCal version.

### Changed
- Takeover and handback (maintainer tools) stop with an error, before changing anything, when the recovery record is missing or unreadable, and check every copy and restore.
- The proof scripts fail on any failed step, remove old reports first and build ARM64 with an explicit target. A release build stops when the icon and manifest cannot be embedded.
- `SECURITY.md` and `CONTRIBUTING.md`; README corrections (Scoop, `workIqPath`, `--dump-layout`).

## [v2.0.3] - 2026-12-18

- Join on meetings whose link is only in the invitation: large internal events, forwarded invites, "Join via Teams details below", a Zoom or Meet link in the location. FlashCal reads the location first, then the invitation text of meetings in the next 48 hours that look online, and of any event whose sheet you open ("Looking for the link..." while it reads). Only meeting links are accepted (Teams, Zoom, Google Meet, Webex; an aka.ms link only right after "Join"), Outlook Safe Links are unwrapped, and only the link is kept, never the text. Chat appears only when the link carries the Teams meeting chat.

## [v2.0.2] - 2026-12-18

- Chat button next to Join on Teams meetings, in the event sheet and on the "Live now" / "In N min" banner: it opens the meeting's group chat straight in Teams, as in Outlook. Idea by [@hroutoulp](https://github.com/hroutoulp).

## [v2.0.1] - 2026-12-17

- Reopening after 2 minutes or more (or on a new day) comes back to today at the current hour, with the search cleared; a quick click-away and back keeps the day, search and scroll. The panel no longer reopens on yesterday after midnight. The Agenda opens at the top instead of an hour offset.
- The README inside the zips matches the repository again.

## [v2.0.0] - 2026-12-16

FlashCal is rewritten as a native Windows app in Rust (Win32, Direct2D, DirectWrite, DirectComposition). Same look and features as 1.3, without WebView2 or .NET.

### Changed
- One `FlashCal.exe` of about 1 MB (ARM64 1.0 MB, x64 1.17 MB) instead of a 28.8 MB folder of 27 files plus the .NET runtime. One process instead of 8.
- 77 ms from start to first frame on ARM64 (1.3: about 540 ms), 9 ms to open from the tray.
- 25 MB private memory at first frame, 7.5 MB after 60 s hidden (1.3: 235 MB and 347 MB). Hidden for 60 s, FlashCal releases its graphics device and caches. Scrolling moves a pre-drawn DirectComposition surface: about 1 ms of CPU per frame instead of 9.5 ms.
- Rendering uses WARP (software Direct3D) by default, which costs less memory than the GPU on PCs with shared memory. `"gpu": true` in settings forces the GPU.

### Added
- Automatic import of the 1.3 settings, ICS feeds and cache on first start (read-only). The 1.3 notification identity and start-with-Windows entry are reused, so the update is the same zip-over gesture as before.
- ICS port: RRULE (every BY part, INTERVAL, WKST, COUNT, UNTIL), EXDATE, RECURRENCE-ID, Windows and IANA time zones, `ETag` / `Last-Modified`, DPAPI-encrypted URLs, add and remove feeds with a colour each, ICS-only mode without Work IQ. Checked against the 1.3 parser on the same files: 0 differences.
- Feeds that 1.3 rejected entirely (one event ending before it starts, an unusual `TZID`) now keep their other events.

### Fixed
Found by an audit of the 2.0 preview against the 1.3 fix history and RFC 5545 edge cases, each with a test that failed before the fix:
- Cached attendees capped at 25 per event with the real total kept, as in 1.3 (cache 3.9 MB to 0.8 MB on a large work calendar; older caches are capped on load).
- Refresh is a fast 8-day sync again, not a full 42-day one.
- The full 42-day sync now runs again every 20 minutes (10 to 120) during long sessions, timed from the cache, and a warm restart with a recent cache no longer forces one.
- A week whose next page failed kept only its first page and deleted the rest of its cached events. A week now counts as synced only when all its pages arrive.
- `429` throttling honours `Retry-After` (capped at 30 s) instead of fixed waits.
- The diagnostic log is a 128 KB ring, URLs cut to the host, no error bodies, never an ICS URL.
- The tray tooltip shows the current or next meeting, as in 1.3.
- Free slots warn when the data is doubtful: last sync failed, partial (a calendar or a feed failed) or old. The copied text carries "data from HH:MM".
- ICS: a never-ending rule starting in 1970 jumps straight to the visible window, a failed or corrupt feed keeps its previous events and is reported, redirects are checked at every hop (https only, no private, loopback or link-local host, 10 MB max), and feed URLs never appear in logs or file names.
- Opening from the pinned taskbar icon or the tray icon puts the flyout above the click, on whichever edge the taskbar sits, as in 1.3 (the 2.0 preview always opened bottom right). A second click on the pinned icon closes it. The shortcut opens it above the pinned icon too (found on the taskbar through UI Automation), or where an icon last opened it when FlashCal is not pinned.
- The backdrop is stronger on the light theme (12 % instead of 6 %, it was hard to see).
- The x64 build picks the x64 Work IQ CLI first.
- `--takeover` waits for the running copy to quit and stops, changing nothing, if the exe cannot be replaced.
- Display edge cases: the hour label under the now marker, narrow overlapping cards, the empty-day message next to all-day events, the "All day" label in Agenda, the last attendee cut off in the detail sheet, the free slots box height.

## [v1.3.0] - 2026-12-14

### Added
- **Persistent Work IQ MCP sync engine (`WorkIqMcpClient`)**: keeps a single silent `workiq.exe mcp` stdio session alive instead of spawning cold CLI processes per page, with automatic idle shutdown after 10 minutes (0 MB resident RAM when idle), automatic crash/EOF recovery, and transparent fallback to one-shot CLI mode.
- **Pipelined disjoint-window event fetching**: splits 42-day full syncs into 6 x 7-day slices (and 7-day manual refreshes into 2 x 4-day slices) streamed across 3 concurrent workers (1 slot safely below Exchange Online's `MailboxConcurrency = 4` ceiling), with per-page `429 Retry-After` handling and cross-slice deduplication.
- **Batched metadata fetch (`GetMetadataAsync`)**: fetches calendars and Outlook master categories in a single MCP request (~0.5s instead of ~7s).
- **Dutch (NL) and Portuguese (PT)** localization alongside English (default), French, and Spanish (5 languages total), using a clean native-name dropdown in Settings (`English`, `Français`, `Español`, `Nederlands`, `Português`).
- **Faster writes**: RSVP responses (`do_action`) and quick event creation (`create_entity`) now execute over the warm MCP session (~0.6s instead of ~3.5s).

### Performance
- Full 42-day sync on a 256-event corporate mailbox: **~63s -> ~10.7s cold / ~8.6s warm** (~6-7x faster).
- Near-term Fast sync / manual Refresh: **~15-20s -> ~2-3s**.

## [v1.2.1] - 2026-12-14

### Added
- **Multilingual UI (EN / FR / ES)** with **English as the default** for new installs; covers the flyout UI, localized dates, copied Free Slots text, tray menu, tray tooltip, and Windows toast reminder buttons.
- **One-click Copy Free Slots**: computes available windows locally across all enabled Microsoft 365 and ICS calendars with configurable work hours (`WorkdayStartHour` / `WorkdayEndHour`), weekend skipping, and timezone label.
- **Two-tier smart sync**: fast near-term refresh merged into the 42-day local cache, automatic wake-from-sleep refresh, delay-after-completion scheduling, and fast 7-day manual refresh with instant toast feedback.
- **Customizable global hotkey** right inside Settings (supports AZERTY / QWERTZ / QWERTY layouts, with automatic rollback if Windows rejects a conflicting shortcut).
- **System / Dark / Light theme** (`Auto` follows Windows 11 light/dark mode live), live next-meeting tray tooltip, and optional manual GitHub update checker in Settings.
- **Privacy-safe local diagnostic log** (`%LocalAppData%\FlashCal\flashcal.log`, 128 KB ring buffer) that automatically redacts URLs and never writes event titles, attendees, or secrets.
- **Modular frontend** (`wwwroot/js/{palette,i18n,layout,preview,app}.js`) and expanded automated test suite (`43` unit tests including full `SyncCoordinator` state-machine coverage).

### Fixed
- Fixed a race condition where `SyncCoordinator` could emit `StateChanged` before clearing `IsSyncing`, leaving the footer stuck on "Syncing..." even after sync completed.
- Fixed warm restarts and manual Refresh clicks silently escalating into a full 42-day crawl when metadata refreshed.
- Fixed Outlook all-day "Working elsewhere" banners (`showAs=workingElsewhere`) blocking Free Slots availability.
- Capped cached attendees to 25 per event while preserving the exact `TotalAttendeeCount` in the event detail sheet, cutting cache size by ~6x on large corporate calendars.
- Hardened WebView2 navigation (`NavigationStarting` locked to `https://app.flashcal.local/`, `NewWindowRequested` blocked) and ICS redirect validation (SSRF / HTTP downgrade protection).

## [v1.2.0] - 2026-12-12

First release of the two-tier sync, Copy Free Slots, the theme setting, the update check, the modular UI and the security hardening described under v1.2.1. v1.2.1 added Spanish, its fixes, the tests and this changelog.

## [v1.1.0] - 2026-12-11

### Added
- Universal live `.ics` / `webcal://` / `webcals://` calendar subscriptions (Google Calendar, Apple iCloud, Outlook.com, Proton Calendar, Nextcloud) with conditional ETag caching and pure-ICS mode without Work IQ CLI.
- At-rest encryption of private ICS subscription URLs using Windows DPAPI (`CurrentUser`).
- Per-feed custom Fluent color presets and provider-adaptive meeting join labels (Teams, Google Meet, Zoom, Webex).

### Fixed
- Cleaned `dist\FlashCal` before every publish in `scripts\Publish-FlashCal.ps1` to prevent mixed x64/ARM64 `WebView2Loader.dll` mismatches.

## [v1.0.0] - 2026-12-11

### Added
- Initial open-source release of FlashCal for Windows 11 (`win-x64` and `win-arm64`).
- Taskbar-anchored WebView2 calendar flyout with Day & Agenda views, 7-day strip, mini month picker, live search, real Outlook category colors (all 25 Microsoft Graph presets), one-click Teams join, RSVP, quick event creation, and Windows 11 toast reminders.

[Unreleased]: https://github.com/WissiW/FlashCal/compare/v2.0.16...HEAD
[v2.0.16]: https://github.com/WissiW/FlashCal/releases/tag/v2.0.16
[v2.0.15]: https://github.com/WissiW/FlashCal/releases/tag/v2.0.15
[v2.0.14]: https://github.com/WissiW/FlashCal/releases/tag/v2.0.14
[v2.0.13]: https://github.com/WissiW/FlashCal/releases/tag/v2.0.13
[v2.0.12]: https://github.com/WissiW/FlashCal/releases/tag/v2.0.12
[v2.0.11]: https://github.com/WissiW/FlashCal/releases/tag/v2.0.11
[v2.0.10]: https://github.com/WissiW/FlashCal/releases/tag/v2.0.10
[v2.0.9]: https://github.com/WissiW/FlashCal/releases/tag/v2.0.9
[v2.0.8]: https://github.com/WissiW/FlashCal/releases/tag/v2.0.8
[v2.0.7]: https://github.com/WissiW/FlashCal/releases/tag/v2.0.7
[v2.0.6]: https://github.com/WissiW/FlashCal/releases/tag/v2.0.6
[v2.0.5]: https://github.com/WissiW/FlashCal/releases/tag/v2.0.5
[v2.0.4]: https://github.com/WissiW/FlashCal/releases/tag/v2.0.4
[v2.0.3]: https://github.com/WissiW/FlashCal/releases/tag/v2.0.3
[v2.0.2]: https://github.com/WissiW/FlashCal/releases/tag/v2.0.2
[v2.0.1]: https://github.com/WissiW/FlashCal/releases/tag/v2.0.1
[v2.0.0]: https://github.com/WissiW/FlashCal/releases/tag/v2.0.0
[v1.3.0]: https://github.com/WissiW/FlashCal/releases/tag/v1.3.0
[v1.2.1]: https://github.com/WissiW/FlashCal/releases/tag/v1.2.1
[v1.2.0]: https://github.com/WissiW/FlashCal/releases/tag/v1.2.0
[v1.1.0]: https://github.com/WissiW/FlashCal/releases/tag/v1.1.0
[v1.0.0]: https://github.com/WissiW/FlashCal/releases/tag/v1.0.0
