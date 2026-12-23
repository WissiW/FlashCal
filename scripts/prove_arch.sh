#!/usr/bin/env bash
# Full proof run for one architecture, in a sandboxed data folder (copies of the v1.3 data and of
# the FlashCal 2 settings; the running app's own files are never written):
#   unit tests (native or emulated x64), real Work IQ sync, self-test, crash recovery, v1.3 parity
#   (frozen layout and ICS goldens), layered = one-pass pixels, snapshots, benches (5 runs).
# Default run: every functional check, a 2-round self-test (1 round for x64 under emulation, whose
# memory checks are not judged), unit tests and goldens on the fast profile. --full (or
# FCR_PROOF_FULL=1) adds the 40-round ARM64 soak (memory drift) and the benches, and runs the unit
# tests on the shipped codegen with the 10 s wall-clock guard of the hostile ICS feeds: before a
# release, and whenever the render path changed (prove_all.sh).
# usage: scripts/prove_arch.sh arm64|x64 [--full]        (results in docs/metrics/<arch>/)
# Set FCR_PROOF_INJECT_FAIL=layered to verify a failing pixel check survives tee and fails the run.
set -u
set -o pipefail
cd "$(dirname "$0")/.." || exit 1
ARCH=${1:-arm64}
FULL=${FCR_PROOF_FULL:-0}; [ "${2:-}" = --full ] && FULL=1
if [ -n "${RUST_ENV:-}" ]; then source "$RUST_ENV"; fi
# same flags as package.sh; the proven exe adds the test modes (cargo feature `proof`), the
# shipped one is built without them by package.sh
source scripts/release_flags.sh || exit 1
case $ARCH in
  arm64) TGT="--target aarch64-pc-windows-gnullvm"; BIN=target/aarch64-pc-windows-gnullvm/release/FlashCalRs.exe ;;
  x64) TGT="--target x86_64-pc-windows-gnullvm"; BIN=target/x86_64-pc-windows-gnullvm/release/FlashCalRs.exe ;;
  *) echo "arch?"; exit 2 ;;
esac
M="docs/metrics/$ARCH"; mkdir -p "$M" || exit 1
S=$(cygpath -m "${TMPDIR:-$TEMP}")/fc-proof-$ARCH || exit 1
rm -rf "$S" || exit 1
mkdir -p "$S/Local/FlashCal" "$S/Local/FlashCal-Rust" || exit 1
REAL13="$LOCALAPPDATA\\FlashCal"; REAL2="$LOCALAPPDATA\\FlashCal-Rust"
cp "$REAL13/settings.json" "$REAL13/cache.json" "$S/Local/FlashCal/" || exit 1
cp "$REAL2/settings.json" "$S/Local/FlashCal-Rust/" 2>/dev/null || true
[ -f "$REAL2/backdrop.png" ] && cp "$REAL2/backdrop.png" "$S/Local/FlashCal-Rust/"
# unit tests and goldens: the fast profile in a default run (the build scripts/fast_test.sh left
# in target/fast/<arch>), the shipped codegen (opt-level z, fat LTO) in a full run, which also
# times every hostile ICS feed against the 10 s promise (FCR_WALL_CLOCK, src/ics.rs `work`)
if [ "$FULL" = 1 ]; then TEST=(cargo test --release $TGT --features proof); export FCR_WALL_CLOCK=1
else TEST=(env CARGO_TARGET_DIR=target/fast/$ARCH cargo test --profile fastest $TGT --features proof); fi
# the exe under test is a copy (cargo cannot overwrite a running exe, and nothing locks target/)
T0=$SECONDS
if ! cargo build --release $TGT --features proof > "$S/build.log" 2>&1 || ! "${TEST[@]}" --no-run >> "$S/build.log" 2>&1; then
  grep -i error "$S/build.log" >&2 || tail -20 "$S/build.log" >&2
  exit 1
fi
BUILD_S=$((SECONDS - T0))
E="$S/FlashCalRs.exe"; cp "$BIN" "$E" || exit 1
LOCALAPPDATA=$(cygpath -w "$S/Local") || exit 1
export LOCALAPPDATA FLASHCAL_SANDBOX="proof-$ARCH"
fail=0
step() { echo "== $1"; }
py() { python -c "$1" || fail=1; }

step "unit tests ($ARCH)"
rm -f "$M/unit-tests.txt" || exit 1
"${TEST[@]}" 2>&1 | grep -E "test result|FAILED|panicked" | tee "$M/unit-tests.txt" || fail=1
if ! grep -q "test result: ok" "$M/unit-tests.txt" || grep -q FAILED "$M/unit-tests.txt"; then fail=1; fi

step "real Work IQ sync (fast 8 days, then full 42 days)"
rm -f "$M/sync-once.json" || exit 1
"$E" --sync-once "$M/sync-once.json" || fail=1
py "import json; d=json.load(open('$M/sync-once.json')); print({k: d.get(k) for k in ('ok','mcpStartMs','fastSyncMs','fullSyncMs','events','calendars','withJoin')}); assert d['ok']"
py "import os, json; p=os.path.join(os.environ['LOCALAPPDATA'],'FlashCal-Rust','cache.json'); c=json.load(open(p,encoding='utf-8-sig')); m=max((len(e.get('attendees') or []) for e in c['events']), default=0); print('cache', os.path.getsize(p), 'bytes,', len(c['events']), 'events, max stored attendees', m); assert m <= 25"

