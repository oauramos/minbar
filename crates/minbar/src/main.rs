//! minbar — MinBar's one executable (bin/minbar and cli/main.sh).
//!
//! It answers to several names: launchd runs it as `menubar-alpha`, the links
//! in libexec/minbar keep the helpers' old names (`menus`, `mic-cam`) working,
//! and `sketchybar-clawd` is clawd's own control. Under any other name it is
//! the CLI: the verbs below. The rc SketchyBar runs is a binary of its own
//! (mb-bar's `minbarrc`: SketchyBar resolves a linked config to its target, so
//! a link to this one would run as `minbar`); the name still works here.

mod common;
mod install;
mod prompt;
mod sessions;
mod tui;
mod vms;
mod workspaces;

use common::{die, Exit, R};

const USAGE: &str = "\
minbar — a macOS menu bar. `minbar --…` goes to the bar (SketchyBar's commands).

Install
  minbar setup [--yes] [--no-hooks]   settings, app, agents, shortcut, hooks, permissions
  minbar uninstall [--yes]            undo setup (the formula stays: brew uninstall minbar)
  minbar app [--force]                (re)build and sign MinBar.app (/Applications)
  minbar identity [status|create]     the code-signing certificate that keeps permissions
  minbar permissions                  open the two System Settings panes MinBar needs
  minbar hooks [install|remove|status]  clawd's Claude Code hooks
  minbar hotkey [set|remove]          the Notification Center shortcut the bell types
  minbar agents [install|remove]      the launchd agents

The running bar
  minbar                              interactive menu
  minbar status | doctor
  minbar reload | restart | hide | show
  minbar hide|show <item>             leave one item off the bar, or put it back
  minbar items [<item> on|off|toggle | reset]  what the bar shows (no argument: the list)
  minbar toggle <caffeine|wifi|bluetooth|tailscale|protonvpn|nextcloud|localsend|mute>
  minbar tray [<icon> on|off|toggle | reset]   which icons the tray shows (no argument: the list)
  minbar vms [stop|restart|kill|start|shell <vm|all>]   the VMs running (Colima, Lima, Docker, OrbStack, Podman…)
  minbar vms show <on|auto|off>       the VM item: always, only while a VM runs, never
  minbar volume <0-100>
  minbar font-size [10-16 | + | - | reset]   every text on the bar, and its icons
  minbar layout [variant <classic|mini|toggle> | <stats|net|wifi-name> <on|off|toggle> | reset]
  minbar workspaces                   how many pills, and where each app opens
  minbar workspaces count <1-20|reset>          pills on the bar
  minbar workspaces set <app> <workspace|dynamic>   app: a name, a bundle id, or Name=id,id
  minbar workspaces reset             back to the settings
  minbar clawd [N|reset]              clawds shown before +K
  minbar clawd sessions               the Claude Code sessions: folder, state, idle time, memory
  minbar clawd close <old|idle|session>   close sessions (`claude --resume` reopens one)
  minbar clawd unstick                a working or error state left by an interrupted turn, back to idle
  minbar native-bar [show|hide]       the macOS menu bar (menubar-alpha)
  minbar preview [on [dir] | off]     run a checkout's bar live
  minbar inspect [item]               one item's properties
  minbar version

Settings: ~/.config/minbar/minbar.conf (every key, commented: the one `minbar setup` writes).
";

fn usage() {
    print!("{USAGE}");
}

fn main() {
    let argv: Vec<String> = std::env::args().collect();
    let name = argv
        .first()
        .map(|a| a.rsplit('/').next().unwrap_or(a).to_string())
        .unwrap_or_default();
    let rest = argv.get(1..).unwrap_or_default();
    // The helpers' `cli` take the whole argv (their usage prints argv[0]);
    // menubar-alpha runs its app on this, the main, thread.
    let code = match name.as_str() {
        "minbarrc" => mb_bar::rc_main(rest),
        "menus" => mb_native::menus::cli(&argv),
        "mic-cam" => mb_native::miccam::cli(&argv),
        "menubar-alpha" => mb_native::menubar_alpha::cli(&argv),
        "sketchybar-clawd" => mb_clawd::ctl_main(rest),
        _ => cli(rest),
    };
    std::process::exit(code);
}

