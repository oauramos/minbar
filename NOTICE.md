# Notices

MinBar is free software under the GNU General Public License v3.0 (see [LICENSE](LICENSE)).
It is a configuration, a daemon, a set of helpers and an installer for SketchyBar, written in Rust; it is not affiliated with
SketchyBar's author, with Apple or with Anthropic.

## Third-party work

| Part | Origin | License |
|---|---|---|
| SketchyBar (runtime dependency) | [FelixKratz/SketchyBar](https://github.com/FelixKratz/SketchyBar), Felix Kratz | GPL-3.0 |
| `MinBar.app` | built on your Mac by `minbar setup`: the unmodified `sketchybar` binary you installed, plus an Info.plist and SketchyBar's `LICENSE.md` | GPL-3.0 |
| `crates/mb-native/src/menus.rs` | a Rust port of `helpers/menus/menus.c` from [FelixKratz/dotfiles](https://github.com/FelixKratz/dotfiles), modified (the `-k` key-press option) | GPL-3.0 |
| `crates/mb-native/src/menubar_alpha.rs` | original; makes the same private SkyLight call as yabai's `menubar_opacity` ([koekeishiya/yabai](https://github.com/koekeishiya/yabai), MIT), no yabai code copied | GPL-3.0 |
| the rest of `crates/` | original | GPL-3.0 |
| `clawd/`, `crates/mb-clawd/` | formerly [sketchybar-clawd](https://github.com/oauramos/sketchybar-clawd), merged with its history | MIT ([clawd/LICENSE](clawd/LICENSE)) |
| Simple Icons font (downloaded at build) | [simpleicons.org](https://simpleicons.org) | CC0-1.0; the logos stay trademarks of their owners |
| Hack Nerd Font, SF Pro | not shipped; installed by you (Homebrew casks) | their own licenses |

Claude and Claude Code are trademarks of Anthropic. clawd is a fan-made pixel character for the bar.
