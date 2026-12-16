#!/usr/bin/env bash
# ICS parity: v1.3's own parser (FlashCal.Core.dll + Ical.Net from the v1.3 build, read-only,
# through a small .NET harness built in a scratch folder) vs the Rust port, on the test feeds.
# usage: scripts/ics_parity.sh <FlashCal exe> <out dir>     (exit 1 on any difference)
set -u
cd "$(dirname "$0")/.."
EXE=${1:-./target/release/FlashCalRs.exe}
OUT=${2:-${TMPDIR:-/tmp}/ics-parity}
V13=${V13_DIST:-../FlashCal/dist/FlashCal}
H="$OUT/harness"
mkdir -p "$H"
if [ ! -x "$H/out/icsharness.exe" ]; then
  W=$(cygpath -m "$(cd "$V13" && pwd)")
  sed "s|@DIST@|$W|g" tools/ics-harness/icsharness.csproj.in > "$H/icsharness.csproj"
  cp tools/ics-harness/Program.cs "$H/"
  (cd "$H" && dotnet build -c Release -o out > build.log 2>&1) || { echo "harness build failed"; tail -5 "$H/build.log"; exit 2; }
fi
fail=0
run() { # <set> <start> <end>
  local d=$1 a=$2 b=$3 T OW
  T=$(cygpath -w "$PWD/tests/$d"); OW=$(cygpath -w "$OUT")
  "$H/out/icsharness.exe" "$T" "$OW\\v13-$d.json" "$a" "$b" > /dev/null || { echo "harness failed on $d"; fail=1; return; }
  "$EXE" --ics-dump "$T" "$OW\\rust-$d.json" "$a" "$b"
  echo "== $d ($a .. $b)"
  python scripts/ics_parity.py "$OW\\v13-$d.json" "$OW\\rust-$d.json" "$OW\\report-$d.json" || fail=1
}
run ics 2026-12-09T00:00:00Z 2027-01-20T00:00:00Z
run ics-dst 2027-02-25T00:00:00Z 2027-04-30T00:00:00Z
# feeds where v1.3 throws and drops the whole feed: the port keeps them (expected difference)
echo "== ics-v13-fails (v1.3 drops these feeds, the port keeps their events)"
T=$(cygpath -w "$PWD/tests/ics-v13-fails"); OW=$(cygpath -w "$OUT")
"$H/out/icsharness.exe" "$T" "$OW\\v13-fails.json" 2026-12-09T00:00:00Z 2027-01-20T00:00:00Z > /dev/null
"$EXE" --ics-dump "$T" "$OW\\rust-fails.json" 2026-12-09T00:00:00Z 2027-01-20T00:00:00Z
python - "$OW\\v13-fails.json" "$OW\\rust-fails.json" <<'EOF'
import json, sys
a = json.load(open(sys.argv[1], encoding="utf-8-sig"))["feeds"]; b = json.load(open(sys.argv[2], encoding="utf-8-sig"))["feeds"]
for k in sorted(a): print(f"  {k}: v1.3 {a[k].get('error') or len(a[k]['events'])} / port {b[k].get('error') or str(len(b[k]['events'])) + ' event(s)'}")
EOF
exit $fail
