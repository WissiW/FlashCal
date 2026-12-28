# FlashCal: Design Principles & Project Goals

Check every new feature ask, refactor, or PR against these principles and measurable goals before writing code.

## Design Principles
1. Native lightweight first: stay a single native Rust Win32/Direct2D/DirectComposition executable with zero WebView2, Electron, or heavy UI framework tax.
2. Fail-closed calendar truth: missing, partial, or stale sync data must never read as free time, and a click must never act on the wrong or a cancelled meeting.
3. Zero user or build-machine leaks: keep personal data, company terms, and local build paths out of the UI, logs, public tree, and shipped binaries.
4. Deletion over patches: cut dead layers, keep decorative extras optional and off by default, and prefer one simple fail-closed fuse over complex salvage logic.
5. Proof over guesses: every optimization or fix is backed by real measurements on target Windows hardware (native ARM64 and x64), compared against the empty-window floor.

## Project Goals & Subsystem Metrics
Current verified native ARM64 medians (`docs/metrics/arm64/rust-v2-median.json`):

| Subsystem | Metric | Current Baseline | Guard / Target |
|---|---|---|---|
| Footprint | Shipped single exe size | 1.19 MB | Stay well under 2 MB; re-measure after every feature |
| Memory (asleep) | Private RAM after hide & device release | 7.3 MB (7.0 MB after 6 cycles) | Stay under 20 MB leak gate (normal < 12 MB) |
| Memory (idle) | Private RAM idle visible (2 s) | 23.3 MB (24.9 MB first frame) | Keep tiny vs WebView2; no unbounded drift (< 1.0 MB/round over 40 rounds) |
| Responsiveness | Open from hidden warm / released | 13.5 ms warm / 25.3 ms released (61.3 ms cold first frame) | Stay near the OS DWM/D2D floor; layered scroll > 60 fps (now 123.6 fps, 0.13 ms CPU/frame) |
| Reliability | 4 real-user release guarantees | 100% unit + proof suite green on ARM64 & x64 | Zero crashes, zero stuck-busy UI, zero wrong-meeting clicks, zero false free slots |

## Empirical Pre-Build Gate
Before coding a new ask:
1. Check whether it violates any principle above or regresses a subsystem metric.
2. If it adds UI or runtime cost, prove the delta in a small reversible scratch probe first (A/B against current baseline on identical fixtures).
3. Defer non-blocking edge-case polish (hostile feeds, hand-edited impossible settings) to `[Unreleased]` once the 4 real-user guarantees hold.
