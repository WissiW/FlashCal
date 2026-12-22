#!/usr/bin/env bash
# Everything before a release, in sandboxes (the running app and its data are never touched):
#   1. scripts/prove_arch.sh arm64 and x64: unit tests (bug tests included), real Work IQ sync,
#      self-test (40 rounds), crash recovery, layout parity with v1.3, layered = one-pass pixels,
#      ICS parity with v1.3's parser, snapshots, benches (5 runs + floor)
#   2. scripts/package.sh: both zips + Scoop manifest, then scripts/check_binary.py on both zips
#      (after its self-test, scripts/test_check_binary.py)
#   3. scripts/sandbox_upgrade.py: zip over a copy of a v1.3 folder (arm64, x64, x64 ICS only)
#   4. scripts/takeover_sandbox.py: takeover from the preview state, locked exe, handback
#   5. scripts/export_public.sh: public tree without personal traces
# usage: scripts/prove_all.sh        (RUST_ENV = toolchain env script, optional)
set -u
cd "$(dirname "$0")/.."
fail=0
run() { echo; echo "######## $1"; shift; "$@" || { echo "######## FAILED: $*"; fail=1; }; }
run "arm64 proofs" scripts/prove_arch.sh arm64
run "x64 proofs (emulated on an ARM64 PC)" scripts/prove_arch.sh x64
run "package" scripts/package.sh
run "release gate self-test" python scripts/test_check_binary.py
run "release gate: no build-machine path in the zipped exes" python scripts/check_binary.py dist/FlashCal-win-arm64.zip dist/FlashCal-win-x64.zip
for a in arm64 x64; do run "upgrade sandbox $a" python scripts/sandbox_upgrade.py dist/FlashCal-win-$a.zip $a docs/metrics/sandbox-$a.json; done
run "upgrade sandbox x64, ICS only" python scripts/sandbox_upgrade.py dist/FlashCal-win-x64.zip x64-ics docs/metrics/sandbox-x64-ics-only.json --ics-only
run "takeover / handback sandbox" python scripts/takeover_sandbox.py target/aarch64-pc-windows-gnullvm/release/FlashCalRs.exe docs/metrics/takeover-sandbox.json
run "public tree" scripts/export_public.sh
echo; echo "######## prove_all: $([ $fail = 0 ] && echo ALL PASS || echo FAILURES)"
exit $fail
