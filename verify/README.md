# verify/

Black-box checks that the Rust MinBar behaves as the shell one did, with
[rust-anything](https://github.com/erkamyaman/rust-anything)'s app mode: `app record` runs the original
on every case and saves what it printed, exited with and wrote; `app replay --build` runs another build
on the same cases and fails on any difference.

rust-anything does not port shell scripts, so it did not write this Rust; it judges it. Each case runs
in a fresh copy of `home/`, which is `$HOME` (relative, so outputs name the same paths on every run):
nothing reaches your settings, your agents or the running bar.

## cli/

88 cases of the `minbar` CLI: every verb that does not change the system (help, version, layout,
font-size, workspaces count and rules, the error paths, the agents and hooks status, the passthrough…),
with the files each one leaves in `$HOME` and the commands it sends to the bar.

- `xtask verify-run cli shell|rust ARGS…` runs one side (`crates/mb-tools/src/verify.rs`; it was
  `run.sh`). `launchctl` is a stub that knows no agent (no verb sees a running bar, none reloads it).
  The bar is a recording: the shell's `sketchybar` is a stub writing one JSON array per command into
  `home/bar.log`, the Rust side writes the same through `SBAR_RECORD`. Both stubs are the xtask
  executable itself, linked as `target/verify-stubs/{sketchybar,launchctl}`.
- One normalizer: the usage's last line, which no longer points at `bar/config.sh` (not installed any
  more). Left out on purpose: `setup`, `app`, `uninstall`, `hotkey` and `permissions` (they touch
  `/Applications`, `defaults` or System Settings whatever `$HOME` is), and `font` (it copies a 1.4 MB
  font into the case).

On `native-bar` the cases were recorded again from the Rust CLI after 73 of the 77 still matched the
shell recording: the other 4 are the usage text, changed on purpose (the bar is no longer SketchyBar, and
`minbar font` is gone with the fonts it installed). On `minbar tray` they were recorded again for the same
reason (the usage and `toggle`'s list name the new icons), with two cases of its own: `tray`'s error
paths. The list itself is left out: it says which apps this Mac has. On `minbar items` and `minbar vms`
they were recorded again from the Rust CLI once more (the usage names the new verbs), with six cases of
their own: the error paths of `items`, `hide <item>` and `vms`. Their lists are left out too: they say
what this Mac has and runs. `minbar clawd sessions | close` brought three more: the list of a store with no
session, and `close`'s errors.

```sh
cargo build -p minbar -p mb-tools
rust-anything app replay verify/cli --build "../../target/debug/xtask verify-run cli rust"   # 88/88
# re-record from the shell CLI (a checkout of v0.2.2):
SHELL_MINBAR=~/src/minbar-0.2.2/bin/minbar rust-anything app record verify/cli \
  --inputs verify/cli/cases.jsonl --fresh home --no-traps --timeout 20 --name minbar \
  --normalize 'settings-line=Settings: ~/\.config/minbar/minbar\.conf \(.*\)\.' \
  -- ../../target/debug/xtask verify-run cli shell
```

## hook/

24 cases of clawd's Claude Code hook (`libexec/minbar/clawd-hook <state>`, the hook's JSON on stdin):
every state, the notification types, subagents starting and stopping, compaction, unsafe ids, bad JSON,
a registry entry. Compared: the session store the hook leaves (`home/.cache/sketchybar-clawd`). One
normalizer: the owner line (the pid and start time of the Claude Code process above the hook, which
differ per session). Both sides trigger `claude_state` on the running bar (the shell hook finds the real
`sketchybar` whatever PATH says): that only makes it redraw.

```sh
cargo build -p mb-clawd --bin minbar-clawd-hook -p mb-tools
rust-anything app replay verify/hook --build "../../target/debug/xtask verify-run hook rust" # 24/24
SHELL_HOOK=~/src/minbar-0.2.2/clawd/src/clawd.hook.sh rust-anything app record verify/hook \
  --inputs verify/hook/cases.jsonl --fresh home --no-traps --timeout 20 --name clawd-hook \
  --normalize 'owner=[0-9]+ [A-Z][a-z]{2}_[A-Z][a-z]{2}_+[0-9]+_[0-9:]+_[0-9]{4}_?' \
  -- ../../target/debug/xtask verify-run hook shell
```

