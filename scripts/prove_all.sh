#!/usr/bin/env bash
# Everything before a release, in sandboxes (the running app and its data are never touched):
#   1. scripts/prove_arch.sh arm64 and x64: unit tests (bug tests included), real Work IQ sync,
#      self-test, crash recovery (and the Work IQ child closed after a hidden sync), v1.3 parity
#      (frozen layout and ICS goldens), layered = one-pass pixels, snapshots
#   2. scripts/package.sh: both zips + Scoop manifest, then scripts/check_binary.py on both zips
#      (after its self-test, scripts/test_check_binary.py)
#   3. scripts/sandbox_upgrade.py: zip over a copy of a v1.3 folder (arm64, x64, x64 ICS only)
#   4. scripts/export_public.sh: public tree without personal traces
# A default run has every functional check and takes a few minutes. --full adds the 40-round
# ARM64 self-test soak (memory drift) and the benches (5 runs + floor, the README numbers): run it
# before a release. A default run turns full by itself when the render path (RENDER_PATH) changed
# since the last full run that passed (docs/metrics/full-pass.txt).
# usage: scripts/prove_all.sh [--full]        (RUST_ENV = toolchain env script, optional)
set -u
cd "$(dirname "$0")/.."
RENDER_PATH="src/gfx.rs src/svg.rs src/palette.rs"
MARK=docs/metrics/full-pass.txt
FULL=0; [ "${1:-}" = --full ] && FULL=1
if [ $FULL = 0 ] && ! sha256sum -c --quiet --status "$MARK" 2>/dev/null; then
  echo "render path changed since the last full run (or no full run recorded): full run"
  FULL=1
fi
export FCR_PROOF_FULL=$FULL
fail=0
T_ALL=$SECONDS
times=()
run() { local t=$SECONDS name=$1; echo; echo "######## $1"; shift; "$@" || { echo "######## FAILED: $*"; fail=1; }; times+=("$((SECONDS - t)) s  $name"); }
run "arm64 proofs" scripts/prove_arch.sh arm64
run "x64 proofs (emulated on an ARM64 PC)" scripts/prove_arch.sh x64
run "package" scripts/package.sh
run "release gate self-test" python scripts/test_check_binary.py
run "release gate: no build-machine path and no test mode in the zipped exes" python scripts/check_binary.py dist/FlashCal-win-arm64.zip dist/FlashCal-win-x64.zip
for a in arm64 x64; do run "upgrade sandbox $a" python scripts/sandbox_upgrade.py dist/FlashCal-win-$a.zip $a docs/metrics/sandbox-$a.json; done
run "upgrade sandbox x64, ICS only" python scripts/sandbox_upgrade.py dist/FlashCal-win-x64.zip x64-ics docs/metrics/sandbox-x64-ics-only.json --ics-only
run "public tree" scripts/export_public.sh
echo; echo "######## times ($([ $FULL = 1 ] && echo full || echo default) run, $((SECONDS - T_ALL)) s in all; cargo builds are inside the arch proofs and package)"
printf '%s\n' "${times[@]}"
if [ $fail = 0 ] && [ $FULL = 1 ]; then sha256sum $RENDER_PATH > "$MARK"; fi
echo; echo "######## prove_all: $([ $fail = 0 ] && echo ALL PASS || echo FAILURES)"
exit $fail
