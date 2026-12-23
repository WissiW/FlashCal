#!/usr/bin/env bash
# Edit loop: the unit tests of both architectures in parallel, on the `fastest` profile (opt-level
# 1, no LTO, 16 codegen units, incremental): about 10 s from a one-line edit to both results,
# instead of about 50 s per architecture with the shipped profile. Same tests and features as the
# proof (`proof`); the shipped codegen is tested by scripts/prove_all.sh --full.
# Each architecture has its own target folder (target/fast/<arch>), so the two builds never wait
# on each other's cargo lock. prove_all.sh runs this first and stops when it is red.
# usage: scripts/fast_test.sh [test name filter]      (RUST_ENV = toolchain env script, optional)
set -u
cd "$(dirname "$0")/.." || exit 2
if [ -n "${RUST_ENV:-}" ]; then source "$RUST_ENV"; fi
command -v cargo >/dev/null || { echo "fast_test: cargo is not on PATH (source your toolchain env or set RUST_ENV)" >&2; exit 2; }
# the same path remaps as every other build here, so the fastest builds stay cached
source scripts/release_flags.sh || exit 2
T0=$SECONDS
O=target/fast; mkdir -p "$O" || exit 2
for a in arm64:aarch64-pc-windows-gnullvm x64:x86_64-pc-windows-gnullvm; do
  arch=${a%%:*}
  ( CARGO_TARGET_DIR="$O/$arch" cargo test --profile fastest --features proof --target "${a#*:}" "$@" > "$O/$arch.log" 2>&1
    echo $? > "$O/$arch.rc" ) &
done
wait
fail=0
for arch in arm64 x64; do
  rc=$(cat "$O/$arch.rc" 2>/dev/null || echo 1)
  res=$(grep -E '^test result' "$O/$arch.log" | tail -1)
  if [ "$rc" = 0 ] && [ -n "$res" ]; then
    echo "$arch: $res"
  else
    fail=1
    echo "$arch: FAILED (rc $rc, log $O/$arch.log)"
    # the failing tests by name, then the compiler errors when it did not build
    grep -E '^    [A-Za-z0-9_:]+$|^test .* FAILED$|panicked at' "$O/$arch.log" | head -20
    grep -q '^test result' "$O/$arch.log" || grep -E '^error' -A 6 "$O/$arch.log" | head -30
  fi
done
echo "fast tests: $([ $fail = 0 ] && echo PASS || echo FAILED) in $((SECONDS - T0)) s"
exit $fail
