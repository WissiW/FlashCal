#!/usr/bin/env bash
# Full proof run for one architecture, in a sandboxed data folder (copies of the v1.3 data and of
# the FlashCal 2 settings; the running app's own files are never written):
#   unit tests (native or emulated x64), real Work IQ sync, self-test, crash recovery, layout parity
#   with v1.3's layout.js, layered = one-pass pixels, ICS parity with v1.3's parser, benches (5 runs).
# usage: scripts/prove_arch.sh arm64|x64        (results in docs/metrics/<arch>/)
# Set FCR_PROOF_INJECT_FAIL=layered to verify a failing pixel check survives tee and fails the run.
set -u
set -o pipefail
cd "$(dirname "$0")/.." || exit 1
V13_REPO=${V13_REPO:-../FlashCal}
ARCH=${1:-arm64}
if [ -n "${RUST_ENV:-}" ]; then source "$RUST_ENV"; fi
# same flags as package.sh, so the exe proven here is the one shipped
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
# the exe under test is a copy (cargo cannot overwrite a running exe, and nothing locks target/)
if ! cargo build --release $TGT > "$S/build.log" 2>&1; then
  grep -i error "$S/build.log" >&2 || tail -20 "$S/build.log" >&2
  exit 1
fi
E="$S/FlashCalRs.exe"; cp "$BIN" "$E" || exit 1
LOCALAPPDATA=$(cygpath -w "$S/Local") || exit 1
export LOCALAPPDATA FLASHCAL_SANDBOX="proof-$ARCH"
fail=0
step() { echo "== $1"; }
py() { python -c "$1" || fail=1; }

step "unit tests ($ARCH)"
rm -f "$M/unit-tests.txt" || exit 1
cargo test --release $TGT 2>&1 | grep -E "test result|FAILED|panicked" | tee "$M/unit-tests.txt" || fail=1
if ! grep -q "test result: ok" "$M/unit-tests.txt" || grep -q FAILED "$M/unit-tests.txt"; then fail=1; fi

step "real Work IQ sync (fast 8 days, then full 42 days)"
rm -f "$M/sync-once.json" || exit 1
"$E" --sync-once "$M/sync-once.json" || fail=1
py "import json; d=json.load(open('$M/sync-once.json')); print({k: d.get(k) for k in ('ok','mcpStartMs','fastSyncMs','fullSyncMs','events','calendars','withJoin')}); assert d['ok']"
py "import os, json; p=os.path.join(os.environ['LOCALAPPDATA'],'FlashCal-Rust','cache.json'); c=json.load(open(p,encoding='utf-8-sig')); m=max((len(e.get('attendees') or []) for e in c['events']), default=0); print('cache', os.path.getsize(p), 'bytes,', len(c['events']), 'events, max stored attendees', m); assert m <= 25"

step "self-test"
# WARP and DirectWrite caches warm up over 7 to 18 rounds. Judge drift on the second half of 40 rounds.
rm -f "$M/selftest.json" || exit 1
FCR_ST_ROUNDS=40 "$E" --selftest "$M/selftest.json" || fail=1
py "import json; d=json.load(open('$M/selftest.json')); print('ok', d['ok'], 'renders', d['renders'], 'actions', d['actions'], 'mem per round', d['privateMB_afterEachRound'][:3], '...', d['privateMB_afterEachRound'][-2:], 'hidden', d['privateMB_afterHide'], 'released', d['privateMB_afterRelease']); [print('  FAIL', c['check']) for c in d['checks'] if not c['pass']]; assert d['ok']"

step "crash recovery (workiq killed mid-session)"
rm -f "$M/recovery.json" || exit 1
"$E" --test-recovery "$M/recovery.json" || fail=1
py "import json; d=json.load(open('$M/recovery.json')); print(d); assert d.get('pass')"

step "layout parity with v1.3 layout.js (both caches)"
for c in "$LOCALAPPDATA\\FlashCal\\cache.json" "$LOCALAPPDATA\\FlashCal-Rust\\cache.json"; do
  rm -f "$M/parity-report.json" "$M/parity-rust.json" || exit 1
  if ! "$E" --dump-layout "$M/parity-rust.json" --cache "$c"; then fail=1; continue; fi
  node scripts/parity.mjs "$V13_REPO/src/FlashCal.App/wwwroot" "$c" "$M/parity-rust.json" "$M/parity-report.json" | tail -2 || fail=1
  py "import json; d=json.load(open('$M/parity-report.json')); assert d['diffCount'] == 0 and d['checks'] > 1000, d['kinds']"
done

step "layered window = one-pass render"
rm -f "$M/layered.txt" || exit 1
layered=(scripts/check_layered.py)
if [ "${FCR_PROOF_INJECT_FAIL:-}" = layered ]; then
  layered=(-c 'import sys; print("Injected layered failure"); sys.exit(1)')
fi
FCR_EXE=$(cygpath -w "$E") FCR_CACHE="$LOCALAPPDATA\\FlashCal\\cache.json" python "${layered[@]}" | tee "$M/layered.txt" || fail=1
[ -s "$M/layered.txt" ] || fail=1

step "ICS parity with v1.3 Ical.Net parser"
rm -f "$M/ics-parity.txt" || exit 1
scripts/ics_parity.sh "$E" "$(cygpath -m "$S")/ics-parity" | tee "$M/ics-parity.txt" |  grep -E "==|differ|missing|extra|failed|  " | sed -n '1,20p' || fail=1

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
n=$(find "$M" -maxdepth 1 -name 'snap-*.png' -size +0 | wc -l)
echo "$n snapshots"
[ "$n" -eq 4 ] || fail=1

step "benches (5 runs + floor)"
rm -f "$M/bench.txt" || exit 1
FCR_EXE=$(cygpath -w "$E") FCR_METRICS=$(cygpath -w "$PWD/$M") python scripts/bench_all.py 5 | tee "$M/bench.txt" || fail=1
[ -s "$M/bench.txt" ] || fail=1

echo "== $ARCH: $([ $fail = 0 ] && echo ALL PASS || echo FAILURES)"
exit $fail