# WARP and DirectWrite caches warm up over 7 to 18 rounds: drift is judged on the second half of
# 40 rounds, in a full run on ARM64 only. Every functional check runs from round 1.
ROUNDS=2; [ "$FULL" = 1 ] && ROUNDS=40; [ "$ARCH" = x64 ] && ROUNDS=1
step "self-test ($ROUNDS rounds)"
rm -f "$M/selftest.json" || exit 1
FCR_ST_ROUNDS=$ROUNDS "$E" --selftest "$M/selftest.json" || fail=1
py "import json; d=json.load(open('$M/selftest.json')); print('ok', d['ok'], 'renders', d['renders'], 'actions', d['actions'], 'mem per round', d['privateMB_afterEachRound'][:3], '...', d['privateMB_afterEachRound'][-2:], 'hidden', d['privateMB_afterHide'], 'released', d['privateMB_afterRelease']); [print('  FAIL', c['check']) for c in d['checks'] if not c['pass']]; assert d['ok']"

step "crash recovery (workiq killed mid-session), then the child closed after a hidden sync"
rm -f "$M/recovery.json" || exit 1
"$E" --test-recovery "$M/recovery.json" || fail=1
py "import json; d=json.load(open('$M/recovery.json')); print(d); assert d.get('pass')"

step "v1.3 parity, frozen (layout and ICS goldens, tests/golden/)"
rm -f "$M/golden.txt" || exit 1
FCR_GOLDEN_STRICT=1 "${TEST[@]}" golden -- --nocapture --test-threads=1 2>&1 | grep -E "golden (ICS|layout)|test result|FAILED|panicked" | tee "$M/golden.txt" || fail=1
grep -q "test result: ok. 2 passed" "$M/golden.txt" || fail=1
[ "$(grep -c "differences 0" "$M/golden.txt")" -eq 6 ] || fail=1

step "layered window = one-pass render"
rm -f "$M/layered.txt" || exit 1
layered=(scripts/check_layered.py)
if [ "${FCR_PROOF_INJECT_FAIL:-}" = layered ]; then
  layered=(-c 'import sys; print("Injected layered failure"); sys.exit(1)')
fi
FCR_EXE=$(cygpath -w "$E") FCR_CACHE="$LOCALAPPDATA\\FlashCal\\cache.json" python "${layered[@]}" | tee "$M/layered.txt" || fail=1
[ -s "$M/layered.txt" ] || fail=1

step "snapshots"
rm -f "$M"/snap-*.png || exit 1
AT="2026-12-16 14:22"
"$E" --snapshot "$M/snap-day-dark.png" --theme dark --at "$AT" || fail=1
# ICS sheet with a real feed: the data folder left by scripts/sandbox_upgrade.py when it ran
UP="$(cygpath -m "${SANDBOX_ROOT:-${TMPDIR:-$TEMP}}")/fc-sandbox-$ARCH/Local"
if [ -d "$UP/FlashCal-Rust" ]; then LOCALAPPDATA=$(cygpath -w "$UP") "$E" --snapshot "$M/snap-ics-dark.png" --theme dark --at "$AT" --pop ics || fail=1
else "$E" --snapshot "$M/snap-ics-dark.png" --theme dark --at "$AT" --pop ics || fail=1; fi
"$E" --snapshot "$M/snap-slots-light.png" --theme light --at "$AT" --slots || fail=1
"$E" --snapshot "$M/snap-settings-dark.png" --theme dark --at "$AT" --pop settings || fail=1
# 2.0.11: out-of-office titles with the colour emoji (fictional fixture)
"$E" --snapshot "$M/snap-oof-dark.png" --theme dark --lang en --at "2026-12-16 09:40" --cache tests/fixtures/oof_demo.json || fail=1
n=$(find "$M" -maxdepth 1 -name 'snap-*.png' -size +0 | wc -l)
echo "$n snapshots"
[ "$n" -eq 5 ] || fail=1

if [ "$FULL" = 1 ]; then
  step "benches (5 runs + floor)"
  rm -f "$M/bench.txt" || exit 1
  FCR_EXE=$(cygpath -w "$E") FCR_METRICS=$(cygpath -w "$PWD/$M") python scripts/bench_all.py 5 | tee "$M/bench.txt" || fail=1
  [ -s "$M/bench.txt" ] || fail=1
else
  step "benches: not in a default run (--full)"
fi

echo "== $ARCH: $([ $fail = 0 ] && echo ALL PASS || echo FAILURES) ($([ "$FULL" = 1 ] && echo full || echo default) run, $((SECONDS - T0 - BUILD_S)) s of checks after $BUILD_S s of cargo build)"
exit $fail
