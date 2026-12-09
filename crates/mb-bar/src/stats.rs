//! The system monitor (plugins/cpu.sh, ram.sh, disk.sh, network.sh and
//! lib.sh's stat_show / stat_bar): one value per item, drawn per variant,
//! classic as text, mini as a bar.

use std::time::Instant;

use mb_conf::theme::{STAT_BAR_MAX, STAT_BAR_MIN};
use sbar::Batch;

use crate::daemon::{Daemon, NetPrev};

/// df's view of the data volume, the one that fills up.
const DATA_VOLUME: &str = "/System/Volumes/Data";

/// The bar's height for a percentage, clamped to [MIN, MAX].
pub(crate) fn bar_height(pct: u32) -> i32 {
    let h = STAT_BAR_MIN + (STAT_BAR_MAX - STAT_BAR_MIN) * pct as i32 / 100;
    h.clamp(STAT_BAR_MIN, STAT_BAR_MAX)
}

/// Traffic spans five orders of magnitude, so the bar is on a log scale:
/// 1 KB/s or less is empty, every 10x adds a fifth, 100 MB/s and up is full
/// (10 KB/s 20%, 1 MB/s 60%).
pub(crate) fn net_percent(bytes_per_s: u64) -> u32 {
    let mut p = 0.0_f64;
    if bytes_per_s > 1000 {
        p = ((bytes_per_s as f64).log10() - 3.0) * 20.0;
    }
    if p > 100.0 {
        p = 100.0;
    }
    format!("{p:.0}").parse().unwrap_or(0)
}

/// Always MB, so the unit never changes, in three characters at most: under
/// 10 one decimal ("9.9"), 10-999 an integer, from 1000 "1k+". The cut-offs
/// sit at the rounding points, or 9.96 would print "10.0" and 999.6 "1000".
pub(crate) fn human(bytes_per_s: u64) -> String {
    let mb = bytes_per_s as f64 / 1_048_576.0;
    if mb >= 999.5 {
        "1k+".into()
    } else if mb >= 9.95 {
        format!("{mb:.0}")
    } else {
        format!("{mb:.1}")
    }
}

impl Daemon {
    pub(crate) fn on_stat(&mut self, item: &str) {
        match item {
            "cpu" => {
                let pct = self.cpu.sample();
                self.stat_show(item, pct, &format!("{pct}%"));
            }
            "ram" => {
                let pct = mb_sys::mem::ram_percent().unwrap_or(0);
                self.stat_show(item, pct, &format!("{pct}%"));
            }
            "disk" => {
                let pct = mb_sys::disk::used_percent(DATA_VOLUME).unwrap_or(0);
                self.stat_show(item, pct, &format!("{pct}%"));
            }
            "network" => self.on_network(),
            _ => {}
        }
    }

    /// Down + up throughput of the default-route interface. The delta is
    /// divided by the real time since the last reading, at least a second, as
    /// the shell's whole-second clock did; a counter that went back (reset,
    /// another interface) counts as no traffic.
    fn on_network(&mut self) {
        let Some(iface) = mb_sys::net::default_interface() else {
            self.stat_show("network", 0, "off");
            return;
        };
        let (rx, tx) = mb_sys::net::interface_bytes(&iface).unwrap_or((0, 0));
        let now = Instant::now();
        let prev = self.net_prev.take().unwrap_or(NetPrev { rx, tx, at: now });
        let dt = now.duration_since(prev.at).as_secs_f64().max(1.0);
        let down = (rx.saturating_sub(prev.rx) as f64 / dt) as u64;
        let up = (tx.saturating_sub(prev.tx) as f64 / dt) as u64;
        self.net_prev = Some(NetPrev { rx, tx, at: now });
        let pct = net_percent(down + up);
        self.stat_show("network", pct, &format!("{} - {}", human(down), human(up)));
    }

    /// mini: a bar at `pct`; classic: `text` as the label.
    fn stat_show(&mut self, item: &str, pct: u32, text: &str) {
        if self.settings.mini() {
            self.stat_bar(item, pct);
        } else {
            self.set(item, [format!("label={text}")]);
        }
    }

    /// The bar glides to its height, and stays bottom-aligned because a
    /// background is centred on the item: the y_offset drops it by half the
    /// height it is missing. Every frame is a WindowServer redraw, so an
    /// unchanged height (most ticks: a pixel is 6% of the range) is skipped.
    fn stat_bar(&mut self, item: &str, pct: u32) {
        let h = bar_height(pct);
        if self.stat_h.get(item) == Some(&h) {
            return;
        }
        self.stat_h.insert(item.to_string(), h);
        let mut b = Batch::new();
        b.animate("sin", 8).set(
            item,
            [
                format!("background.height={h}"),
                format!("background.y_offset={}", (h - STAT_BAR_MAX) / 2),
            ],
        );
        self.send(&b);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes() {
        assert_eq!(bar_height(0), 2);
        assert_eq!(bar_height(50), 9);
        assert_eq!(bar_height(100), 16);
        assert_eq!(bar_height(250), 16);
        assert_eq!(net_percent(0), 0);
        assert_eq!(net_percent(1000), 0);
        assert_eq!(net_percent(10_000), 20);
        assert_eq!(net_percent(1_000_000), 60);
        assert_eq!(net_percent(10_000_000_000), 100);
        assert_eq!(human(0), "0.0");
        assert_eq!(human(10_433_331), "9.9"); // 9.949… MB
        assert_eq!(human(10_433_332 + 52_429), "10");
        assert_eq!(human(1_048_052_000), "1k+");
        // (h - MAX) / 2 truncates toward zero, like bash.
        assert_eq!((3 - STAT_BAR_MAX) / 2, -6);
    }
}
