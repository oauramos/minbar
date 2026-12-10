//! Apps the tray can switch (Nextcloud, LocalSend): one is on while its
//! main executable runs. With the macOS menu bar hidden their own menu bar
//! icons are out of sight, so the bar shows whether they run instead.

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use objc2::rc::autoreleasepool;
use objc2_app_kit::{NSRunningApplication, NSWorkspace};
use objc2_foundation::NSString;

/// Where Launch Services has the app with this bundle id.
pub fn path(bundle_id: &str) -> Option<PathBuf> {
    autoreleasepool(|_| {
        let url = NSWorkspace::sharedWorkspace()
            .URLForApplicationWithBundleIdentifier(&NSString::from_str(bundle_id))?;
        Some(PathBuf::from(url.path()?.to_string()))
    })
}

pub fn installed(bundle_id: &str) -> bool {
    path(bundle_id).is_some()
}

/// The pids running the app's main executables (Contents/MacOS), not its
/// extensions (a Finder sync extension runs on its own).
pub fn pids(bundle_id: &str) -> Vec<i32> {
    let Some(app) = path(bundle_id) else {
        return Vec::new();
    };
    let dir = app.join("Contents/MacOS");
    crate::procs::all_pids()
        .into_iter()
        .filter(|&pid| crate::procs::exe_of(pid).is_some_and(|p| p.parent() == Some(dir.as_path())))
        .collect()
}

pub fn running(bundle_id: &str) -> bool {
    !pids(bundle_id).is_empty()
}

/// `open -g -b <id>`: start it without bringing it to the front, and wait
/// up to five seconds for it to run.
pub fn launch(bundle_id: &str) -> bool {
    if !open(&["-g", "-b", bundle_id]) {
        return false;
    }
    wait_for(Duration::from_secs(5), || running(bundle_id))
}

/// Ask it to quit, as the Dock's Quit does (it may ask to save first), and
/// wait up to five seconds for it to go.
pub fn quit(bundle_id: &str) -> bool {
    for pid in pids(bundle_id) {
        autoreleasepool(|_| {
            if let Some(app) = NSRunningApplication::runningApplicationWithProcessIdentifier(pid) {
                app.terminate();
            }
        });
    }
    wait_for(Duration::from_secs(5), || !running(bundle_id))
}

/// `open -b <id>`: launch it or bring its window up (Nextcloud shows its
/// settings, a running Proton VPN its main window).
pub fn show(bundle_id: &str) -> bool {
    open(&["-b", bundle_id])
}

fn open(args: &[&str]) -> bool {
    Command::new("/usr/bin/open")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn wait_for(limit: Duration, done: impl Fn() -> bool) -> bool {
    let until = Instant::now() + limit;
    loop {
        if done() {
            return true;
        }
        if Instant::now() >= until {
            return false;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_app_is_neither_installed_nor_running() {
        assert!(!installed("invalid.minbar.no-such-app"));
        assert!(pids("invalid.minbar.no-such-app").is_empty());
    }

    #[test]
    fn finds_a_system_app() {
        let p = path("com.apple.finder").expect("Finder");
        assert!(p.ends_with("Finder.app"), "{}", p.display());
        assert!(running("com.apple.finder"));
    }
}
