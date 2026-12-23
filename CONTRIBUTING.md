# Contributing to FlashCal

You need Rust 1.85 or later with a `gnullvm` host toolchain, and the `ucrt` release of [llvm-mingw](https://github.com/mstorsjo/llvm-mingw) with its `bin` folder on `PATH`. No Visual Studio. Release builds need the target-specific `windres` from llvm-mingw to embed the icon, manifest and version info.

```bash
# on an ARM64 PC (on x64, use stable-x86_64-pc-windows-gnullvm)
rustup toolchain install stable-aarch64-pc-windows-gnullvm
rustup default stable-aarch64-pc-windows-gnullvm
rustup target add aarch64-pc-windows-gnullvm x86_64-pc-windows-gnullvm
cargo test --release --features proof --target aarch64-pc-windows-gnullvm
```

On x64, use `cargo test --release --features proof --target x86_64-pc-windows-gnullvm`. Unit tests need no private data. They use `%TEMP%\flashcal-unit-tests` and never touch your real FlashCal data folder. `--features proof` adds the test modes and the frozen comparisons with FlashCal 1.3 (`tests/golden/`). No .NET SDK, Node.js or 1.3 source tree is needed. After a change that moves the layout or the ICS output on purpose, write them again with `FCR_GOLDEN_WRITE=1` and explain the difference in the pull request.

## Edit, test, prove

The scripts run in Git Bash. If cargo is not on `PATH`, set `RUST_ENV` to the script that sets up your toolchain.

While you edit, run the unit tests of both architectures in parallel on a fast test profile (opt-level 1, no LTO, incremental). After a one-line edit, both results come back in about 11 seconds, instead of about 50 seconds per architecture with the release settings.

```bash
scripts/fast_test.sh                # every test, ARM64 and x64
scripts/fast_test.sh ics::tests     # only the tests whose name matches
```

Before a pull request, run `scripts/prove_all.sh`. It takes a few minutes. It checks the toolchain first, runs the fast tests, then the proofs of both architectures, the zips, the release gate, the upgrade tests and the public tree. It stops at the first red step and names it. Add `--keep-going` to see every red step in one run.

Before a release, run `scripts/prove_all.sh --full`. It adds the 40-round memory soak, the benchmarks and the unit tests built with the shipped settings (opt-level z, fat LTO). In that run, each hostile ICS feed must also take less than 10 seconds.

Unit tests count work, not time. A test of a slow path bounds what the code does: dates read, time zone conversions, rule candidates and properties scanned (`work` in `src/ics.rs`). A busy PC or x64 emulation never turns it red, and a change that makes a feed read twice as much does. Do not add a millisecond bar to a unit test.

To render a sample day offscreen, run this in Git Bash. The test modes are in the test build only, and they run only in a temporary data folder, which also keeps your settings out of the image.

```bash
cargo build --release --features proof --target aarch64-pc-windows-gnullvm
D="$(mktemp -d)"
LOCALAPPDATA="$(cygpath -w "$D")" target/aarch64-pc-windows-gnullvm/release/FlashCalRs.exe --snapshot "$(cygpath -w "$D/out.png")" --cache tests/fixtures/readme_demo.json --at "2026-12-16 14:22"
echo "$(cygpath -w "$D/out.png")"   # open it, then: rm -rf "$D"
```

For x64, replace `aarch64` with `x86_64` in the build and snapshot lines. The image and its data folder stay in the temporary folder printed by the last line.

Keep each pull request to one change. For a bug fix, include a test that fails before the fix and passes after it.
