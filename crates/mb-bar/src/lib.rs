//! The bar itself: the rc (bar/minbarrc) and the daemon that replaces every
//! plugin script (bar/plugins/*.sh).
//!
//! SketchyBar runs its config as a program; the `minbarrc` executable is
//! [`rc_main`]. It forks the daemon (a descendant of MinBar.app, so it holds
//! the app's Accessibility, Full Disk Access and Bluetooth grants), which
//! registers a Mach port, builds the bar in one message with
//! `mach_helper=<port>` on every item that used to run a script, then handles
//! their events in-process: no shell, no tool spawned on a polling path.
//!
//! [`controls`], [`volume`] and [`workspaces`] are shared with the minbar CLI
//! (`minbar toggle`, `minbar volume`, `minbar workspaces`).

/// `vec![…]` of `String`s from `&str`, `String` and `&String` alike: a
/// property list, as the shell's arrays were.
macro_rules! props {
    ($($e:expr),* $(,)?) => { vec![$(String::from($e)),*] };
}

mod clawd_menu;
mod daemon;
mod layout;
mod menus;
mod miccam;
mod misc;
mod popup;
mod rc;
/// Claude Code sessions as clawd sees them: listed, closed, unstuck (shared with `minbar clawd`).
pub mod sessions;
mod spaces;
mod stats;
/// The VM item; `open_shell` is shared with the CLI (`minbar vms shell`).
pub mod vms;

pub mod workspaces;

pub use layout::{build, tray_icons, Env, Freqs, TrayIcon};
pub use rc::{helper_name, pid_file, rc_main};

/// The control box (plugins/tray.sh and its controls), shared with the CLI.
pub mod controls;
/// plugins/volume.sh, shared with the CLI.
pub mod volume;
