//! The bar itself: the rc (bar/minbarrc) and the daemon that replaces every
//! plugin script (bar/plugins/*.sh).
//!
//! SketchyBar runs its config as a program; `minbarrc` is this crate's
//! [`rc_main`] behind the one `minbar` executable. It forks the daemon (a
//! descendant of MinBar.app, so it holds the app's Accessibility, Full Disk
//! Access and Bluetooth grants), which registers a Mach port, builds the bar
//! in one message with `mach_helper=<port>` on every item that used to run a
//! script, then handles their events in-process.
//!
//! CONTRACT: [`controls`], [`volume`] and [`workspaces`] are shared with the
//! minbar CLI (`minbar toggle`, `minbar volume`, `minbar workspaces`). Keep
//! these signatures; add, don't rename.

/// The rc: SketchyBar runs it on start and on every `--reload`.
pub fn rc_main(args: &[String]) -> i32 {
    let _ = args;
    todo!("mb-bar: rc")
}

/// The control box (plugins/tray.sh and its controls), shared with the CLI.
pub mod controls {
    /// The `toggle` verb of a control's plugin (`minbar toggle`): turn it off
    /// when on, on when off, then redraw its item on `bar`. `item`: caffeine,
    /// wifi, bluetooth, tailscale, connection. False for an unknown item.
    pub fn toggle(bar: &sbar::Bar, item: &str) -> bool {
        let _ = (bar, item);
        todo!("mb-bar: controls toggle")
    }

    /// The CLI's `state_of`: caffeine, wifi, bluetooth → `on` | `off`;
    /// tailscale → its BackendState, `unknown`, or `not installed`;
    /// volume | mute → `N%` or `muted (N%)`.
    pub fn state(item: &str) -> String {
        let _ = item;
        todo!("mb-bar: controls state")
    }
}

/// plugins/volume.sh, shared with the CLI.
pub mod volume {
    /// Mute or unmute, then redraw (`volume.sh toggle`).
    pub fn toggle_mute(bar: &sbar::Bar) {
        let _ = bar;
        todo!("mb-bar: volume toggle")
    }

    /// `minbar volume N`: set N (0-100), unmute, redraw.
    pub fn set(bar: &sbar::Bar, level: u32) {
        let _ = (bar, level);
        todo!("mb-bar: volume set")
    }
}

/// plugins/workspaces.sh: which workspace each app opens on. Rules come from
/// ~/.config/minbar/workspaces.conf (`Name = id, id -> ws` lines), then
/// ~/.local/state/minbar/workspaces.conf (`minbar workspaces set`); the
/// last rule for an id wins, in the order ids were first seen.
pub mod workspaces {
    use std::path::{Path, PathBuf};

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Rule {
        /// The app's name (the id when the line names none).
        pub name: String,
        pub workspace: String,
        /// A bundle id.
        pub id: String,
    }

    /// `$WS_CONF`, else ~/.config/minbar/workspaces.conf.
    pub fn conf_path() -> PathBuf {
        todo!("mb-bar: workspaces")
    }

    /// `$WS_OVR`, else ~/.local/state/minbar/workspaces.conf.
    pub fn override_path() -> PathBuf {
        todo!("mb-bar: workspaces")
    }

    /// ws_parse: one file's rules, in file order (missing file: none).
    pub fn parse(path: &Path) -> Vec<Rule> {
        let _ = path;
        todo!("mb-bar: workspaces parse")
    }

    /// ws_rules: settings then overrides.
    pub fn rules() -> Vec<Rule> {
        todo!("mb-bar: workspaces rules")
    }

    /// ws_rules with `WS_OVR=/dev/null`: the settings' rules only.
    pub fn rules_without_overrides() -> Vec<Rule> {
        todo!("mb-bar: workspaces rules")
    }

    /// ws_lookup: the workspace for a bundle id (case-insensitive), or `dynamic`.
    pub fn lookup(id: &str) -> String {
        let _ = id;
        todo!("mb-bar: workspaces lookup")
    }

    /// ws_apps: (name, workspace, ids joined with ", ") per app and workspace,
    /// in first-seen order.
    pub fn apps() -> Vec<(String, String, String)> {
        todo!("mb-bar: workspaces apps")
    }

    /// ws_family: the rule name owning `id` and all of that name's ids, else
    /// (`name`, [`id`]).
    pub fn family(id: &str, name: &str) -> (String, Vec<String>) {
        let _ = (id, name);
        todo!("mb-bar: workspaces family")
    }

    /// ws_set: pin `ids` (one app, named `name`) to `workspace` (`dynamic`:
    /// anywhere) in the override file, dropping what matches the settings.
    pub fn set(name: &str, workspace: &str, ids: &[String]) -> std::io::Result<()> {
        let _ = (name, workspace, ids);
        todo!("mb-bar: workspaces set")
    }
}
