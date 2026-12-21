# Contributing to FlashCal

Install stable Rust with rustup and put the `bin` directory from [llvm-mingw](https://github.com/mstorsjo/llvm-mingw) on `PATH`. Release builds need its target-specific `windres` to embed the icon, manifest and version info.

```bash
rustup target add aarch64-pc-windows-gnullvm x86_64-pc-windows-gnullvm
cargo test --release --target aarch64-pc-windows-gnullvm
```

On x64, use `cargo test --release --target x86_64-pc-windows-gnullvm`. Unit tests need no private data. They use `%TEMP%\flashcal-unit-tests` and never touch your real FlashCal data folder.

To render a sample day offscreen, run this in Git Bash. The temporary data folder keeps your settings out of the image.

```bash
cargo build --release --target aarch64-pc-windows-gnullvm
LOCALAPPDATA="$(cygpath -w "$(mktemp -d)")" target/aarch64-pc-windows-gnullvm/release/FlashCalRs.exe --snapshot out.png --cache tests/fixtures/readme_demo.json --at "2026-12-16 14:22"
```

For x64, replace `aarch64` with `x86_64` in both lines.

Keep each pull request to one change. For a bug fix, include a test that fails before the fix and passes after it.
