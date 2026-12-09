//! clawd in Rust: one pixel Claude Code mascot per session (clawd/src/*.sh).
//!
//! Split like the shell: the rc's part ([`add_widget`], clawd.widget.sh), the
//! daemon's part ([`Clawd`], clawd.plugin.sh with its animation workers, now
//! a thread of the bar daemon instead of `/bin/sh` loops spawning `sketchybar`
//! per frame), the Claude Code hook ([`hook_main`], clawd.hook.sh, which
//! triggers `claude_state` over Mach instead of running `sketchybar`), the
//! herd-size control ([`ctl_main`], clawd.ctl.sh) and the hook wiring in
//! ~/.claude/settings.json ([`hooks`], hooks/install-hooks.sh).
//!
//! The state store (~/.cache/sketchybar-clawd) keeps the shell's files and
//! formats, so a shell hook and this daemon, or this hook and a shell plugin,
//! work together.
//!
//! CONTRACT: used by mb-bar (rc + daemon) and the minbar CLI. Keep these
//! signatures; add, don't rename.

use std::path::Path;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};

pub mod config;
mod ctl;
mod daemon;
pub mod frames;
mod hook;
pub mod procs;
pub mod render;
pub mod store;
mod widget;

pub use config::Config;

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
/// `root` is the install root (clawd/src/frames…).
///
/// Like the widget it also writes the store's `clawd.env` (read by `minbar
/// clawd`), renders recoloured frames it has not cached yet, and stops any
/// animation worker a shell install left running (not under SBAR_RECORD).
pub fn add_widget(
    b: &mut sbar::Batch,
    settings: &mb_conf::Settings,
    theme: &mb_conf::Theme,
    root: &Path,
    helper: &str,
) -> Layout {
    // The theme is the one minbarrc built from the same settings; the config
    // derives the same font from them.
    let _ = theme;
    let mut cfg = Config::for_minbar(settings, root);
    widget::add(b, &mut cfg, helper)
}

/// The daemon's clawd: renders the herd or the hero from the session store
/// and runs the animation on its own thread.
pub struct Clawd {
    tx: Mutex<Sender<daemon::Msg>>,
}

impl Clawd {
    /// Resolves the same settings as [`add_widget`] (the pool included) and
    /// starts the thread, which renders once straight away.
    pub fn start(bar: Arc<sbar::Bar>, settings: &mb_conf::Settings, root: &Path) -> Clawd {
        let mut cfg = Config::for_minbar(settings, root);
        cfg.grow_pool();
        let (tx, rx) = channel();
        let worker = daemon::Worker::new(render::Renderer::new(cfg), bar);
        std::thread::Builder::new()
            .name("clawd".into())
            .spawn(move || worker.run(rx))
            .expect("spawn the clawd thread");
        Clawd { tx: Mutex::new(tx) }
    }

    /// Is this item one of clawd's (`clawd`, `clawd.*`)?
    pub fn handles(&self, item: &str) -> bool {
        item == "clawd" || item.starts_with("clawd.")
    }

    /// An event for one of its items: claude_state, routine, forced,
    /// system_woke… Every one is a redraw. Returns at once: the thread renders
    /// (a burst of events is one render).
    pub fn on_event(&self, ev: &sbar::Event) {
        let _ = ev;
        if let Ok(tx) = self.tx.lock() {
            let _ = tx.send(daemon::Msg::Render);
        }
    }
}

/// Checks and benchmarks: one render then `frames` animation frames, as the
/// daemon would send them, without the thread or the clock (each frame is the
/// next deadline). The first batch is the render with its first frame.
#[doc(hidden)]
pub fn simulate(settings: &mb_conf::Settings, root: &Path, frames: usize) -> Vec<sbar::Batch> {
    let mut cfg = Config::for_minbar(settings, root);
    cfg.grow_pool();
    let mut w = daemon::Worker::new(
        render::Renderer::new(cfg),
        Arc::new(sbar::Bar::named("clawd-simulate")),
    );
    let mut out = vec![w.render_batch()];
    for _ in 0..frames {
        let Some(at) = w.next_deadline() else { break };
        let mut b = sbar::Batch::new();
        w.frames_due(at, &mut b);
        out.push(b);
    }
    out
}

/// The Claude Code hook (clawd.hook.sh): `args` = [state] (start, working,
/// idle, error, notification, agent-start, agent-stop, end), the hook's JSON
/// on stdin. Records the session and triggers `claude_state`. Exit 0 always,
/// as a hook must never block Claude Code.
pub fn hook_main(args: &[String]) -> i32 {
    hook::main(args)
}

/// clawd.ctl.sh: `[N | max N | reset]`, what the bar shows / sets the cap.
pub fn ctl_main(args: &[String]) -> i32 {
    ctl::main(args)
}

/// ~/.claude/settings.json wiring (hooks/install-hooks.sh, `minbar hooks`):
/// `install(command)`, `remove()`, `installed()`.
pub mod hooks;
