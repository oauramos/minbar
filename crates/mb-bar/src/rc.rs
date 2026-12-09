//! The rc: SketchyBar runs it (as `sh -c <config>`) on start and on every
//! `--reload`. It forks the daemon and returns.
//!
//! The daemon is a descendant of MinBar.app, so macOS holds the app
//! responsible for it and its Accessibility, Full Disk Access and Bluetooth
//! grants apply, as they did to the plugin scripts. It inherits two things
//! from SketchyBar's fork_exec that it must undo: SIGCHLD ignored (every
//! wait for a child would fail with ECHILD) and a 60 s alarm (fork clears it
//! for the child; the parent clears its own).

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use mb_conf::{Settings, Theme};
use sbar::{Bar, Batch, EventServer};

use crate::daemon::{Daemon, Msg};
use crate::layout::{self, Env, Freqs};

/// An invisible item the daemon adds last and looks for every 10 s.
pub(crate) const SENTINEL: &str = "minbar.daemon";

/// The daemon's bootstrap name for a bar: items send it their events.
pub fn helper_name(bar: &str) -> String {
    format!("com.github.oauramos.minbar.{bar}")
}

/// Where the daemon of a bar writes its pid (`minbar status` reads it).
pub fn pid_file(bar: &str) -> PathBuf {
    mb_conf::tmp_dir().join(format!("minbar.{bar}.daemon.pid"))
}

/// The path of `pid`'s executable.
fn exe_of(pid: i32) -> Option<PathBuf> {
    let mut buf = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: buf is as large as proc_pidpath may write.
    let n = unsafe { libc::proc_pidpath(pid, buf.as_mut_ptr().cast(), buf.len() as u32) };
    if n <= 0 {
        return None;
    }
    buf.truncate(n as usize);
    Some(PathBuf::from(String::from_utf8_lossy(&buf).into_owned()))
}

fn alive(pid: i32) -> bool {
    // SAFETY: signal 0 only checks the pid.
    unsafe { libc::kill(pid, 0) == 0 }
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
    let ours = exe_of(pid)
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
            daemon_main(&bar_name, replaced);
            0
        }
        _ => 0,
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
    let has_tailscale = mb_sys::procs::has_command("tailscale");
    Env {
        settings,
        theme,
        root,
        helper,
        has_aerospace: mb_sys::procs::has_command("aerospace"),
        has_battery: mb_sys::power::has_internal_battery(),
        has_tailscale,
        tailscale_glyph: if has_tailscale {
            mb_conf::si_glyph(root, "tailscale").unwrap_or_default()
        } else {
            String::new()
        },
    }
}

fn daemon_main(bar_name: &str, replaced: bool) {
    let helper = helper_name(bar_name);
    let Some(server) = register(&helper) else {
        std::process::exit(1)
    };
    // SAFETY: getpid has no preconditions.
    let _ = std::fs::write(
        pid_file(bar_name),
        format!("{}\n", unsafe { libc::getpid() }),
    );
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
    // starts from an empty bar, and its absence tells the daemon to go.
    first
        .add_item(SENTINEL, "left")
        .set(SENTINEL, ["drawing=off", "updates=off"]);

    let (mut daemon, rx) = Daemon::new(bar.clone(), settings, theme, helper);
    if daemon.settings.clawd {
        daemon.clawd = Some(mb_clawd::Clawd::start(bar.clone(), &daemon.settings, &root));
    }
    let _ = bar.request_timeout(&first.args, 5000);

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

    daemon.watch_mic_cam();
    if watch_windows {
        std::thread::Builder::new()
            .name("workspaces".into())
            .spawn(crate::workspaces::watch)
            .expect("workspaces thread");
    }
    daemon.run(rx);
}
