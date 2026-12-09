#!/bin/bash
# Compare the shell CLI (bin/minbar) with the Rust one, verb by verb: stdout,
# stderr, exit code, the commands sent to the bar and the files left in HOME.
#
#   crates/minbar/tests/compare.sh [path/to/rust/minbar]
#
# Safe on a Mac whose MinBar is running: each case runs in a fresh temp HOME,
# `launchctl` is a stub that knows no agent (so no verb sees a running bar and
# none reloads it), the shell's `sketchybar` is a stub that only records its
# arguments, and the Rust side records instead of sending (SBAR_RECORD). Only
# read-only tools are real (security find-identity, codesign -dvv, aerospace
# list-apps). Never added here: app and setup (they `rm -rf` any other
# MinBar.app, the real one in /Applications included), hotkey, uninstall and
# permissions (`defaults` and `open` ignore HOME). Exit status: the number of
# cases that differ.
#
# Deviations on purpose are mapped before comparing (EXPECTED below): the
# usage's last line (bar/config.sh is no longer installed), and the agents (the
# bar's daemon hosts the mic/camera watcher, so no mic-cam agent is written).
set -u
ROOT=$(cd "$(dirname "$0")/../../.." && pwd)
RUST=${1:-$ROOT/target/debug/minbar}
[ -x "$RUST" ] || { echo "no Rust build at $RUST (cargo build -p minbar)" >&2; exit 2; }
WORK=$(mktemp -d "${TMPDIR:-/tmp}/minbar-compare.XXXXXX")
trap 'rm -rf "$WORK"' EXIT
SHIM="$WORK/shim"
mkdir -p "$SHIM"
printf '#!/bin/sh\nexit 1\n' >"$SHIM/launchctl"
printf '#!/bin/sh\nfor a; do printf "%%s " "$a"; done >>"$SB_LOG"; echo >>"$SB_LOG"\n' >"$SHIM/sketchybar"
chmod +x "$SHIM"/*
H="$WORK/home"

# run_side <shell|rust> <case commands…>: each command a quoted argument string.
run_side() {
  local side=$1 cmd i=0
  shift
  rm -rf "$H"
  mkdir -p "$H"
  : >"$WORK/sb.$side"
  for cmd in "$@"; do
    i=$((i + 1))
    # shellcheck disable=SC2086  # a command is its words
    if [ "$side" = shell ]; then
      env -i HOME="$H" USER="$USER" TMPDIR="$WORK/tmp.$side/" PATH="$SHIM:/usr/bin:/bin:/usr/sbin:/sbin:/opt/homebrew/bin" \
        MINBAR_CONF="$H/.config/minbar/minbar.conf" SB_LOG="$WORK/sb.$side" \
        bash "$ROOT/bin/minbar" $cmd </dev/null >"$WORK/out.$side.$i" 2>"$WORK/err.$side.$i"
    else
      env -i HOME="$H" USER="$USER" TMPDIR="$WORK/tmp.$side/" PATH="$SHIM:/usr/bin:/bin:/usr/sbin:/sbin:/opt/homebrew/bin" \
        MINBAR_CONF="$H/.config/minbar/minbar.conf" SBAR_RECORD="$WORK/sb.rust.json" \
        MINBAR_ROOT="$ROOT" MINBAR_LIBEXEC="$ROOT/build/bin" \
        "$RUST" $cmd </dev/null >"$WORK/out.$side.$i" 2>"$WORK/err.$side.$i"
    fi
    echo "$?" >"$WORK/rc.$side.$i"
  done
  if [ "$side" = rust ] && [ -f "$WORK/sb.rust.json" ]; then
    jq -r 'map(. + " ") | add' "$WORK/sb.rust.json" >"$WORK/sb.rust"
    rm -f "$WORK/sb.rust.json"
  fi
  # The files the case left, with their contents (a shell install's mic-cam
  # agent left out: the Rust one writes none).
  (cd "$H" && find . -type f ! -name 'com.github.oauramos.minbar.mic-cam.plist' | sort |
    while read -r f; do echo "== $f"; cat "$f"; done) >"$WORK/files.$side"
}

EXPECTED='s|^Settings: ~/.config/minbar/minbar.conf (every key: share/minbar/bar/config.sh)\.$|Settings: ~/.config/minbar/minbar.conf (every key, commented: the one `minbar setup` writes).|'
fail=0 n=0
# check <name> <command>…
check() {
  local name=$1 i diffs=""
  shift
  n=$((n + 1))
  run_side shell "$@"
  run_side rust "$@"
  for i in $(seq 1 $#); do
    for k in out err rc; do
      sed -e "s|$H|\$HOME|g" -e "$EXPECTED" "$WORK/$k.shell.$i" >"$WORK/a"
      sed "s|$H|\$HOME|g" "$WORK/$k.rust.$i" >"$WORK/b"
      cmp -s "$WORK/a" "$WORK/b" || diffs="$diffs $k#$i"
      if [ -n "${VERBOSE:-}" ] && ! cmp -s "$WORK/a" "$WORK/b"; then diff "$WORK/a" "$WORK/b"; fi
    done
  done
  cmp -s "$WORK/files.shell" "$WORK/files.rust" || diffs="$diffs files"
  touch "$WORK/sb.shell" "$WORK/sb.rust"
  cmp -s "$WORK/sb.shell" "$WORK/sb.rust" || diffs="$diffs bar"
  if [ -z "$diffs" ]; then
    printf 'same  %s\n' "$name"
  else
    fail=$((fail + 1))
    printf 'DIFF  %s:%s\n' "$name" "$diffs"
    if [ -n "${VERBOSE:-}" ]; then diff "$WORK/files.shell" "$WORK/files.rust"; fi
  fi
}

check "help" "help"
check "--help" "--help"
check "-h" "-h"
check "version" "version"
check "--version" "--version"
check "no verb, not a terminal" ""
check "unknown verb" "frobnicate"
check "layout" "layout"
check "layout variant mini" "layout variant mini" "layout"
check "layout variant toggle twice" "layout variant toggle" "layout variant toggle" "layout"
check "layout variant classic (default, dropped)" "layout variant classic"
check "layout stats off, net toggle, wifi on" "layout stats off" "layout net toggle" "layout wifi-name on" "layout"
check "layout synonyms" "layout network 0" "layout ssid 1" "layout wifi toggle"
check "layout bad key" "layout colour on"
check "layout bad value" "layout stats maybe"
check "layout variant bad" "layout variant huge"
check "layout reset" "layout variant mini" "layout reset" "layout"
check "font-size show" "font-size"
check "font-size 15, +, -, reset" "font-size 15" "font-size +" "font-size down" "fontsize reset"
check "font-size out of range" "font-size 17" "font-size 9" "font-size abc"
check "font-size + at 16" "font-size 16" "font-size up"
check "toggle without arg" "toggle"
check "toggle unknown" "toggle radio"
check "volume bad" "volume 101" "volume abc" "volume" "vol -1"
check "workspaces count" "workspaces count 5" "layout" "workspaces count reset" "layout"
check "workspaces count bad" "workspaces count 0" "workspaces count 21" "workspaces count 05" "workspaces count"
check "workspaces count survives layout reset" "workspaces count 3" "layout reset" "layout"
check "workspaces bad verb" "workspaces sideways"
check "workspaces set without args" "workspaces set" "workspaces set Safari" "workspaces set Safari 'bad ws'"
check "identity status" "identity status" "identity"
check "identity bad" "identity frob"
check "hooks status (none)" "hooks status"
check "hooks bad" "hooks frob"
check "agents bad" "agents frob"
check "hotkey bad" "hotkey frob"
check "app bad flag" "app --frob"
check "setup bad flag" "setup --frob"
check "native-bar not installed" "native-bar" "native-bar hide" "menubar show"
check "preview bad" "preview sideways"
check "preview off without one" "preview off"
check "need a running bar" "reload" "hide" "show" "inspect" "query cpu"
check "restart without agent" "restart"
check "status without a bar" "status"
check "doctor without a bar" "doctor"
check "passthrough" "--query bar" "--set cpu label=x"
check "font without the font built" "font"
check "workspaces set Name=… malformed" "workspaces set =com.a.b 3" "workspaces set Name= 3" "workspaces set Name=, 3"
check "agents install (launchctl refuses)" "agents install"
check "agents remove (nothing installed)" "agents remove"

echo "$((n - fail))/$n cases the same"
exit "$fail"
