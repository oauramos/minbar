//! The rc: SketchyBar runs it (as `sh -c <config>`) on start and on every
//! `--reload`. It forks the daemon and returns.
//!
//! The daemon is a descendant of MinBar.app, so macOS holds the app
//! responsible for it and its Accessibility, Full Disk Access and Bluetooth
//! grants apply, as they did to the plugin scripts. It inherits two things
//! from SketchyBar's fork_exec that it must undo: SIGCHLD ignored (every
//! wait for a child would fail with ECHILD) and a 60 s alarm (fork clears it
//! for the child; the parent clears its own).
//!
//! The bar runs the rc without waiting for it, so reloads close together run
//! rcs side by side. Daemons start one at a time all the same: an rc takes
//! the bar's lock before it stops the previous daemon, and its daemon lets it
//! go once it has built the bar. So every reload replaces the one before, in
//! order, and the last one's settings are the ones shown.

use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use mb_conf::{Settings, Theme};
use sbar::{Bar, Batch, EventServer};

use crate::daemon::{Daemon, Msg};
use crate::layout::{self, Env, Freqs};

/// An invisible item the daemon adds last and looks for every 10 s. Its
/// label is the pid of the daemon the bar was built by: a daemon that finds
/// another's there was replaced.
pub(crate) const SENTINEL: &str = "minbar.daemon";

/// The bootstrap name of the daemon `pid` of a bar: items send it their
/// events. One name per daemon: a reload's daemon never waits for, or fails
/// on, a name the previous one (or whatever launchd still holds of it) has
/// (bootstrap_register answered NOT_PRIVILEGED to a fixed name after quick
/// reloads and after the bar restarted under a daemon that outlived it).
pub fn helper_name(bar: &str, pid: i32) -> String {
    format!("com.github.oauramos.minbar.{bar}.{pid}")
}

/// Where the daemon of a bar writes its pid (`minbar status` reads it).
pub fn pid_file(bar: &str) -> PathBuf {
    mb_conf::tmp_dir().join(format!("minbar.{bar}.daemon.pid"))
}

fn alive(pid: i32) -> bool {
    // SAFETY: signal 0 only checks the pid.
    unsafe { libc::kill(pid, 0) == 0 }
}

/// Daemons start one at a time (see the module's doc): the bar's lock, held
/// by an rc and then by its daemon until the bar is built. A daemon stuck
/// starting is waited for ten seconds, then gone around.
fn take_lock(bar: &str) -> Option<std::fs::File> {
    let path = mb_conf::tmp_dir().join(format!("minbar.{bar}.daemon.lock"));
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .ok()?;
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        // SAFETY: flock(2) on a descriptor we own.
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
            return Some(file);
        }
        if Instant::now() >= until {
            return None;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A reload does not stop a daemon still running: the last load wins. Stop
/// the previous one (if the pid file names a live minbarrc, not a reused pid)
/// and say whether there was one.
fn stop_previous(bar: &str) -> bool {
    let Ok(text) = std::fs::read_to_string(pid_file(bar)) else {
        return false;
    };
    let Ok(pid) = text.trim().parse::<i32>() else {
        return false;
    };
    // SAFETY: getpid has no preconditions.
    if pid <= 1 || pid == unsafe { libc::getpid() } || !alive(pid) {
        return false;
    }
    let ours = mb_sys::procs::exe_of(pid)
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .is_some_and(|n| n == "minbarrc");
    if !ours {
        return false;
    }
    // SAFETY: kill(2) on the pid we just checked.
    unsafe { libc::kill(pid, libc::SIGTERM) };
    let until = Instant::now() + Duration::from_secs(2);
    while alive(pid) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(20));
    }
    if alive(pid) {
        // SAFETY: as above.
        unsafe { libc::kill(pid, libc::SIGKILL) };
        std::thread::sleep(Duration::from_millis(50));
    }
    true
}

/// What a shell MinBar left running: clawd's animation loops (detached
/// `/bin/sh` loops that would keep drawing frames over this daemon's).
fn stop_shell_leftovers() {
    let Ok(out) = Command::new("/usr/bin/pgrep")
        .args(["-f", "clawd\\.plugin\\.sh __clawd_"])
        .stderr(Stdio::null())
        .output()
    else {
        return;
    };
    for pid in String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| l.trim().parse::<i32>().ok())
    {
        // SAFETY: kill(2) by exact pid, as listed.
        unsafe { libc::kill(pid, libc::SIGTERM) };
    }
}

