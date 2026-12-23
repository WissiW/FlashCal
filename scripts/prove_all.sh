#!/usr/bin/env bash
# Everything before a release, in sandboxes (the running app and its data are never touched):
#   0. preflight: cargo, both targets, both windres, python with PIL (stops in about a second)
#   1. scripts/fast_test.sh: unit tests of both architectures in parallel on the fast profile
#   2. scripts/prove_arch.sh arm64 and x64: unit tests (bug tests included), real Work IQ sync,
#      self-test, crash recovery (and the Work IQ child closed after a hidden sync), v1.3 parity
#      (frozen layout and ICS goldens), layered = one-pass pixels, snapshots
#   3. scripts/package.sh: both zips + Scoop manifest, then scripts/check_binary.py on both zips
#      (after its self-test, scripts/test_check_binary.py)
#   4. scripts/sandbox_upgrade.py: zip over a copy of a v1.3 folder (arm64, x64, x64 ICS only),
#      never when packaging failed (the zips in dist/ would not be this tree's)
#   5. scripts/export_public.sh: public tree without personal traces
# The run stops at the first red step; --keep-going runs the other steps too and reports them all.
# A default run has every functional check and takes a few minutes. --full adds the 40-round
# ARM64 self-test soak (memory drift), the benches (5 runs + floor, the README numbers), the unit
# tests and goldens on the shipped codegen and the wall-clock guard of the hostile ICS feeds: run
# it before a release. A default run turns full by itself when the render path (RENDER_PATH)
# changed since the last full run that passed (docs/metrics/full-pass.txt).
# usage: scripts/prove_all.sh [--full] [--keep-going]      (RUST_ENV = toolchain env script, optional)
set -u
cd "$(dirname "$0")/.." || exit 2
T_ALL=$SECONDS
FULL=0; KEEP=0
for a in "$@"; do
  case $a in --full) FULL=1 ;; --keep-going) KEEP=1 ;; *) echo "usage: scripts/prove_all.sh [--full] [--keep-going]" >&2; exit 2 ;; esac
done

if [ -n "${RUST_ENV:-}" ]; then source "$RUST_ENV"; fi
miss=""
for t in cargo rustc aarch64-w64-mingw32-windres x86_64-w64-mingw32-windres python cygpath sha256sum; do
  command -v "$t" >/dev/null || miss="$miss $t"
done
if [ -z "$miss" ]; then
  root=$(rustc --print sysroot)
  for tr in aarch64-pc-windows-gnullvm x86_64-pc-windows-gnullvm; do [ -d "$root/lib/rustlib/$tr" ] || miss="$miss rust-target-$tr"; done
  python -c "import PIL" 2>/dev/null || miss="$miss python-PIL"
fi
if [ -n "$miss" ]; then
  echo "######## preflight FAILED, missing:$miss (source your toolchain env script or set RUST_ENV)"
  echo "######## prove_all: FAILURES"
  exit 2
fi
echo "######## preflight ok in $((SECONDS - T_ALL)) s"

RENDER_PATH="src/gfx.rs src/svg.rs src/palette.rs"
MARK=docs/metrics/full-pass.txt
if [ $FULL = 0 ] && ! sha256sum -c --quiet --status "$MARK" 2>/dev/null; then
  echo "render path changed since the last full run (or no full run recorded): full run"
  FULL=1
fi
export FCR_PROOF_FULL=$FULL
fail=0
times=()
finish() {
  echo; echo "######## times ($([ $FULL = 1 ] && echo full || echo default) run, $((SECONDS - T_ALL)) s in all; cargo builds are inside the steps)"
  printf '%s\n' "${times[@]}"
  if [ $fail = 0 ] && [ $FULL = 1 ]; then sha256sum $RENDER_PATH > "$MARK"; fi
  echo; echo "######## prove_all: $([ $fail = 0 ] && echo ALL PASS || echo FAILURES)"
  exit $fail
}
run() {
  local t=$SECONDS name=$1; echo; echo "######## $1"; shift
  if "$@"; then times+=("$((SECONDS - t)) s  $name"); return 0; fi
  fail=1; times+=("$((SECONDS - t)) s  $name: FAILED")
  echo "######## FAILED: $name, after $((SECONDS - T_ALL)) s"
  [ $KEEP = 1 ] || finish
  return 1
}
run "unit tests, both architectures (fast profile)" scripts/fast_test.sh
run "arm64 proofs" scripts/prove_arch.sh arm64
run "x64 proofs (emulated on an ARM64 PC)" scripts/prove_arch.sh x64
packaged=0
run "package" scripts/package.sh && packaged=1
run "release gate self-test" python scripts/test_check_binary.py
if [ $packaged = 1 ]; then
  run "release gate: no build-machine path and no test mode in the zipped exes" python scripts/check_binary.py dist/FlashCal-win-arm64.zip dist/FlashCal-win-x64.zip
  for a in arm64 x64; do run "upgrade sandbox $a" python scripts/sandbox_upgrade.py dist/FlashCal-win-$a.zip $a docs/metrics/sandbox-$a.json; done
  run "upgrade sandbox x64, ICS only" python scripts/sandbox_upgrade.py dist/FlashCal-win-x64.zip x64-ics docs/metrics/sandbox-x64-ics-only.json --ics-only
else
  echo; echo "######## release gate and upgrade sandboxes: not run, packaging failed (no zip of this tree)"
fi
run "public tree" scripts/export_public.sh
finish
