# Notices

MinBar is free software under the GNU General Public License v3.0 (see [LICENSE](LICENSE)).
It is a menu bar written in Rust: the bar itself, a daemon, a set of helpers and an installer. It is not affiliated with
SketchyBar's author, with Apple or with Anthropic.

## Third-party work

| Part | Origin | License |
|---|---|---|
| `crates/mb-render/` (`minbar-bar`, the bar) | a Rust port of [FelixKratz/SketchyBar](https://github.com/FelixKratz/SketchyBar) 2.23 by Felix Kratz: the item model, the command language and its Mach protocol, the layout (`bar.c`, `bar_item.c`, `text.c`, `background.c`, `image.c`, `group.c`, `popup.c`, `message.c`, `animation.c`) and the CoreGraphics/CoreText drawing; the windows are new (AppKit and Core Animation instead of SkyLight windows) | GPL-3.0 |
| `MinBar.app` | built on your Mac by `minbar setup`: `minbar-bar`, an Info.plist, this LICENSE and NOTICE, and the fonts below | GPL-3.0 |
| `crates/mb-native/src/menus.rs` | a Rust port of `helpers/menus/menus.c` from [FelixKratz/dotfiles](https://github.com/FelixKratz/dotfiles), modified (the `-k` key-press option) | GPL-3.0 |
| `crates/mb-native/src/menubar_alpha.rs` | original; makes the same private SkyLight call as yabai's `menubar_opacity` ([koekeishiya/yabai](https://github.com/koekeishiya/yabai), MIT), no yabai code copied | GPL-3.0 |
| the rest of `crates/` | original | GPL-3.0 |
| `clawd/`, `crates/mb-clawd/` | formerly [sketchybar-clawd](https://github.com/oauramos/sketchybar-clawd), merged with its history | MIT ([clawd/LICENSE](clawd/LICENSE)) |
| Simple Icons font (downloaded at build) | [simpleicons.org](https://simpleicons.org) | CC0-1.0; the logos stay trademarks of their owners |
| `fonts/HackNerdFont-MinBar.ttf` | a subset of Hack Nerd Font (Nerd Fonts 3.5.1, Hack 3.003): ASCII, Latin-1 and the Material Design icons the bar draws (`cargo xtask font-subset`) | SIL OFL 1.1 (Nerd Fonts), MIT (Hack, with Bitstream Vera portions), Apache-2.0 (Material Design Icons): [fonts/LICENSE-HackNerdFont.md](fonts/LICENSE-HackNerdFont.md) |
| SF Pro | not shipped: the bar's text is the system font, which is SF Pro | Apple's |

Claude and Claude Code are trademarks of Anthropic. clawd is a fan-made pixel character for the bar.