/// `minbar <helper> args…` as the helper would see it: argv[0] is its name.
fn helper_argv(name: &str, rest: &[String]) -> Vec<String> {
    std::iter::once(name.to_string())
        .chain(rest.iter().cloned())
        .collect()
}

/// The verbs. The hidden ones (`rc`, `clawd-hook`, `menus`, `mic-cam`,
/// `menubar-alpha`) are the runtime's, dispatched before anything is resolved:
/// Claude Code waits on `clawd-hook`.
fn cli(args: &[String]) -> i32 {
    let verb = args.first().map(String::as_str).unwrap_or("");
    let rest = args.get(1..).unwrap_or_default();
    match verb {
        "rc" => return mb_bar::rc_main(rest),
        "clawd-hook" => return mb_clawd::hook_main(rest),
        "menus" => return mb_native::menus::cli(&helper_argv("menus", rest)),
        "mic-cam" => return mb_native::miccam::cli(&helper_argv("mic-cam", rest)),
        "menubar-alpha" => {
            return mb_native::menubar_alpha::cli(&helper_argv("menubar-alpha", rest))
        }
        _ => {}
    }
    common::export_path();
    match verbs(verb, rest) {
        Ok(()) => 0,
        Err(Exit(code)) => code,
    }
}

fn verbs(verb: &str, rest: &[String]) -> R {
    let r: Vec<&str> = rest.iter().map(String::as_str).collect();
    let arg = |i: usize| r.get(i).copied().unwrap_or("");
    match verb {
        "" => {
            if common::interactive() {
                tui::menu()
            } else {
                usage();
                Err(Exit(64))
            }
        }
        "setup" => install::do_setup(&r),
        "uninstall" => install::do_uninstall(&r),
        "app" => install::do_app(&r),
        "identity" => install::do_identity(arg(0)),
        "permissions" => install::do_permissions(),
        "hooks" => install::do_hooks(arg(0)),
        "hotkey" => install::do_hotkey(arg(0)),
        "agents" => install::do_agents(arg(0)),
        "status" => tui::do_status(),
        "doctor" => tui::do_doctor(),
        "reload" => tui::do_reload(),
        "restart" => tui::do_restart(),
        "hide" => tui::do_hide(true, arg(0)),
        "show" => tui::do_hide(false, arg(0)),
        "toggle" => tui::do_toggle(arg(0)),
        "volume" | "vol" => tui::do_volume(arg(0)),
        "layout" => tui::do_layout(&r),
        "tray" => tui::do_tray(&r),
        "items" | "item" => tui::do_items(&r),
        "vms" | "vm" => vms::do_vms(&r),
        "font-size" | "fontsize" => {
            let mut a = vec!["font-size"];
            a.extend(&r);
            tui::do_layout(&a)
        }
        "workspace" | "workspaces" | "ws" => workspaces::do_workspaces(&r),
        "clawd" => tui::do_clawd(rest),
        "native-bar" | "menubar" => tui::do_native_bar(arg(0)),
        "preview" => tui::do_preview(&r),
        "inspect" | "query" => tui::do_inspect(arg(0)),
        "version" | "--version" => {
            println!("minbar {}", common::VERSION);
            Ok(())
        }
        "-h" | "--help" | "help" => {
            usage();
            Ok(())
        }
        v if v.starts_with('-') => passthrough(verb, rest),
        v => die!("unknown verb '{v}' (minbar help)"),
    }
}

/// `minbar --…`: a message to the bar, over Mach, as the `sketchybar` client
/// sent it. Starting a bar (`-c`) and its version go to the bar binary.
fn passthrough(verb: &str, rest: &[String]) -> R {
    if matches!(verb, "-v" | "-c" | "--config") {
        let bin = common::bar_bin()?;
        let err = std::os::unix::process::CommandExt::exec(
            std::process::Command::new(bin).arg(verb).args(rest),
        );
        die!("minbar-bar: {err}");
    }
    let mut args = vec![verb];
    args.extend(rest.iter().map(String::as_str));
    let text = common::sb(&args)?;
    print!("{text}");
    Ok(())
}
