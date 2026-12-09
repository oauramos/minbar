#!/bin/bash
# Read-only checks against the running bar: the shell CLI and the Rust one
# must print the same for `inspect <item>` and `--query <item>` (the bar's
# JSON, jq-formatted), and fail the same on an unknown item. Nothing here
# changes the bar.
#
#   crates/minbar/tests/compare-live.sh [path/to/rust/minbar] [item…]
set -u
ROOT=$(cd "$(dirname "$0")/../../.." && pwd)
RUST=${1:-$ROOT/target/debug/minbar}
shift || true
ITEMS=("$@")
[ ${#ITEMS[@]} -gt 0 ] || ITEMS=(bar clock cpu volume notifications space.1 clawd_box no-such-item)
WORK=$(mktemp -d "${TMPDIR:-/tmp}/minbar-live.XXXXXX")
trap 'rm -rf "$WORK"' EXIT
fail=0
for item in "${ITEMS[@]}"; do
  for verb in inspect --query; do
    bash "$ROOT/bin/minbar" "$verb" "$item" >"$WORK/a" 2>&1 </dev/null
    echo "rc=$?" >>"$WORK/a"
    "$RUST" "$verb" "$item" >"$WORK/b" 2>&1 </dev/null
    echo "rc=$?" >>"$WORK/b"
    if cmp -s "$WORK/a" "$WORK/b"; then
      echo "same  $verb $item"
    else
      fail=$((fail + 1))
      echo "DIFF  $verb $item"
      diff "$WORK/a" "$WORK/b" | head -6
    fi
  done
done
exit "$fail"
