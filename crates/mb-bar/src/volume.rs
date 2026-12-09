//! plugins/volume.sh (and dblclick.sh): the level in its own box. Scroll
//! changes it by 5 a notch, a click mutes, a double click opens Sound
//! settings. Read and set through CoreAudio instead of osascript.

use std::time::{Duration, Instant};

use sbar::{Bar, Batch, Event};

use crate::daemon::Daemon;

/// dblclick.sh's window: a second click within it is a double click.
const DOUBLE_CLICK: Duration = Duration::from_millis(350);

/// The glyph by level; muted or 0 shows the crossed speaker and "muted".
pub(crate) fn look(vol: u32, muted: bool) -> Batch {
    let mut b = Batch::new();
    if muted || vol == 0 {
        b.set("volume", ["icon=󰖁", "label=muted"]);
        return b;
    }
    let icon = match vol {
        60..=100 => "󰕾",
        30..=59 => "󰖀",
        1..=29 => "󰕿",
        _ => "󰖁",
    };
    b.set("volume", [format!("icon={icon}"), format!("label={vol}%")]);
    b
}

fn current() -> Batch {
    look(
        mb_sys::audio::output_volume().unwrap_or(0),
        mb_sys::audio::output_muted().unwrap_or(false),
    )
}

fn toggle() {
    let muted = mb_sys::audio::output_muted().unwrap_or(false);
    mb_sys::audio::set_output_muted(!muted);
}

/// `volume.sh toggle`: mute now, no double-click window.
pub fn toggle_mute(bar: &Bar) {
    toggle();
    let _ = bar.apply(&current());
}

/// `minbar volume N`: set the level, unmute, redraw.
pub fn set(bar: &Bar, level: u32) {
    mb_sys::audio::set_output_volume(level.min(100));
    mb_sys::audio::set_output_muted(false);
    let _ = bar.apply(&current());
}

impl Daemon {
    pub(crate) fn on_volume(&mut self, ev: &Event) {
        match ev.sender() {
            "mouse.clicked" => self.click_dispatch(
                "volume",
                |d| {
                    toggle();
                    d.send(&current());
                },
                |d| {
                    crate::controls::open(
                        "x-apple.systempreferences:com.apple.Sound-Settings.extension",
                    );
                    d.send(&current());
                },
            ),
            // SketchyBar's own event carries the level; it says nothing of mute.
            "volume_change" => {
                let vol = ev.info().trim().parse().unwrap_or(0);
                self.send(&look(vol, false));
            }
            "mouse.scrolled" => {
                let delta: i64 = ev
                    .get("SCROLL_DELTA")
                    .and_then(|s| s.trim().parse().ok())
                    .unwrap_or(0);
                let now = mb_sys::audio::output_volume().unwrap_or(0) as i64;
                mb_sys::audio::set_output_volume((now + delta * 5).clamp(0, 100) as u32);
                self.send(&look(mb_sys::audio::output_volume().unwrap_or(0), false));
            }
            _ => self.send(&current()),
        }
    }

    /// dblclick.sh: the first click arms the item and waits out the window;
    /// a second click within it takes the arm and runs `double` instead, so
    /// the waiting first one finds nothing to do.
    pub(crate) fn click_dispatch(
        &mut self,
        item: &str,
        single: impl FnOnce(&mut Daemon) + Send + 'static,
        double: impl FnOnce(&mut Daemon) + Send + 'static,
    ) {
        if let Some((_, at)) = self.armed.get(item) {
            // An arm left over more than two seconds (it never is: the timer
            // clears it) would not make this a double click.
            if at.elapsed() <= Duration::from_secs(2) {
                self.armed.remove(item);
                double(self);
                return;
            }
        }
        self.arm_seq += 1;
        let token = self.arm_seq;
        self.armed.insert(item.to_string(), (token, Instant::now()));
        let item = item.to_string();
        self.later(DOUBLE_CLICK, move |d| {
            if d.armed.get(&item).map(|(t, _)| *t) == Some(token) {
                d.armed.remove(&item);
                single(d);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::look;

    fn label(vol: u32, muted: bool) -> Vec<String> {
        look(vol, muted).args[2..].to_vec()
    }

    #[test]
    fn glyphs() {
        assert_eq!(label(0, false), ["icon=󰖁", "label=muted"]);
        assert_eq!(label(50, true), ["icon=󰖁", "label=muted"]);
        assert_eq!(label(5, false), ["icon=󰕿", "label=5%"]);
        assert_eq!(label(30, false), ["icon=󰖀", "label=30%"]);
        assert_eq!(label(100, false), ["icon=󰕾", "label=100%"]);
    }
}
