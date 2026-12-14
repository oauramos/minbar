<img src="app/icon/minbar.svg" width="112" alt="MinBar's icon: a robot claw holding the word bar">

# MinBar

A native macOS menu bar, in Rust (its bar engine a port of [SketchyBar](https://github.com/FelixKratz/SketchyBar)'s): sober detached boxes
over a transparent bar, the front app's real menus on the left, AeroSpace workspaces in the middle, and
on the right the running VMs, system stats, a mic/camera indicator, volume, a notification bell, quick toggles, battery,
clock and [clawd](clawd/README.md), one pixel Claude Code mascot per session.

![MinBar on a 1440p display, classic layout](docs/bar.png)

**Left**: the front app's own menus, clickable.

![The app menus on the left](docs/bar-left.png)

**Right**: clawd (one per Claude Code session: here three working, two asleep, and twelve idle for over an
hour folded into one), CPU / RAM / DISK / NET, volume, the notification bell (`...` = more than 99 new),
then caffeinate, Tailscale, Bluetooth, Wi-Fi and the wired link, and the clock.

![The right side, classic layout](docs/bar-right.png)

- **App menus**: the frontmost app's native menus, clickable, read through Accessibility.
- **Workspaces**: shown only when [AeroSpace](https://github.com/nikitabobko/AeroSpace) is installed.
- **VMs**: how many virtual machines run (Colima, Lima, Docker Desktop, OrbStack, Podman, and UTM,
  Parallels, VMware, VirtualBox, Tart… counted too). A click lists them (in orange the ones up for
  over 12 hours): open a shell in one, restart, stop, kill or start it; a right click stops, restarts or
  kills them all and says how much memory they take. [More](#vms).
- **Notification bell**: opens Notification Center (which a hidden menu bar otherwise makes unreachable)
  and counts what arrived since you last looked: 1–99, then `...`.
- **Controls**: caffeinate, Tailscale and Proton VPN (when installed), Bluetooth, Wi-Fi, wired link;
  a right click opens a menu under the icon: On, Off, Settings. Nextcloud and LocalSend can join them,
  lit while they run (their own menu bar icons are hidden with the macOS menu bar). `minbar tray`
  picks the icons shown: all of them for a big screen, fewer for a laptop's room.
- **Every item optional**: `minbar hide notifications` takes the bell off the bar, `minbar show
  notifications` puts it back; `minbar items` lists them all.
- **Hides the macOS menu bar for good**, restoring it on full-screen spaces.
- **Two layouts**: `classic` for big screens, `mini` for laptops (stats as bars, slower polling).
- **One font, one weight, one size** for every text, which `minbar font-size` changes.
- **Written in Rust, no dependencies**: the bar draws itself (AppKit, Core Animation, CoreText), one
  daemon answers every item, no script per tick, fonts inside the app ([how it works](#how-it-works)).

### Layouts

`classic` writes the system monitor out (`CPU: 47% | RAM: 81% | …`, above). `mini`, for 13"/14" screens,
draws it as four bars (CPU orange, RAM purple, DISK white, NET gray), with slower polling:

![The right side, mini layout](docs/bar-mini-right.png)

Switch with `MINBAR_VARIANT=mini` in `minbar.conf`, or try it live: `minbar layout variant mini`.

### clawd

One pixel crab per Claude Code session, acting out its state: hammering while it works, asleep when
idle, arms up when it waits on you (the box glows). Details: [clawd/README.md](clawd/README.md).

A right click on any clawd counts the sessions and the memory they take (each with its MCP servers),
and offers:

- **Close idle over a day** (`CLAWD_CLOSE_AFTER` hours) and **Close all idle**: their Claude Code stops,
  then whatever of its processes is left; a session waiting on you is never one. Both ask first: the
  row turns into the question, a second click within three seconds does it. A closed conversation
  stays on disk: `claude --resume <id>` reopens it.
- **Unstick**: a working or error state an interrupted turn left (half an hour with no hook), back to
  idle. No process is touched.
- **Sessions…**: each one, its folder, state, idle time and memory: Go to (its Herdr tab), Copy
  resume command, Close.

The same from a terminal: `minbar clawd sessions`, `minbar clawd close old|idle|<session>`,
`minbar clawd unstick`.

![clawd's states](clawd/assets/states.png)

## Install

```sh
brew install oauramos/minbar/minbar
minbar setup
```

Nothing else: no SketchyBar, no fonts to install (the icon font ships inside MinBar.app and text uses
the system font), no other tools. AeroSpace and Tailscale are picked up when present.

`minbar setup` writes `~/.config/minbar/minbar.conf`, builds `/Applications/MinBar.app`, starts the
bar, assigns the Notification Center shortcut the bell uses (⌃⌥⌘N), offers to hide the macOS menu bar
and to install clawd's Claude Code hooks, then opens the two permission panes. Run it again any time:
every step is idempotent. If SketchyBar runs as a brew service, stop it first
(`brew services stop sketchybar`): the two would draw over each other. MinBar never touches
`~/.config/sketchybar`.

Requires macOS 14.2 or later.

### Permissions, and keeping them

MinBar.app needs **Accessibility** (app menus, the bell's click), **Full Disk Access** (the bell's
count, read from macOS's notification database) and **Bluetooth** (the Bluetooth menu; macOS asks on its
own). `minbar permissions` opens the panes.

macOS ties those grants to the app's code signature. A build is signed ad hoc, so every upgrade would
drop them. Make a code-signing certificate once per Mac and MinBar signs its app
with it, so the grants survive upgrades:

```sh
minbar identity create   # asks for your password once, to trust the certificate
minbar app --restart
```

After `brew upgrade minbar`, run `minbar restart`.

## Use

`minbar doctor` checks the install from inside the running bar (the permissions are the bar's, not your
terminal's):

```
  ✓ daemon running (pid 4301, launchd com.github.oauramos.minbar)
  ✓ MinBar.app current (signed by MinBar Code Signing)
  ✓ Accessibility granted (app menus, the bell's click)
  ✓ Full Disk Access granted (the bell's count)
  ✓ Bluetooth granted (the Bluetooth menu)
  ✓ fonts shipped with the bar
  ✓ workspace pill follows AeroSpace (workspace 1)
  ✓ native menu bar hidden (menubar-alpha running)
  ✓ mic/camera indicator watching (off)
  ✓ clawd hooks in ~/.claude/settings.json
```

```
minbar                            interactive menu
minbar doctor                     daemon, permissions, fonts, AeroSpace, helpers, clawd's hooks
minbar status
minbar reload | restart | hide | show
minbar hide notifications         one item off the bar (`minbar show notifications` puts it back)
minbar items                      every item, shown or not; `minbar items volume off`, `… reset`
minbar toggle caffeine|wifi|bluetooth|tailscale|protonvpn|nextcloud|localsend|mute
minbar tray                       the tray icons, shown or not; `minbar tray nextcloud on`, `… reset`
minbar vms                        the VMs running, and the ones MinBar can start
minbar vms stop colima:default    also restart, kill, start, shell; `all` for every VM MinBar drives
minbar vms show auto              the VM item only while a VM runs (`on`, `off`)
minbar volume 40
minbar font-size 14               every text on the bar, 10 to 16 (also +, -, reset)
minbar layout variant mini        runtime overrides of minbar.conf; `minbar layout reset` undoes them
minbar layout stats off
minbar workspaces                 how many pills, and where each app opens
minbar workspaces count 6
minbar workspaces set Slack 5     its new windows open on 5; `dynamic` undoes it
minbar clawd 6                    clawds shown before +K
minbar clawd sessions             the Claude Code sessions; `minbar clawd close old`, `… unstick`
minbar native-bar show|hide       the macOS menu bar
minbar preview ~/src/minbar       run a checkout's bar live
minbar --query bar                anything starting with - goes to the bar (SketchyBar's commands)
```

## Configure

`~/.config/minbar/minbar.conf`, plain `KEY=value` lines, then `minbar reload`:

| Key | Default | |
|---|---|---|
| `MINBAR_VARIANT` | `classic` | `classic` or `mini` |
| `MINBAR_FONT_SIZE` | `13` | every text on the bar, 10 to 16 points; the icons follow (`minbar font-size` overrides it) |
| `MINBAR_SHOW_STATS` | `1` | the CPU / RAM / DISK box |
| `MINBAR_SHOW_NETWORK` | `1` | NET in it |
| `MINBAR_SHOW_WIFI_NAME` | `0` | the SSID next to the Wi-Fi glyph |
| `MINBAR_WORKSPACES` | `auto` | AeroSpace workspaces when installed; `off` hides them |
| `MINBAR_WORKSPACE_COUNT` | 8 (5 on mini) | workspace pills (`minbar workspaces count` overrides it) |
| `MINBAR_TRAY` | `connection,wifi,bluetooth,tailscale,protonvpn,caffeine` | the tray icons shown, also `nextcloud` and `localsend`; `none` for no box. The bar keeps its own order and skips what is not installed (`minbar tray` overrides it) |
| `MINBAR_CLAWD` | `on` | clawd |
| `MINBAR_HIDE` | (none) | items left off the bar: `menus`, `workspaces`, `clawd`, `stats`, `mic-cam`, `volume`, `vms`, `notifications`, `tray`, `battery`, `clock` (`minbar items` overrides it) |
| `MINBAR_VMS` | `on` | the VM item: `on`, `auto` (only while a VM runs), `off` (`minbar vms show` overrides it) |
| `MINBAR_VMS_STALE` | `12` | hours after which a running VM shows in orange in the VM list (and `minbar doctor` names it); `0`: never |
| `MINBAR_TERMINAL` | `auto` | where a VM's Shell opens: `herdr` (a tab), `ghostty`, `terminal`; `auto`: the first this Mac has |
| `MINBAR_NC_KEY` / `MINBAR_NC_MODS` | `45` / `ctrl,alt,cmd` | the Notification Center shortcut (⌃⌥⌘N); `minbar hotkey set` after a change |
| `MINBAR_HIDE_NATIVE_BAR` | `1` | hide the macOS menu bar (`minbar setup` applies it) |
| `MINBAR_SIGNING_IDENTITY` | `MinBar Code Signing` | the certificate the app is signed with |
| `MINBAR_APP_DIR` | `/Applications` | where MinBar.app goes (`~/Applications` when `/Applications` is not writable) |

`CLAWD_*` lines style clawd (every key: [clawd/README.md](clawd/README.md)). Colours, fonts and spacing
live in `crates/mb-conf/src/theme.rs` (a rebuild applies them).

### AeroSpace

With AeroSpace installed, the workspaces appear by themselves. To light the focused one, add to
`~/.aerospace.toml`:

```toml
exec-on-workspace-change = ['/bin/bash', '-c',
  'minbar --trigger aerospace_workspace_change FOCUSED_WORKSPACE=$AEROSPACE_FOCUSED_WORKSPACE']
```

(`sketchybar --trigger …`, from an older setup, still works if SketchyBar's client is installed: the bar
answers SketchyBar's protocol.)

and match `persistent-workspaces` to `MINBAR_WORKSPACE_COUNT`. Leave about 42 px of top gap
(`gaps.outer.top`) so windows clear the bar.

### App workspaces

An app opens where you are (dynamic) unless it has a workspace of its own. Set it from `minbar` ›
Workspaces, with a right click on a workspace number (the front app), or:

```sh
minbar workspaces set Slack 5
minbar workspaces set Playwright=com.google.Chrome,com.google.chrome.for.testing 8   # several apps, one name
minbar workspaces set Playwright dynamic
minbar workspaces reset
```

New windows move there without taking the focus; open ones stay. The same rules as settings, one per
line in `~/.config/minbar/workspaces.conf`:

```
Playwright = com.google.Chrome, com.google.chrome.for.testing -> 8
com.apple.mail -> 3
```

or `programs.minbar.workspaces.apps` in Nix. `~/.aerospace.toml` is not touched: the bar's daemon follows
AeroSpace's window events, so this needs AeroSpace 0.21 or later. A rule here wins over an
`on-window-detected` one for the same app.

### Tailscale

The toggle runs `tailscale up` / `down`, which needs no sudo once you logged in with
`sudo tailscale up --operator=$USER`.

### Proton VPN, Nextcloud, LocalSend

Proton VPN's On and Off start and stop its VPN configuration (`scutil --nc`), the one System Settings
lists: it connects to the app's last server, and the app need not be open. Connect once from the app
so the configuration exists. Settings opens the app.

Nextcloud and LocalSend are on while they run: On starts the app in the background, Off asks it to quit
as the Dock does, Settings opens its window. RustDesk is left out: it runs a system service that quitting
the app would not stop.

### VMs

The item counts every virtual machine on the Mac, read from its processes: no tool runs to look. Each
VM that Virtualization.framework runs has a process of its own that keeps the VM's disk open, and the
disk's path names the manager and the VM; the others run a VMM MinBar knows by name (`krunkit`,
`qemu-system-*`, Parallels' `prl_vm_app`, `vmware-vmx`, `VBoxHeadless`). OrbStack and Docker Desktop's
Docker VMM have VMMs of their own: the process of their app that holds the VM's disk is the VM.

| Manager | Shell | Stop | Kill (forced) | Start |
|---|---|---|---|---|
| Colima | `colima ssh -p P` | `colima stop -p P` | `colima stop --force -p P` | `colima start -p P` |
| Lima | `limactl shell I` | `limactl stop I` | `limactl stop --force I` | `limactl start I` |
| Docker Desktop | `nsenter` into its VM (context `desktop-linux`) | `docker desktop stop`, or the app quits | its VM and its processes killed | `docker desktop start`, or the app opens |
| OrbStack | `orb` | `orb stop` | its VM killed, then `orb stop` | `orb start` |
| Podman | `podman machine ssh N` | `podman machine stop N` | its VM killed, then `podman machine stop N` | `podman machine start N` |

Restart is the manager's own where it has one (`colima restart`, `docker desktop restart`), else stop
then start. Rancher Desktop, UTM, Tart, Parallels, VMware Fusion, VirtualBox and any other VM are
counted and listed with Open app: Kill all leaves them alone. Stop, Restart and Kill ask first: the row
turns into the question, and a second click within three seconds does it.

Shell opens a Herdr tab when `herdr` is on the bar's PATH (`extraPath` in Nix) and its server runs,
else Ghostty, else Terminal.

## Nix (home-manager)

```nix
inputs.minbar.url = "github:oauramos/minbar";
# …
home-manager.sharedModules = [ inputs.minbar.homeManagerModules.default ];
programs.minbar = {
  enable = true;
  variant = "mini";
  tray = [ "wifi" "bluetooth" "protonvpn" "nextcloud" ];  # the tray icons shown
  hide = [ "notifications" ];  # items left off the bar
  vms.show = "auto";  # the VM item only while a VM runs
  extraPath = [ "/opt/homebrew/bin" ];  # where aerospace / tailscale live
};
```

The module writes `minbar.conf`, declares the launchd agents and runs the setup steps on activation. The
package builds with cargo from `Cargo.lock`; the private SkyLight framework is looked up at run time, so
only the macOS SDK is linked. Grant the permissions and create the certificate once, as above.

## Uninstall

```sh
minbar uninstall
brew uninstall minbar
```

## How it works

MinBar.app is the bar: `minbar-bar` (`crates/mb-render`) keeps SketchyBar's item model, its command
language and its Mach protocol, and its layout arithmetic, ported from its C sources, and draws with
AppKit, Core Animation and CoreText: one window per display, each item a layer holding a bitmap drawn
only when the item changes. It runs `share/minbar/bar/minbarrc` as its config: that forks one daemon,
which registers a Mach port, builds the whole bar in one message and sets that port as the `mach_helper`
of every item, so the items' events (timers, clicks, hovers, `front_app_switched`, `claude_state`…) come
to it instead of starting a script. It reads the system in-process (host statistics, sysctl,
SystemConfiguration, IOKit, CoreAudio, CoreWLAN, IOBluetooth, Accessibility), answers over the same Mach
channel, and does the work that may block (an app slow to answer Accessibility, `aerospace`,
`networksetup`) on threads of its own. As a child of MinBar.app it holds the app's permissions. It also
watches the microphone and camera, moves pinned apps' windows, and animates clawd; menubar-alpha is the
one agent left. The bar and the daemon stay two processes: `minbar preview` runs another checkout's rc
in the same bar, and either can restart without the other.

What that saves, measured on a Mac mini M4 with the classic layout and clawd on ([bench/](bench/README.md)):
first the shell bar (0.2.2) against the Rust daemon, both drawn by SketchyBar; then SketchyBar against
the native bar, both run by the Rust daemon.

| | Shell + SketchyBar | Rust + SketchyBar | Rust + native bar |
|---|---|---|---|
| CPU, left alone | 29.6% of a core | 6.4% | 1.2% |
| Power (kernel estimate) | 337 mW | 20 mW | 4 mW |
| Processes started | 6,631 a minute | 18 a minute | 22 a minute |
| Wakeups | 123/s | 12/s | 12/s |
| Memory | 53 MB | 57 MB* | 53 MB* |
| A clawd event (every Claude Code hook) | 869 ms, 697 processes | 23.8 ms | 5.8 ms |
| A workspace switch | 174 ms, 113 processes | 4.5 ms | 3.9 ms |

\* with the shell install's two idle agents (7 MB) still loaded. The two right-hand columns come from
the same session (26 sessions in clawd, 3 working); the shell column from an earlier one (26 sessions,
5 working), so compare it as an order of magnitude. Other per-event costs, the hook and `minbar reload`:
[bench/README.md](bench/README.md).

## Build from source

```sh
nix develop          # or any Rust toolchain (1.82+) with Apple's clang
cargo xtask          # target/release/{minbar,minbar-bar,minbarrc,minbar-clawd-hook}, the Simple Icons font into fonts/
target/release/minbar help
cargo xtask check    # cargo fmt --check, clippy -D warnings, the tests
minbar preview .     # run this checkout's bar live (minbar preview off goes back)
cargo xtask privacy  # personal data in any file git would commit
cargo xtask help     # install, fonts, font-subset, icon, clawd-frames, readme-assets…
```

Everything is Rust and Nix: `cargo xtask` (`crates/mb-tools`) is the build, the install Homebrew and Nix
run (`cargo xtask install PREFIX=…`), and the maintenance tasks that were shell and Python scripts.

The workspace, `crates/`:

| Crate | What it is | Was |
|---|---|---|
| `mb-render` | `minbar-bar`, the bar: SketchyBar's item model, commands and layout ported to Rust, drawn with AppKit, Core Animation and CoreText | SketchyBar (C, Objective-C) |
| `sbar` | the bar's Mach protocol (SketchyBar's): commands to the bar, events from it (`mach_helper`) | the `sketchybar` client, run per command |
| `mb-conf` | settings, theme, paths | `bar/config.sh`, `bar/theme.sh` |
| `mb-bar` | `minbarrc` and the daemon behind every item | `bar/minbarrc`, `bar/plugins/*.sh` |
| `mb-sys` | CPU, RAM, disk, network, battery, Wi-Fi, Bluetooth, volume… read in-process | `vm_stat`, `iostat`, `netstat`, `pmset`, `networksetup`, `blueutil`, `osascript`… |
| `mb-native` | Accessibility menus, the mic/camera watcher, menubar-alpha | `helpers/*` (C, Objective-C) |
| `mb-clawd` | clawd: widget, renderer, animation, the Claude Code hook | `clawd/src/*.sh`, `clawd/tools/gen-clawd.py` |
| `minbar` | the CLI (its prompts drawn by itself), and `menus` / `mic-cam` / `menubar-alpha` by the name it runs under | `bin/minbar`, `cli/*.sh`, gum |
| `mb-bench` | `minbar-bench`, what the bar costs the machine ([bench/](bench/README.md)) | |
| `mb-tools` | `cargo xtask`: build, install, checks, and the maintenance tasks (privacy check, font subset, app icon, clawd's sprite and README pictures, verify/'s runner) | `Makefile`, `scripts/*.sh`, `scripts/glyphs.jq`, `clawd/tools/*.py`, `verify/*/run.sh` |

`verify/` holds the [rust-anything](https://github.com/erkamyaman/rust-anything) cases recorded from the
shell CLI, which the Rust one replays, and how each script `cargo xtask` replaced was checked against it
(`verify/README.md`).

## Credits

MinBar's bar (`crates/mb-render`) ports [SketchyBar](https://github.com/FelixKratz/SketchyBar) by Felix
Kratz: its item model, commands, layout and drawing, rewritten in Rust (GPL-3.0, as SketchyBar).
`menus` is a Rust port of `helpers/menus` from [Felix Kratz's dotfiles](https://github.com/FelixKratz/dotfiles);
`menubar-alpha` makes the same SkyLight call as [yabai](https://github.com/koekeishiya/yabai)'s
`menubar_opacity`. Licenses and the rest: [NOTICE.md](NOTICE.md). MinBar is GPL-3.0; clawd keeps its
MIT license.
