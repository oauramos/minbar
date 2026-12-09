# verify/

Black-box checks that the Rust MinBar behaves as the shell one did, with
[rust-anything](https://github.com/erkamyaman/rust-anything)'s app mode: `app record` runs the original
on every case and saves what it printed, exited with and wrote; `app replay --build` runs another build
on the same cases and fails on any difference.

rust-anything does not port shell scripts, so it did not write this Rust; it judges it. Each case runs
in a fresh copy of `home/`, which is `$HOME` (relative, so outputs name the same paths on every run):
nothing reaches your settings, your agents or the running bar.

## cli/

77 cases of the `minbar` CLI: every verb that does not change the system (help, version, layout,
font-size, workspaces count and rules, the error paths, the agents and hooks status, the passthrough…),
with the files each one leaves in `$HOME` and the commands it sends to the bar.

- `run.sh shell|rust ARGS…` runs one side. `launchctl` is a stub that knows no agent (no verb sees a
  running bar, none reloads it). The bar is a recording: the shell's `sketchybar` is a stub writing one
  JSON array per command into `home/bar.log`, the Rust side writes the same through `SBAR_RECORD`.
- One normalizer: the usage's last line, which no longer points at `bar/config.sh` (not installed any
  more). Left out on purpose: `setup`, `app`, `uninstall`, `hotkey` and `permissions` (they touch
  `/Applications`, `defaults` or System Settings whatever `$HOME` is), and `font` (it copies a 1.4 MB
  font into the case).

```sh
cargo build -p minbar
rust-anything app replay verify/cli --build "./run.sh rust"            # 77/77
# re-record from the shell CLI (a checkout of main):
SHELL_MINBAR=~/src/minbar-main/bin/minbar rust-anything app record verify/cli \
  --inputs verify/cli/cases.jsonl --fresh home --no-traps --timeout 20 --name minbar \
  --normalize 'settings-line=Settings: ~/\.config/minbar/minbar\.conf \(.*\)\.' -- ./run.sh shell
```

## hook/

24 cases of clawd's Claude Code hook (`libexec/minbar/clawd-hook <state>`, the hook's JSON on stdin):
every state, the notification types, subagents starting and stopping, compaction, unsafe ids, bad JSON,
a registry entry. Compared: the session store the hook leaves (`home/.cache/sketchybar-clawd`). One
normalizer: the owner line (the pid and start time of the Claude Code process above the hook, which
differ per session). Both sides trigger `claude_state` on the running bar (the shell hook finds the real
`sketchybar` whatever PATH says): that only makes it redraw.

```sh
cargo build -p mb-clawd --bin minbar-clawd-hook
rust-anything app replay verify/hook --build "./run.sh rust"           # 24/24
SHELL_HOOK=~/src/minbar-main/clawd/src/clawd.hook.sh rust-anything app record verify/hook \
  --inputs verify/hook/cases.jsonl --fresh home --no-traps --timeout 20 --name clawd-hook \
  --normalize 'owner=[0-9]+ [A-Z][a-z]{2}_[A-Z][a-z]{2}_+[0-9]+_[0-9:]+_[0-9]{4}_?' -- ./run.sh shell
```

## What is checked elsewhere

| Part | How | Result |
|---|---|---|
| The rc (`bar/minbarrc` → `mb-bar`) | the shell rc under a recording `sketchybar` vs the Rust batch, command by command (`script=`/`click_script=` mapped to `mach_helper` + `mouse.clicked`), 7 configurations | identical |
| The daemon | `crates/mb-bar/examples/e2e.rs`: the real `minbarrc` against a fake bar (`sbar::BarServer`), events posted as SketchyBar posts them | every plugin's output |
| System readings (`mb-sys`) | each read against the tool the plugin ran (`vm_stat`, `df`, `netstat`, `route`, `networksetup`, `pmset`, `blueutil`, `osascript`, `sqlite3`, `pgrep`…) | same values |
| Helpers (`mb-native`) | `menus -l`, `mic-cam`, `mic-cam --watch` side by side with the C builds; 10,000-call leak checks | same output, no leak |
| clawd (`mb-clawd`) | 30 hook events (store trees and triggers), 8 widget configurations, 16 session stores rendered frame by frame, 26 `ctl` commands, 14 `settings.json` merges | identical |
