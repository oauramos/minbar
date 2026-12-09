//! clawd in Rust: one pixel Claude Code mascot per session (clawd/src/*.sh).
//!
//! Split like the shell: the rc's part ([`add_widget`], clawd.widget.sh), the
//! daemon's part ([`Clawd`], clawd.plugin.sh with its animation workers, now
//! threads of the bar daemon instead of `/bin/sh` loops spawning `sketchybar`
//! per frame), the Claude Code hook ([`hook_main`], clawd.hook.sh, which
//! triggers `claude_state` over Mach instead of running `sketchybar`), the
//! herd-size control ([`ctl_main`], clawd.ctl.sh) and the hook wiring in
//! ~/.claude/settings.json ([`hooks`], hooks/install-hooks.sh).
//!
//! CONTRACT: used by mb-bar (rc + daemon) and the minbar CLI. Keep these
//! signatures; add, don't rename.

use std::path::Path;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Hero,
    Herd,
}

/// What the rc needs back from the widget (clawd.widget.sh's CLAWD_MODE and
/// `_box_members`): minbarrc rebuilds `clawd_box` with a right cap in herd mode.
#[derive(Clone, Debug)]
pub struct Layout {
    pub mode: Mode,
    pub box_members: Vec<String>,
}

/// The rc's clawd block (minbarrc's defaults for CLAWD_*, then
/// clawd.widget.sh): adds clawd's event, items and `clawd_box` bracket to `b`.
/// Every item that ran clawd.plugin.sh gets `mach_helper=<helper>` instead
/// (the daemon receives its events and calls [`Clawd::on_event`]).
/// `root` is the install root (clawd/frames, clawd/assets…).
pub fn add_widget(
    b: &mut sbar::Batch,
    settings: &mb_conf::Settings,
    theme: &mb_conf::Theme,
    root: &Path,
    helper: &str,
) -> Layout {
    let _ = (b, settings, theme, root, helper);
    todo!("mb-clawd: widget")
}

/// The daemon's clawd: renders the herd or the hero from the session store
/// and runs the animation on its own thread(s).
pub struct Clawd {
    _p: (),
}

impl Clawd {
    pub fn start(bar: Arc<sbar::Bar>, settings: &mb_conf::Settings, root: &Path) -> Clawd {
        let _ = (bar, settings, root);
        todo!("mb-clawd: start")
    }

    /// Is this item one of clawd's (`clawd`, `clawd.*`)?
    pub fn handles(&self, item: &str) -> bool {
        item == "clawd" || item.starts_with("clawd.")
    }

    /// An event for one of its items: claude_state, routine, forced,
    /// system_woke, mouse.clicked… Must return quickly (the daemon's loop).
    pub fn on_event(&self, ev: &sbar::Event) {
        let _ = ev;
        todo!("mb-clawd: on_event")
    }
}

/// The Claude Code hook (clawd.hook.sh): `args` = [state] (start, working,
/// idle, error, notification, agent-start, agent-stop, end), the hook's JSON
/// on stdin. Records the session and triggers `claude_state`. Exit 0 always,
/// as a hook must never block Claude Code.
pub fn hook_main(args: &[String]) -> i32 {
    let _ = args;
    todo!("mb-clawd: hook")
}

/// clawd.ctl.sh: `[N | max N | reset]`, what the bar shows / sets the cap.
pub fn ctl_main(args: &[String]) -> i32 {
    let _ = args;
    todo!("mb-clawd: ctl")
}

/// ~/.claude/settings.json wiring (hooks/install-hooks.sh, `minbar hooks`).
pub mod hooks {
    /// Install clawd's hooks, each running `command` + " <state>"; idempotent.
    pub fn install(command: &str) -> std::io::Result<()> {
        let _ = command;
        todo!("mb-clawd: hooks install")
    }

    /// Remove every hook entry clawd installed; idempotent.
    pub fn remove() -> std::io::Result<()> {
        todo!("mb-clawd: hooks remove")
    }

    /// Are clawd's hooks installed (all events wired)?
    pub fn installed() -> bool {
        todo!("mb-clawd: hooks installed")
    }
}
