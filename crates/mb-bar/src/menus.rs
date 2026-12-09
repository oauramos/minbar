//! plugins/menus.sh and the menu clicks: the front app's own menus on the
//! left, read and clicked through Accessibility, in-process.

use mb_conf::theme::MENU_SLOTS;
use sbar::{Batch, Event};

use crate::daemon::Daemon;

/// Each slot's look for these titles: the first MENU_SLOTS non-empty ones
/// shown, the rest hidden. One message, so the bar never draws the hidden
/// intermediate state the shell's sixteen separate calls went through.
pub(crate) fn slots(titles: &[String]) -> Batch {
    let mut b = Batch::new();
    let mut shown = titles
        .iter()
        .filter(|t| !t.is_empty())
        .take(MENU_SLOTS as usize);
    for i in 1..=MENU_SLOTS {
        let name = format!("menu.{i}");
        match shown.next() {
            Some(t) => b.set(&name, [format!("label={t}"), "drawing=on".into()]),
            None => b.set(&name, ["drawing=off"]),
        };
    }
    b
}

impl Daemon {
    /// front_app_switched. An app that is slow to answer Accessibility must not
    /// hold the bar up, so the read runs off the loop; switches that arrive
    /// meanwhile are folded into one more read when it ends.
    pub(crate) fn on_front_app(&mut self) {
        if self.menus_busy {
            self.menus_again = true;
            return;
        }
        self.menus_busy = true;
        self.spawn(mb_native::menus::list, |d, r| {
            d.menus_busy = false;
            d.send(&slots(&r.unwrap_or_default()));
            if std::mem::take(&mut d.menus_again) {
                d.on_front_app();
            }
        });
    }

    /// The Apple glyph (0) or a menu title (1…): open that menu.
    pub(crate) fn on_menu_click(&mut self, index: u32, ev: &Event) {
        if ev.sender() == "mouse.clicked" {
            self.spawn(move || mb_native::menus::select(index), |_, _| {});
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_and_hides() {
        let b = slots(&["Finder".into(), "".into(), "File".into()]);
        assert_eq!(
            &b.args[..6],
            [
                "--set",
                "menu.1",
                "label=Finder",
                "drawing=on",
                "--set",
                "menu.2"
            ]
        );
        assert_eq!(&b.args[6..8], ["label=File", "drawing=on"]);
        assert_eq!(&b.args[8..11], ["--set", "menu.3", "drawing=off"]);
        assert_eq!(
            b.args.iter().filter(|a| *a == "--set").count(),
            MENU_SLOTS as usize
        );
    }
}
