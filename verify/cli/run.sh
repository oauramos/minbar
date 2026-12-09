#!/bin/sh
# The CLI under test, hermetic: `run.sh shell|rust ARGS…`, run by rust-anything
# in a fresh copy of home/ per case. HOME is that copy (relative, so outputs
# name the same paths on every run); launchctl knows no agent, so no verb sees
# a running bar or reloads it; the bar is never reached: the shell's
# `sketchybar` is a stub and the Rust side records (SBAR_RECORD), both into
# bar.log, one JSON array per command line.
impl=$1
shift
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
export HOME=home TMPDIR="$PWD/tmp/" MINBAR_CONF=home/.config/minbar/minbar.conf SBAR_RECORD="$PWD/home/bar.log"
export PATH="$here/stubs:/usr/bin:/bin:/usr/sbin:/sbin:/opt/homebrew/bin"
mkdir -p home tmp
case $impl in
  # The shell CLI is not on this branch: SHELL_MINBAR is bin/minbar of a
  # checkout of main (only `app record` needs it; replay runs the Rust one).
  shell) exec /bin/bash "${SHELL_MINBAR:?SHELL_MINBAR=<main checkout>/bin/minbar}" "$@" ;;
  rust) exec env MINBAR_ROOT="$repo" "${RUST_MINBAR:-$repo/target/debug/minbar}" "$@" ;;
  *) echo "run.sh shell|rust ARGS…" >&2; exit 64 ;;
esac