pub fn rc_main(_args: &[String]) -> i32 {
    // SAFETY: resetting signal dispositions and the alarm before any thread exists.
    unsafe {
        libc::signal(libc::SIGCHLD, libc::SIG_DFL);
        libc::alarm(0);
    }
    let bar_name = sbar::default_bar_name();
    let lock = take_lock(&bar_name);
    let replaced = stop_previous(&bar_name);
    // SAFETY: single-threaded here; the child only continues in Rust code.
    match unsafe { libc::fork() } {
        -1 => {
            eprintln!("minbarrc: fork failed");
            1
        }
        0 => {
            // SAFETY: setsid in the fresh child; detaches from SketchyBar's
            // session so a signal to its process group spares the daemon.
            unsafe { libc::setsid() };
            daemon_main(&bar_name, replaced, lock);
            0
        }
        // The daemon's pid at once, not once it has registered: a reload
        // right behind this one must find it to stop it.
        child => {
            let _ = std::fs::write(pid_file(&bar_name), format!("{child}\n"));
            // The daemon's copy of the descriptor keeps the lock.
            drop(lock);
            0
        }
    }
}

fn register(name: &str) -> Option<EventServer> {
    // The previous daemon's port can take a moment to die after it does.
    let until = Instant::now() + Duration::from_secs(3);
    loop {
        match EventServer::register(name) {
            Ok(s) => return Some(s),
            Err(e) if Instant::now() >= until => {
                eprintln!("minbarrc: cannot register {name}: {e}");
                return None;
            }
            Err(_) => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

/// The checks the rc made with `command -v` and `pmset`.
fn probe_env<'a>(
    settings: &'a Settings,
    theme: &'a Theme,
    root: &'a Path,
    helper: &'a str,
) -> Env<'a> {
    Env {
        settings,
        theme,
        root,
        helper,
        has_aerospace: mb_sys::procs::has_command("aerospace"),
        has_battery: mb_sys::power::has_internal_battery(),
        tray: layout::tray_icons(settings, root, |c| c.installed()),
    }
}

fn daemon_main(bar_name: &str, replaced: bool, lock: Option<std::fs::File>) {
    // SAFETY: getpid has no preconditions.
    let me = unsafe { libc::getpid() };
    let helper = helper_name(bar_name, me);
    let Some(server) = register(&helper) else {
        std::process::exit(1)
    };
    let _ = std::fs::write(pid_file(bar_name), format!("{me}\n"));
    // What reaches beyond this bar (another bar's processes, every window)
    // is for MinBar's own bar only, not for a test bar under another name.
    let main_bar = bar_name == "sketchybar" && std::env::var("MINBAR_E2E").as_deref() != Ok("1");
    if main_bar {
        stop_shell_leftovers();
    }

    let settings = Settings::load();
    let theme = Theme::new(settings.font_size);
    let root = mb_conf::minbar_root();
    let bar = Arc::new(Bar::named(bar_name));

    let settings_workspaces_on = settings.workspaces != "off";
    let env = probe_env(&settings, &theme, &root, &helper);
    let freqs = Freqs::for_settings(&settings);
    let (layout_batch, _clawd_layout) = layout::build(&env, &freqs);
    // Pinned apps' windows follow the workspace pills: off with them.
    let watch_windows = env.has_aerospace && main_bar && settings_workspaces_on;
    let mut first = Batch::new();
    if replaced {
        // The previous daemon may have added items after the reload cleared
        // the bar (a menu row): start clean.
        first.remove("/.*/");
    }
    first.extend(&layout_batch);
    // The daemon's sentinel: a reload to another config, or a new SketchyBar,
    // starts from an empty bar, and its absence tells the daemon to go; a
    // newer daemon's pid in it, too.
    first.add_item(SENTINEL, "left").set(
        SENTINEL,
        [
            "drawing=off".to_string(),
            "updates=off".to_string(),
            format!("label={me}"),
        ],
    );

    let (mut daemon, rx) = Daemon::new(bar.clone(), settings, theme, helper);
    if daemon.settings.clawd {
        daemon.clawd = Some(mb_clawd::Clawd::start(bar.clone(), &daemon.settings, &root));
    }
    let _ = bar.request_timeout(&first.args, 5000);
    // The bar is built: the next reload may replace this daemon.
    drop(lock);

    // Events: the receive thread only forwards them.
    let tx = daemon.sender();
    std::thread::Builder::new()
        .name("events".into())
        .spawn(move || {
            while let Some(ev) = server.recv() {
                if tx.send(Msg::Event(ev)).is_err() {
                    break;
                }
            }
        })
        .expect("event thread");

    // A feature MINBAR_HIDE leaves out has no items to draw on.
    if daemon.settings.shown("mic-cam") {
        daemon.watch_mic_cam();
    }
    if watch_windows {
        std::thread::Builder::new()
            .name("workspaces".into())
            .spawn(crate::workspaces::watch)
            .expect("workspaces thread");
    }
    daemon.run(rx);
}
