#!/bin/sh
# clawd's Claude Code hook under test: `run.sh shell|rust STATE`, the hook's
# JSON on stdin, run by rust-anything in a fresh copy of home/ per case. The
# session store, the Claude Code session registry and HOME are that copy, so
# the case's written files are the store as the hook left it. Both sides
# trigger claude_state on the running bar (the shell hook finds the real
# sketchybar whatever PATH says); that only makes the bar redraw.
impl=$1
shift
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
export HOME="$PWD/home" XDG_CACHE_HOME="$PWD/home/.cache" CLAUDE_CONFIG_DIR="$PWD/home/.claude"
mkdir -p home
case $impl in
  # Not on this branch: clawd/src/clawd.hook.sh of a checkout of main.
  shell) exec /bin/sh "${SHELL_HOOK:?SHELL_HOOK=<main checkout>/clawd/src/clawd.hook.sh}" "$@" ;;
  rust) exec "${RUST_HOOK:-$repo/target/debug/minbar-clawd-hook}" "$@" ;;
  *) echo "run.sh shell|rust STATE" >&2; exit 64 ;;
esac
