# FlashCal

A fast, compact Windows 11 taskbar calendar flyout for Microsoft 365 (through the Work IQ CLI) and live ICS calendars.

Version 2 is a native rewrite in Rust: Win32, Direct2D, DirectWrite and DirectComposition. No WebView2, no .NET, one exe of about 1 MB with nothing to install next to it. It looks and behaves like 1.3, and an update from 1.3 keeps your settings, calendars, ICS feeds, shortcut and reminders.

![Why we rebuilt FlashCal in Rust](docs/why-rust-comparison.png)

<img src="docs/shots/readme-day-dark.png" alt="FlashCal 2: day view" width="340">

## Features
- Flyout above the taskbar of the active monitor, hidden on click outside or Escape, pin to keep it on top and drag it anywhere. Global shortcut, `Ctrl+Alt+C` by default, editable in Settings.
- Microsoft 365 through the [Work IQ CLI](https://github.com/microsoft/work-iq) (no app registration), live `.ics`, `webcal://` and `webcals://` feeds (Google Calendar, iCloud, Outlook.com, Proton, Nextcloud), or ICS feeds alone without Work IQ.
- Day and Agenda views, 7-day strip, month picker, search, calendar toggles, the 25 Outlook category colours, a colour per ICS feed, tentative stripes, declined events muted, side-by-side overlaps.
- One-click Join (Teams, Google Meet, Zoom, Webex), also when the link is only in the invitation text, and, for Teams meetings, a Chat button that opens the meeting chat, RSVP, quick event creation on Microsoft 365 calendars, toast reminders with a Join button.
- Copy free slots: your free time across every enabled calendar, with work hours and weekends skipped, copied as text in English, French, Spanish, Dutch or Portuguese. When the last sync failed, was partial or is old, the panel and the copied text say so ("data from 14:05"), and dates that were never synced show "Not synced yet", so a failed calendar never reads as free time.
- Live tray tooltip with the next or current meeting, Auto / Dark / Light theme that follows Windows live, 5 languages.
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

## Update from 1.x
Same gesture as before:
1. Right-click the FlashCal tray icon > Quit FlashCal.
2. Extract the 2.0 zip over your FlashCal folder (replace `FlashCal.exe`) and run `FlashCal.exe`.

On first start FlashCal 2 imports, read-only, what 1.3 saved in `%LocalAppData%\FlashCal`: theme, language, shortcut, reminders, enabled and declined calendars, sync intervals, work hours, Work IQ path, window size and position, ICS feeds (URLs decrypted and encrypted again for 2.0), and the event cache, so the first open is instant. It keeps the same notification identity and the same start-with-Windows entry, so notifications and autostart carry on.

FlashCal 2 writes its own data to `%LocalAppData%\FlashCal-Rust` and never changes the 1.3 files. The old .NET files stay in the folder and are not used, so you can delete everything except `FlashCal.exe`. To go back to 1.3, extract the 1.3 zip over the folder again.

If you installed 1.x with Scoop, `scoop update flashcal` does the same (manifest in `packaging/scoop`).

Later updates: Settings > Check opens the latest release.

## Numbers
Same Windows 11 ARM64 laptop, median of 5 runs, warm disk cache. FlashCal 2.0.5 measured on 22 December 2026, 1.3 on 16 December 2026.

| | 1.3 (C# + WebView2) | 2.0.5 ARM64 | 2.0.5 x64 |
|---|---|---|---|
| App folder | 28.8 MB, 27 files, plus the .NET runtime | 1.13 MB, 1 exe | 1.32 MB, 1 exe |
| Start to first frame | about 540 ms | 65 ms | 90 ms (emulated) |
| Open from the tray | not measured | 13 ms, 24 ms after 60 s hidden | 13 ms, 24 ms (emulated) |
| Private memory, first frame | 235 MB, 8 processes | 24 MB, 1 process | 37 MB (emulated) |
| Private memory, idle | 347 MB, 8 processes (hidden) | 21 MB, 7.4 MB after 60 s hidden | 37 MB, 29 MB after 60 s hidden (emulated) |
| Event cache on disk (16 Dec data) | 1.03 MB | 0.76 MB | 0.76 MB |

Method:
- Memory is the private bytes of the whole process tree. The Work IQ CLI is left out on both sides, since both versions use the same one. Sizes are in MB of 1,048,576 bytes.
- 1.3 start time and first-frame memory: a WinForms + WebView2 host with the same HTML and data, runs 2 to 5 (run 1 was disk-cold). 1.3 hidden memory: the real 1.3 running in the tray. 2.0: `FlashCal.exe --bench`, a real window placed off screen. Idle is 2 s after the first frame.
- Open from the tray is the time from the show call to the frame on screen, after a normal hide (drawing surfaces dropped, graphics device kept: `openFromHiddenWarmMs`) and after 60 s hidden (the device is released and created again: `openFromReleasedMs`). Both include the wait for the next screen refresh. Showing it again right after a hide, before anything is dropped, takes 9 ms (`toggleShowMs`).
- The infographic uses the ARM64 values above, rounded: 65 ms cold start, 13 ms open from the tray, 21 MB idle, 7 MB asleep (after 60 s hidden).
- Times and memory come from the last bench run on a quiet PC (22 December, 2.0.5 before its last fixes, which do not change the cost of start-up or drawing). The final proof run of 2.0.5 ran on a busy PC (the floor took 121 ms instead of 50 ms). There, the build before the last fixes and the final build, run in turn 6 times each, gave matching values: first frame 93 and 95 ms, open from the tray 19 and 19.5 ms, idle 20 and 19 MB. The exe sizes are those of the final build.
- The x64 build was measured on the same ARM64 PC under the x64 emulator, which is slower and uses more memory than a real x64 PC. Its sizes are exact, its times and memory are upper bounds.
- The floor, the same exe drawing a plain colour only, is 50 ms to first frame and 5.3 MB after 60 s hidden on ARM64: what is left above it is the cost of Windows itself.

## Contributors
Thanks to everyone who helped shape FlashCal.

<table>
  <tr>
    <td align="center"><a href="https://github.com/hroutoulp"><img src="https://github.com/hroutoulp.png?size=100" width="64" alt="hroutoulp"><br><sub><b>hroutoulp</b></sub></a><br>🤔 Idea: meeting Chat button</td>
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
cargo test --release --target aarch64-pc-windows-gnullvm    # ARM64
cargo test --release --target x86_64-pc-windows-gnullvm     # x64
```

The maintainer proofs need a FlashCal 1.3 install with settings and a cache, the 1.3 source tree and build, Git Bash, Node.js, Python with Pillow, the .NET 10 SDK and a signed-in Work IQ CLI. Set `V13_REPO` for the source tree (default `../FlashCal`) and `V13_DIST` for the build (default `../FlashCal/dist/FlashCal`).

- `scripts/prove_arch.sh arm64` (or `x64`) runs unit tests, a live sync, 40 self-test rounds, crash recovery, layout and pixel comparisons, ICS checks, snapshots and benchmarks in a sandbox.
- `scripts/ics_parity.sh` compares the Rust parser with the 1.3 parser on the test feeds.
- `scripts/sandbox_upgrade.py` extracts the zip over a copy of 1.3 and checks settings, autostart, notifications and shortcuts with Work IQ and ICS or with ICS alone.

Other modes: `--snapshot out.png` (offscreen render), `--bench out.json`, `--sync-once out.json`, `--dump-layout out.json`, `--run-offscreen 30`, `--background`.

## License
MIT
