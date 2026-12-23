#!/usr/bin/env bash
# Release packaging, same gesture as v1.3: FlashCal-win-x64.zip and FlashCal-win-arm64.zip with
# FlashCal.exe + README.md + LICENSE at the zip root (extract over the old FlashCal folder).
# Also writes packaging/scoop/flashcal.json with the zip hashes. Nothing is published.
# usage: scripts/package.sh            (out: dist/)
set -eu
set -o pipefail
cd "$(dirname "$0")/.."
# toolchain: set RUST_ENV to your env script (rustup + llvm-mingw), or have cargo on PATH
if [ -n "${RUST_ENV:-}" ]; then source "$RUST_ENV"; fi
# no build-machine folder in the panic paths of the exe (checked after packaging)
source scripts/release_flags.sh
VER=$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)
# no zip of an older tree is left behind when a build below fails
rm -f dist/FlashCal-win-arm64.zip dist/FlashCal-win-x64.zip
cargo build --release --target aarch64-pc-windows-gnullvm
cargo build --release --target x86_64-pc-windows-gnullvm
mkdir -p dist packaging/scoop
for pair in "arm64:target/aarch64-pc-windows-gnullvm/release/FlashCalRs.exe" "x64:target/x86_64-pc-windows-gnullvm/release/FlashCalRs.exe"; do
  arch=${pair%%:*}; exe=${pair#*:}
  d="dist/FlashCal-win-$arch"
  rm -rf "$d"; mkdir -p "$d"
  cp "$exe" "$d/FlashCal.exe"
  cp README.md LICENSE "$d/"
  python - "$d" "dist/FlashCal-win-$arch.zip" <<'EOF'
import sys, zipfile, os
src, out = sys.argv[1], sys.argv[2]
if os.path.exists(out): os.remove(out)
with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
    for n in ["FlashCal.exe", "README.md", "LICENSE"]:
        z.write(os.path.join(src, n), n)
EOF
done
# release gate: fail when a shipped exe carries a build-machine path
python scripts/check_binary.py dist/FlashCal-win-arm64.zip dist/FlashCal-win-x64.zip
python - "$VER" <<'EOF'
import hashlib, json, sys
ver = sys.argv[1]
h = {a: hashlib.sha256(open(f"dist/FlashCal-win-{a}.zip", "rb").read()).hexdigest() for a in ("x64", "arm64")}
base = "https://github.com/WissiW/FlashCal/releases/download"
m = {
    "version": ver,
    "description": "Fast, compact Windows 11 taskbar calendar flyout for Microsoft 365 (Work IQ) and live ICS feeds. Native, no WebView.",
    "homepage": "https://github.com/WissiW/FlashCal",
    "license": "MIT",
    "architecture": {
        "64bit": {"url": f"{base}/v{ver}/FlashCal-win-x64.zip", "hash": h["x64"]},
        "arm64": {"url": f"{base}/v{ver}/FlashCal-win-arm64.zip", "hash": h["arm64"]},
    },
    "shortcuts": [["FlashCal.exe", "FlashCal"]],
    "checkver": "github",
    "autoupdate": {"architecture": {
        "64bit": {"url": f"{base}/v$version/FlashCal-win-x64.zip"},
        "arm64": {"url": f"{base}/v$version/FlashCal-win-arm64.zip"},
    }},
}
open("packaging/scoop/flashcal.json", "w", newline="\n").write(json.dumps(m, indent=4) + "\n")
for a in ("x64", "arm64"):
    import os
    # MB of 1,048,576 bytes, the unit of the README and release notes
    print(f"dist/FlashCal-win-{a}.zip  {os.path.getsize(f'dist/FlashCal-win-{a}.zip')/1048576:.2f} MB  sha256 {h[a]}")
EOF
