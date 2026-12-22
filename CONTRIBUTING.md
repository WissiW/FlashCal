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

To render a sample day offscreen, run this in Git Bash. The test modes are in the test build only, and they run only in a temporary data folder, which also keeps your settings out of the image.

```bash
cargo build --release --features proof --target aarch64-pc-windows-gnullvm
D="$(mktemp -d)"
LOCALAPPDATA="$(cygpath -w "$D")" target/aarch64-pc-windows-gnullvm/release/FlashCalRs.exe --snapshot "$(cygpath -w "$D/out.png")" --cache tests/fixtures/readme_demo.json --at "2026-12-16 14:22"
echo "$(cygpath -w "$D/out.png")"   # open it, then: rm -rf "$D"
```

For x64, replace `aarch64` with `x86_64` in the build and snapshot lines. The image and its data folder stay in the temporary folder printed by the last line.

Keep each pull request to one change. For a bug fix, include a test that fails before the fix and passes after it.
