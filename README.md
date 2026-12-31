# FlashCal

Your calendar, one click away on the Windows 11 taskbar. See your day, join a meeting, answer an invite or copy your free slots without opening Outlook.

FlashCal works with Microsoft 365 through the Work IQ CLI, and with any calendar you can subscribe to with an ICS link: Google, iCloud, Outlook.com, Proton or Nextcloud. It's one exe of about 1 MB, with nothing else to install.

![What you get with FlashCal](docs/what-you-get.png)

## The road so far
FlashCal started as a C# app built on WebView2. Version 2 is a native rewrite in Rust (Win32, Direct2D, DirectWrite and DirectComposition): same look, a fraction of the weight. Updating from 1.3 keeps your settings, calendars, ICS feeds, shortcut and reminders. Since then, a release every day or two:

![The road so far, release by release](docs/road-so-far.png)

![Why we rebuilt FlashCal in Rust](docs/why-rust-comparison.png)

## Features
- Flyout above the taskbar of the active monitor, hidden on click outside or Escape (FlashCal keeps running: its tray icon, the shortcut or starting it again brings it back). Drag it by its header to put it anywhere: it then stays open and on top, as with the pin. Global shortcut, `Ctrl+Alt+C` by default, editable in Settings.
- Microsoft 365 through the [Work IQ CLI](https://github.com/microsoft/work-iq) (no app registration), live `.ics`, `webcal://` and `webcals://` feeds (Google Calendar, iCloud, Outlook.com, Proton, Nextcloud), or ICS feeds alone without Work IQ.
- Day and Agenda views, 7-day strip, month picker, search, calendar toggles, the 25 Outlook category colours, a colour per ICS feed, tentative stripes, declined events muted, side-by-side overlaps, and a palm tree, sea and sun before every out-of-office block.
- One-click Join (Teams, Google Meet, Zoom, Webex), also when the link is only in the invitation text, and, for Teams meetings, a Chat button that opens the meeting chat, RSVP, quick event creation on Microsoft 365 calendars, toast reminders with a Join button.
- Copy free slots: your free time across every enabled calendar, with work hours and weekends skipped, copied as text in English, French, Spanish, Dutch, Portuguese or Simplified Chinese. When the last sync failed, was partial or is old, the panel and the copied text say so ("data from 14:05"), and dates that were never synced show "Not synced yet", so a failed calendar never reads as free time.
- Live tray tooltip with the next or current meeting, Auto / Dark / Light theme that follows Windows live, 6 languages including Simplified Chinese (its key strings reviewed by a native speaker in [issue #2](https://github.com/WissiW/FlashCal/issues/2), where wording feedback is welcome; see [docs/translations.md](docs/translations.md)).
- Fast sync: a refresh covers the next 8 days in a few seconds, a full 42-day sync runs every 20 minutes (10 to 120). Throttling (`429 Retry-After`) is honoured, and a page that fails or comes back malformed never deletes the events already cached for that week.

<p>
<img src="docs/shots/readme-agenda-light.png" alt="Agenda" width="260">
<img src="docs/shots/readme-slots-light.png" alt="Free slots" width="260">
<img src="docs/shots/readme-ics-dark.png" alt="ICS feeds" width="260">
</p>

## Install
1. Download `FlashCal-win-x64.zip` (Intel or AMD PCs) or `FlashCal-win-arm64.zip` (Snapdragon PCs) from [Releases](https://github.com/WissiW/FlashCal/releases).
2. Extract it to a folder of your choice and run `FlashCal.exe`. It sits in the notification area.
3. Choose at least one calendar source:
   - ICS feeds: open Calendars > Add ICS feed and paste an `https://` or `webcal://` subscription URL.
   - Microsoft 365: install the Work IQ CLI.
     ```powershell
     npm install -g @microsoft/workiq
     workiq accept-eula
     ```
     If `workiq.exe` is not on `PATH` or in `%APPDATA%\npm`, set `FLASHCAL_WORKIQ_PATH` or the `workIqPath` key in `%LocalAppData%\FlashCal-Rust\settings.json`.

To install with Scoop, run `scoop install https://raw.githubusercontent.com/WissiW/FlashCal/main/packaging/scoop/flashcal.json`. Use `scoop update flashcal` for updates.

## Command Palette
For a Command Palette extension, FlashCal answers two read-only commands. Each prints one line of JSON and exits; it opens no window and leaves the running FlashCal alone.
- `FlashCal.exe --cmdpal-json`: the next meeting, the coming week's events and today's free slots. It writes nothing. When the last sync failed, was partial or is old, or today was not fetched for every calendar, `freeSlotsText` is empty and `freeSlotsRefusalReason` says why. When a good sync finds no free slot today, both are empty. Only what the flyout shows is listed: no attendees, organisers or invitation text.
- `FlashCal.exe --cmdpal-join <event id>`: opens what that meeting's Join button opens. Only an event id from FlashCal's cache is accepted, never a URL. Ids with `@` or `/` (ICS feeds) are accepted. Exit code 0: the link went to Windows; 2: unknown id, a meeting that has ended (`"reason": "meeting-ended"`) or Windows did not open it; 3: the meeting has no link its Join button would open (`"reason": "no-join-link"`). In `--cmdpal-json`, `hasJoinLink` is true exactly when the Join button has a meeting link to open.
- At each start FlashCal notes its folder in `HKCU\Software\WissiW\FlashCal\InstallPath`, so the extension finds it wherever it is installed.

## Update from 1.x
Same gesture as before:
1. Right-click the FlashCal tray icon > Quit FlashCal.
2. Extract the 2.0 zip over your FlashCal folder (replace `FlashCal.exe`) and run `FlashCal.exe`.

On first start FlashCal 2 imports, read-only, what 1.3 saved in `%LocalAppData%\FlashCal`: theme, language, shortcut, reminders, enabled and declined calendars, sync intervals, work hours, Work IQ path, window size and position, ICS feeds (URLs decrypted and encrypted again for 2.0), and the event cache, so the first open is instant. It keeps the same notification identity and the same start-with-Windows entry, so notifications and autostart carry on.

FlashCal 2 writes its own data to `%LocalAppData%\FlashCal-Rust` and never changes the 1.3 files. The old .NET files stay in the folder and are not used, so you can delete everything except `FlashCal.exe`. To go back to 1.3, extract the 1.3 zip over the folder again.

If you installed 1.x with Scoop, `scoop update flashcal` does the same (manifest in `packaging/scoop`).

Later updates: Settings > Check opens the latest release.

## Numbers
Same Windows 11 ARM64 laptop, median of 5 runs, warm disk cache. FlashCal 2.0.16 sizes measured on 31 December 2026, hidden memory with 2.0.6 and checked again with 2.0.7, times on 22 December 2026 with 2.0.5 (see the method), 1.3 on 16 December 2026.

| | 1.3 (C# + WebView2) | 2.0.16 ARM64 | 2.0.16 x64 |
|---|---|---|---|
| App folder | 28.8 MB, 27 files, plus the .NET runtime | 1.12 MB, 1 exe | 1.30 MB, 1 exe |
| Start to first frame | about 540 ms | 65 ms | 90 ms (emulated) |
| Open from the tray | not measured | 13 ms, 24 ms after 60 s hidden | 13 ms, 24 ms (emulated) |
| Private memory, first frame | 235 MB, 8 processes | 24 MB, 1 process | 37 MB (emulated) |
| Private memory, idle | 347 MB, 8 processes (hidden) | 21 MB, 7.4 MB after 60 s hidden | 37 MB, 29 MB after 60 s hidden (emulated) |
| Event cache on disk (16 Dec data) | 1.03 MB | 0.76 MB | 0.76 MB |
| Hidden between syncs, with the Work IQ helper | the helper runs all the time (40 to 100 MB more) | 7.7 MB, the helper closes after each sync (2.0.5: 97 MB) | not measured |

Method:
- Memory is the private bytes of the whole process tree. The Work IQ CLI is left out on both sides, since both versions use the same one, except in the "with the Work IQ helper" row. Sizes are in MB of 1,048,576 bytes.
- Hidden with the Work IQ helper: 2.0.5 and 2.0.6 started side by side with `--run-offscreen --background` in two sandboxed copies of the same settings and cache, the whole process tree sampled every second for 10 minutes (4 syncs each), median. The helper's own size varies with Microsoft 365 data and over the day (40 to 100 MB). 2.0.7 starts the helper when the flyout opens: the installed app, opened for 5 s and then hidden, used 8.7 MB (median over the next 10 minutes; 2.0.6 with the same steps: 9.9 MB).
- 1.3 start time and first-frame memory: a WinForms + WebView2 host with the same HTML and data, runs 2 to 5 (run 1 was disk-cold). 1.3 hidden memory: the real 1.3 running in the tray. 2.0: `FlashCal.exe --bench`, a real window placed off screen. Idle is 2 s after the first frame.
- Open from the tray is the time from the show call to the frame on screen, after a normal hide (drawing surfaces dropped, graphics device kept: `openFromHiddenWarmMs`) and after 60 s hidden (the device is released and created again: `openFromReleasedMs`). Both include the wait for the next screen refresh. Showing it again right after a hide, before anything is dropped, takes 9 ms (`toggleShowMs`).
- The infographic uses the ARM64 values above, rounded: 1.12 MB, 65 ms cold start, 13 ms open from the tray, 21 MB idle, 7 MB asleep (after 60 s hidden).
- Times and the other memory values come from the last bench run on a quiet PC (22 December, 2.0.5 before its last fixes, which do not change the cost of start-up or drawing). 2.0.6 does not change start-up or drawing either (it removes code and closes the Work IQ helper when hidden). Its proof run ran with the screen at 60 Hz, where every time that waits for the screen moves to steps of 16.7 ms. There, the 2.0.5 exe and the 2.0.6 test build, run in turn 10 times each, gave matching values: first frame 75 and 75.5 ms, open from the tray 20.5 and 20.6 ms, idle 19.9 and 19.7 MB, 8.3 and 8.4 MB after 60 s hidden. 2.0.7 adds a ring that is drawn only while an answer to an invitation is on its way, so start-up, drawing and idle use do not change either (2.0.6 and 2.0.7 shown side by side for 2 minutes, twice: 0.02 to 0.08 s of processor time each, 22 to 24 MB). The 2.0.7 proof run ran while other jobs kept the processor at 100 %, so its bench files are not used. Once the PC was quiet, the 2.0.6 and 2.0.7 test builds, run in turn 10 times each, gave first frame 78.9 and 79.7 ms, open from the tray 20.4 and 20.2 ms, idle 20.1 and 20.1 MB, 8.0 and 8.0 MB after 60 s hidden. 2.0.8 draws only the ring while an answer waits, instead of the whole flyout: 3.1 % of one processor core instead of 38.5 % (test builds off screen at 150 %, median of 3 runs each; idle 1.8 to 2.3 %). Start-up, drawing and idle do not change. 2.0.9 changes messages and when Work IQ is tried again, and stops the ring's timer while its ring cannot be seen: start-up, drawing and idle do not change either. 2.0.10 adds the Command Palette commands, which run only when called, and wraps a long message on two lines: its full proof run gave first frame 66.7 ms, open from the tray 12.8 ms, idle 21.5 MB and 7.2 MB after 60 s hidden, within the run-to-run spread of the values above. 2.0.11 draws a palm tree, sea and sun before out-of-office titles from a bitmap made once per display scale by a short hidden run of FlashCal, so the flyout never loads the colour emoji font (a first build that drew it in every frame cost 12 MB and 22 ms per open). With out-of-office blocks on screen (demo data), the 2.0.10 and 2.0.11 test builds, run in turn 9 times each, gave 26.6 and 25.3 ms of drawing before the first frame (the time after the graphics device is ready, which swings less with the PC's load), open from the tray 12.5 and 13.2 ms, idle 17.3 and 17.1 MB, 5.8 and 5.8 MB after 60 s hidden. A full proof run on the real calendar, with out-of-office blocks in view (the build before the emoji were set closer together, which changes only the bitmap), gave first frame 70.8 ms, open from the tray 12.7 ms, idle 23.5 MB and 7.2 MB after 60 s hidden. The final proof run went on a PC at 100 % load, so its times are not used; there, both test builds run in turn 5 times each still gave the same memory (idle 14.2 and 14.5 MB, 5.8 and 5.5 MB after 60 s hidden). 2.0.12 adds Simplified Chinese (its strings, input method support) and draws Chinese text with the zh-CN locale only when Chinese is the UI language: its full proof run on a quiet PC (real calendar, French UI) gave first frame 61.3 ms, open from the tray 13.5 ms, idle 23.3 MB and 7.3 MB after 60 s hidden, within the spread of the runs above. 2.0.13 adds tooltips to the header, two notifications and a wider drag handle: its full proof run had the screen at 60 Hz, where open times move to steps of 16.7 ms, so its times are not used. On that screen, the 2.0.12 and 2.0.13 test builds, run in turn 10 times each, gave first frame 67.8 and 67.7 ms, open from the tray 21.1 and 21.1 ms, idle 22.4 and 22.8 MB, 7.4 and 7.3 MB hidden after six opens. 2.0.14 changes no drawing code (search, attendees, notifications, tooltips and the Command Palette contract), so start-up, drawing and idle do not change. 2.0.15 only hides two Outlook links when FlashCal has ICS feeds only, and 2.0.16 changes how ICS feeds are read and how Microsoft 365 is synced, not the drawing code. The exe sizes are those of the 2.0.16 release build (ARM64 1,169,920 bytes, x64 1,360,384 bytes).
- The x64 build was measured on the same ARM64 PC under the x64 emulator, which is slower and uses more memory than a real x64 PC. Its sizes are exact, its times and memory are upper bounds.
- The floor, the same exe drawing a plain colour only, is 50 ms to first frame and 5.3 MB after 60 s hidden on ARM64: what is left above it is the cost of Windows itself.

## Contributors
Thanks to everyone who helped shape FlashCal.

<table>
  <tr>
    <td align="center"><a href="https://github.com/hroutoulp"><img src="https://github.com/hroutoulp.png?size=100" width="64" alt="hroutoulp"><br><sub><b>hroutoulp</b></sub></a><br>🤔 Idea: meeting Chat button</td>
    <td align="center"><a href="https://github.com/gensm"><img src="https://github.com/gensm.png?size=100" width="64" alt="gensm"><br><sub><b>gensm</b></sub></a><br>🌍 Translation (Simplified Chinese review)<br>🐛 Bug reports</td>
  </tr>
</table>

## Privacy
Everything stays on your PC. ICS URLs are encrypted with Windows DPAPI (current user) and never written to logs or file names (feeds are stored under a hash). The diagnostic log, `%LocalAppData%\FlashCal-Rust\flashcal-rs.log`, is a 128 KB ring with URLs cut to the host, and never holds titles, attendees or secrets. ICS feeds are fetched over `https` only, with private, loopback and link-local addresses refused (in every IP form, for names that resolve to them, and for the address actually connected), every redirect checked, 10 MB and 60 s at most, and limits on recurrence rules. Meeting links go through one check before they open: https with a real host, or the Teams links FlashCal builds. Join links found in an invitation are stored in `links.json` (event id and link only, never the invitation text). The update check is one request to the GitHub Releases API, only when you click Check. No telemetry.

## Build from source
Rust 1.85 or later with a `gnullvm` host toolchain, the `aarch64-pc-windows-gnullvm` and `x86_64-pc-windows-gnullvm` targets, and the `ucrt` release of [llvm-mingw](https://github.com/mstorsjo/llvm-mingw) on `PATH` (user install, no Visual Studio needed). CONTRIBUTING.md has the rustup commands.

```bash
cargo build --release --target aarch64-pc-windows-gnullvm    # ARM64
cargo build --release --target x86_64-pc-windows-gnullvm     # x64
```

The ARM64 build writes `target/aarch64-pc-windows-gnullvm/release/FlashCalRs.exe`. The x64 build uses `target/x86_64-pc-windows-gnullvm/release/FlashCalRs.exe`.

With Git Bash and Python, `scripts/package.sh` writes both zips to `dist/` and updates `packaging/scoop/flashcal.json`. Each zip contains the executable as `FlashCal.exe`.

The exe only links Windows system DLLs (d2d1, dwrite, dcomp, d3d11, user32, winhttp, the universal CRT).

## Tests
Contributors can run the unit tests without private data:

```bash
cargo test --release --features proof --target aarch64-pc-windows-gnullvm    # ARM64
cargo test --release --features proof --target x86_64-pc-windows-gnullvm     # x64
```

`--features proof` adds the test modes and their tests, including the frozen comparisons with FlashCal 1.3 in `tests/golden/` (layout of every day, free slots, agenda, search, and the ICS parser on the feeds in `tests/ics*`). Each one was checked against 1.3 itself before it was frozen, so no 1.3 install, .NET or Node.js is needed. Times depend on the time zone: where the UTC offsets differ from the zone they were frozen in, the goldens are skipped with a note.

The maintainer proofs need a FlashCal 1.3 install with settings and a cache, the 1.3 build (`V13_DIST`, default `../FlashCal/dist/FlashCal`) for the upgrade test, Git Bash, Python with Pillow and a signed-in Work IQ CLI.

- `scripts/prove_all.sh` runs every check in a sandbox in a few minutes: unit tests and goldens, a live sync, the self-test, crash recovery, pixel comparisons and snapshots on both architectures, then the zips, the release gate and the upgrade tests. `scripts/prove_all.sh --full` adds the 40-round memory soak and the benchmarks; run it before a release.
- `scripts/sandbox_upgrade.py` extracts the zip over a copy of 1.3 and checks settings, autostart, notifications and shortcuts with Work IQ and ICS or with ICS alone.

The released exe takes `--background` (start hidden, used by the start-with-Windows entry) and `--run-offscreen 30` (the full app in an off-screen window for 30 s, used by the upgrade test). The test modes (`--snapshot out.png`, `--bench out.json`, `--selftest out.json`, `--sync-once out.json`, `--dump-layout out.json`, `--test-recovery out.json`) are in the test build only (`cargo build --release --features proof`), and they run only with `LOCALAPPDATA` pointed at a temporary folder.

## License
MIT
