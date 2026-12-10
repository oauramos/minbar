//! The one-item plugins: clock.sh, battery.sh, notifications.sh, probe.sh.

use std::time::Duration;

use mb_conf::theme::{FG, GREEN, RED};
use sbar::Event;

use crate::daemon::Daemon;

/// notifications.sh's state: the Cocoa time of the last look.
fn seen_file() -> std::path::PathBuf {
    mb_conf::state_dir().join("notifications.seen")
}

fn mark_seen() {
    let _ = std::fs::create_dir_all(mb_conf::state_dir());
    let _ = std::fs::write(
        seen_file(),
        format!("{}\n", mb_sys::notifications::cocoa_now()),
    );
}

/// Notifications delivered since the last look; marks now as the last look
/// the first time. A file that is not a number counts from now.
fn unseen() -> u64 {
    if !seen_file().exists() {
        mark_seen();
    }
    let text = std::fs::read_to_string(seen_file()).unwrap_or_default();
    let text = text.trim_end_matches('\n');
    let seen = if !text.is_empty() && text.bytes().all(|c| c.is_ascii_digit()) {
        text.parse()
            .unwrap_or_else(|_| mb_sys::notifications::cocoa_now())
    } else {
        mb_sys::notifications::cocoa_now()
    };
    mb_sys::notifications::count_since(seen).unwrap_or(0)
}

impl Daemon {
    pub(crate) fn on_clock(&mut self) {
        let now = mb_sys::clock::format_now("%a %d %b  %H:%M");
        self.set("clock", [format!("label={now}")]);
    }

    /// One fixed glyph and the percentage; the colour tells the state:
    /// on AC green, 20% or less red.
    pub(crate) fn on_battery(&mut self) {
        let Some(b) = mb_sys::power::battery() else {
            return;
        };
        let color = if b.on_ac {
            GREEN
        } else if b.percent <= 20 {
            RED
        } else {
            FG
        };
        self.set(
            "battery",
            [
                format!("icon.color={color}"),
                format!("label={}%", b.percent),
            ],
        );
    }

    /// The bell. A click marks everything seen, hides the count and types the
    /// Notification Center shortcut (a hidden menu bar leaves no other way in).
    /// Otherwise: the count since the last click, 1-99, then "...".
    pub(crate) fn on_notifications(&mut self, ev: &Event) {
        if ev.sender() == "mouse.clicked" {
            mark_seen();
            self.set("notifications", ["label.drawing=off"]);
            let key = self.settings.nc_key.parse::<u16>().unwrap_or(45);
            let mods = self.settings.nc_mods.clone();
            self.spawn(move || mb_native::menus::post_key(key, &mods), |_, _| {});
            return;
        }
        self.spawn(unseen, |d, n| match n {
            0 => d.set("notifications", ["label.drawing=off"]),
            1..=99 => d.set(
                "notifications",
                ["label.drawing=on".to_string(), format!("label={n}")],
            ),
            _ => d.set("notifications", ["label.drawing=on", "label=..."]),
        });
    }

    /// `minbar doctor` asks, through the minbar_probe event, whether the
    /// grants are in force for the daemon (whose grants are MinBar.app's).
    /// The answer goes to ~/.local/state/minbar/probe.
    pub(crate) fn on_probe(&mut self, ev: &Event) {
        if ev.sender() != "minbar_probe" {
            return;
        }
        self.spawn(
            || {
                let yn = |b: bool| if b { "yes" } else { "no" };
                // macOS's Accessibility prompt is shown here only: doctor asked.
                let ax = mb_native::ax::trusted(true);
                let fda = mb_sys::notifications::readable();
                // A Bluetooth call can wait on a TCC prompt: three seconds at most.
                let (tx, rx) = std::sync::mpsc::channel();
                std::thread::spawn(move || {
                    let _ = tx.send(mb_sys::bluetooth::power().is_some());
                });
                let bt = rx.recv_timeout(Duration::from_secs(3)).unwrap_or(false);
                let text = format!(
                    "accessibility={}\nfull_disk_access={}\nbluetooth={}\nat={}\n",
                    yn(ax),
                    yn(fda),
                    yn(bt),
                    mb_sys::clock::unix_now()
                );
                let out = mb_conf::state_dir().join("probe");
                let tmp = mb_conf::state_dir().join("probe.tmp");
                let _ = std::fs::create_dir_all(mb_conf::state_dir());
                if std::fs::write(&tmp, text).is_ok() {
                    let _ = std::fs::rename(&tmp, &out);
                }
            },
            |_, _| {},
        );
    }
}