## The scripts `cargo xtask` replaced

0.3.0 still had a Makefile, four shell scripts and two Python tools; `crates/mb-tools` replaced them, and
each was checked against the original at v0.3.0 (a checkout of the tag), on the same inputs:

| Original | Now | How | Result |
|---|---|---|---|
| `verify/*/run.sh` and its stubs (one in Python) | `xtask verify-run` | the cases above replayed through it, Rust side and shell side (0.2.2's CLI and hook) | cli 77/77, hook 24/24; shell side: hook 24/24, cli 71/77, the six being the help text and the version, changed since 0.2.2 |
| `clawd/tools/gen-clawd.py` | `xtask clawd-frames` | rust-anything, 15 cases: every option, `=` and abbreviated forms, one pose, odd sizes, eight-digit and `#` colours | 15/15: the same PNGs, byte for byte, and the same output |
| `scripts/privacy-check.sh` | `xtask privacy` | rust-anything, 18 made-up repositories: every pattern, private patterns from the file and from `MINBAR_PRIVACY_PATTERNS`, binary, ignored, CRLF and single files, `\<word\>` | 18/18 |
| `Makefile`: `install` | `xtask install` | rust-anything, 3 cases (Homebrew and Nix layouts, `EXTRA_PATH`, two installs over each other), both on the same tree; and a manifest of each tree (types, modes, links, hashes) | 3/3; the trees are the same but for `share/minbar/clawd/src/clawd.hook.sh`, a link to `libexec/minbar/clawd-hook` now (a script before) |
| `Makefile`: `fonts` | `xtask fonts` | from nothing: the download, `shasum -c`, the unpacking, the glyph table | the same output and the same two files |
| `scripts/hack-subset.sh` | `xtask font-subset` | both on the same Hack Nerd Font Regular | the same font, byte for byte, and the committed one; the same output |
| `scripts/icon.sh` | `xtask icon` | both with the same `rsvg-convert` | the same `.icns`, byte for byte, and the committed one |
| `clawd/tools/gen-readme-assets.py` | `xtask readme-assets` | pixel by pixel, with Pillow's drawing ported (its rounded rectangle and ellipse, alpha compositing, text blending); then with text drawing turned off on both sides | without text: `clawd.png`, `states.png` and all 18 GIF frames identical (before Pillow's 64-colour quantisation; Rust keeps every colour); the frame count and delays identical; with text: only glyph edges differ (FreeType hints them to the pixel grid, ab_glyph does not) |

## What is checked elsewhere

| Part | How | Result |
|---|---|---|
| The bar (`mb-render` against SketchyBar 2.23) | both bars as test instances (their own bar names, so the running bar is untouched) fed the same command stream: the full layout, then the real Rust daemon driving each (same settings and clawd state, copied); every item's `--query` bounding rect compared, and screen captures of both | the 50 drawn items on the same pixels; captures differ by at most 3 levels per channel inside the boxes |
| The bar's events | `--mb-pointer` (a test hook: a pointer event at a point, without moving the cursor) on the test bar run by the real daemon: right click on Wi-Fi, into its menu, out of the bar | the menu opens with its three rows, stays while the pointer is in it, closes 400 ms after it leaves |
| The rc (`bar/minbarrc` → `mb-bar`) | the shell rc under a recording `sketchybar` vs the Rust batch, command by command (`script=`/`click_script=` mapped to `mach_helper` + `mouse.clicked`), 7 configurations | identical |
| The daemon | `crates/mb-bar/examples/e2e.rs`: the real `minbarrc` against a fake bar (`sbar::BarServer`), events posted as SketchyBar posts them | every plugin's output |
| System readings (`mb-sys`) | each read against the tool the plugin ran (`vm_stat`, `df`, `netstat`, `route`, `networksetup`, `pmset`, `blueutil`, `osascript`, `sqlite3`, `pgrep`…) | same values |
| Helpers (`mb-native`) | `menus -l`, `mic-cam`, `mic-cam --watch` side by side with the C builds; 10,000-call leak checks | same output, no leak |
| clawd (`mb-clawd`) | 30 hook events (store trees and triggers), 8 widget configurations, 16 session stores rendered frame by frame, 26 `ctl` commands, 14 `settings.json` merges | identical |
