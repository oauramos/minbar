//! plugins/popup.sh: a menu hanging from an item closes however the mouse
//! leaves it.
//!
//! An open menu keeps a record of the item that opened it and of every item
//! the mouse entered since. On a mouse.exited, wait 0.4 s (long enough to
//! cross from the item into its menu), then close if nothing was entered after
//! the exit and the last item entered is the one just left — or at once when
//! the mouse left the bar altogether (mouse.exited.global). SketchyBar does
//! not order its hover events across items, which is why the decision looks
//! at the order the daemon saw them in, not at which event came last.
//! The shell kept the record in a file and ordered events by PID; here it is
//! a counter.

use std::collections::HashMap;
use std::time::Duration;

use mb_conf::theme::FG;
use sbar::{Batch, Event};

use crate::daemon::Daemon;

#[derive(Default)]
pub(crate) struct Popups {
    /// Open menus by group: (event order, item entered), the opener first.
    open: HashMap<String, Vec<(u64, String)>>,
    seq: u64,
}

impl Popups {
    fn next(&mut self) -> u64 {
        self.seq += 1;
        self.seq
    }
}

/// What a click on a popup row does.
#[derive(Clone, Debug)]
pub(crate) enum RowAction {
    /// A control's On / Off / Settings.
    Tray { item: String, verb: String },
    /// The workspace menu: pin the front app (`workspaces.sh set ID NAME WS`).
    Pin {
        owner: String,
        id: String,
        app: String,
        ws: String,
    },
    /// The VM menu: a VM's row or one of its actions (`id` empty: all of
    /// them, or the menu's own setting).
    Vm {
        id: String,
        verb: crate::vms::VmVerb,
    },
    /// clawd's menu: an action on them all (`id` empty) or on one session.
    Clawd {
        id: String,
        verb: crate::clawd_menu::ClawdVerb,
    },
    /// A row that only informs.
    Inert,
}

/// The menu an item belongs to: a control and its rows; the workspace pills,
/// their menu's rows and the bar-wide watcher; the mic/camera items and rows.
pub(crate) fn group_of(item: &str) -> Option<String> {
    let base = item.split(".row.").next().unwrap_or(item);
    if crate::controls::Control::from_name(base).is_some() {
        return Some(base.to_string());
    }
    if item.starts_with("space.") || item.starts_with("wsmenu.") || item == "ws_menu" {
        return Some("workspace".into());
    }
    if item.starts_with("mic_cam.") && item != "mic_cam.sep" {
        return Some("mic_cam".into());
    }
    if item == "vms" || item.starts_with("vms.row.") {
        return Some("vms".into());
    }
    if item == "clawd" || item.starts_with("clawd.") || item.starts_with("cmenu.row.") {
        return Some("clawd".into());
    }
    None
}

/// How long an armed row waits for its second click.
pub(crate) const ARM_WINDOW: Duration = Duration::from_secs(3);

/// The font a menu row's icon is drawn in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Glyph {
    /// The Nerd Font subset.
    Icon,
    /// Simple Icons.
    Brand,
    /// The text font (a ●).
    Text,
}

/// A row of a menu the daemon fills (the VM item's, clawd's).
pub(crate) struct MenuRow {
    pub icon: String,
    pub glyph: Glyph,
    pub icon_color: &'static str,
    pub label: String,
    pub label_color: &'static str,
    pub action: RowAction,
}

impl MenuRow {
    pub fn new(icon: &str, label: impl Into<String>, action: RowAction) -> MenuRow {
        MenuRow {
            icon: icon.to_string(),
            glyph: Glyph::Icon,
            icon_color: FG,
            label: label.into(),
            label_color: FG,
            action,
        }
    }

    pub fn color(mut self, c: &'static str) -> MenuRow {
        self.icon_color = c;
        self.label_color = c;
        self
    }

    /// A row that only informs.
    pub fn inert(label: impl Into<String>, color: &'static str) -> MenuRow {
        MenuRow::new(" ", label, RowAction::Inert).color(color)
    }
}

impl Daemon {
    /// Replace `anchor`'s menu with `rows` (items `<prefix>.row.N`) and show
    /// it; an armed row among the old ones is forgotten.
    pub(crate) fn fill_menu(&mut self, anchor: &str, prefix: &str, rows: Vec<MenuRow>) {
        let mut b = Batch::new();
        let row_prefix = format!("{prefix}.row.");
        b.remove(&format!("/{}\\.row\\..*/", prefix.replace('.', "\\.")));
        self.forget_rows(&row_prefix);
        self.armed.retain(|k, _| !k.starts_with(&row_prefix));
        for (i, r) in rows.into_iter().enumerate() {
            let name = format!("{row_prefix}{}", i + 1);
            let font = match r.glyph {
                Glyph::Icon => &self.theme.font_icon,
                Glyph::Brand => &self.theme.font_brand,
                Glyph::Text => &self.theme.font_text,
            };
            b.add_item(&name, &format!("popup.{anchor}"))
                .set(
                    &name,
                    [
                        format!("icon={}", r.icon),
                        format!("icon.font={font}"),
                        "icon.y_offset=0".into(),
                        format!("icon.color={}", r.icon_color),
                        "icon.padding_left=10".into(),
                        "icon.padding_right=8".into(),
                        format!("label={}", r.label),
                        format!("label.font={}", self.theme.font_text),
                        format!("label.color={}", r.label_color),
                        "label.padding_left=0".into(),
                        "label.padding_right=16".into(),
                        format!("mach_helper={}", self.helper),
                    ],
                )
                .subscribe(&name, ["mouse.entered", "mouse.exited", "mouse.clicked"]);
            self.rows.insert(name, r.action);
        }
        b.set(anchor, ["popup.drawing=on"]);
        self.send(&b);
    }

    /// The first click turns `row` into `question` (in `color`); a second
    /// one within ARM_WINDOW runs `then`. Left alone, `restore` draws the
    /// menu as it was.
    pub(crate) fn arm_row(
        &mut self,
        row: &str,
        question: String,
        color: &str,
        restore: fn(&mut Daemon),
        then: impl FnOnce(&mut Daemon) + Send + 'static,
    ) {
        if let Some((_, at)) = self.armed.get(row) {
            if at.elapsed() <= ARM_WINDOW {
                self.armed.remove(row);
                then(self);
                return;
            }
        }
        self.arm_seq += 1;
        let token = self.arm_seq;
        self.armed
            .insert(row.to_string(), (token, std::time::Instant::now()));
        self.set(
            row,
            [
                format!("label={question}"),
                format!("label.color={color}"),
                format!("icon.color={color}"),
            ],
        );
        let row = row.to_string();
        self.later(ARM_WINDOW, move |d| {
            if d.armed.get(&row).map(|(t, _)| *t) == Some(token) {
                d.armed.remove(&row);
                restore(d);
            }
        });
    }

    /// Hover events of any menu's items, and clicks on popup rows. True when
    /// the event was one of those (handled here).
    pub(crate) fn on_popup_event(&mut self, ev: &Event) -> bool {
        let name = ev.name();
        let sender = ev.sender();
        let Some(group) = group_of(name) else {
            return false;
        };
        match sender {
            "mouse.entered" | "mouse.exited" | "mouse.exited.global" => {
                self.hover(&group, name, sender);
                true
            }
            "mouse.clicked" if self.rows.contains_key(name) => {
                let action = self.rows[name].clone();
                self.row_clicked(name, action);
                true
            }
            // A row's other events (it has the daemon as helper, nothing else).
            _ => name.contains(".row.") || name.starts_with("wsmenu.") || name == "ws_menu",
        }
    }

    fn hover(&mut self, group: &str, item: &str, sender: &str) {
        match sender {
            "mouse.entered" => {
                let seq = self.popups.next();
                if let Some(v) = self.popups.open.get_mut(group) {
                    v.push((seq, item.to_string()));
                }
            }
            _ => {
                if !self.popups.open.contains_key(group) {
                    return;
                }
                let mine = self.popups.next();
                let global = sender == "mouse.exited.global";
                let (group, item) = (group.to_string(), item.to_string());
                self.later(Duration::from_millis(400), move |d| {
                    let Some(v) = d.popups.open.get(&group) else {
                        return;
                    };
                    let Some((last, over)) = v.iter().max_by_key(|(s, _)| *s) else {
                        return;
                    };
                    if mine > *last && (global || *over == item) {
                        d.popup_close(&group);
                    }
                });
            }
        }
    }

    /// popup_start: `item` opened the `group` menu.
    pub(crate) fn popup_start(&mut self, group: &str, item: &str) {
        let seq = self.popups.next();
        self.popups
            .open
            .insert(group.to_string(), vec![(seq, item.to_string())]);
    }

    /// popup_close: forget the menu and hide it.
    pub(crate) fn popup_close(&mut self, group: &str) {
        self.popups.open.remove(group);
        if group == "vms" {
            self.vm_popup_closed();
        }
        let anchor = self.cm.anchor.clone();
        if group == "clawd" {
            self.clawd_menu_closed();
        }
        let mut b = Batch::new();
        match group {
            "workspace" => b.set("/space\\..*/", ["popup.drawing=off"]),
            "mic_cam" => b.set("mic_cam.1", ["popup.drawing=off"]),
            // The clawd it was opened from.
            "clawd" if !anchor.is_empty() => b.set(&anchor, ["popup.drawing=off"]),
            item => b.set(item, ["popup.drawing=off"]),
        };
        self.send(&b);
    }

    /// Forget the menu without hiding it (rm "$POPUP_STATE"): its item is
    /// being hidden anyway.
    pub(crate) fn popup_forget(&mut self, group: &str) {
        self.popups.open.remove(group);
    }

    /// popup_is_open: does the bar draw `item`'s popup? Asked of the bar, as
    /// the shell did: the bar is the one that knows.
    pub(crate) fn popup_is_open(&self, item: &str) -> bool {
        self.bar
            .query(item)
            .ok()
            .and_then(|v| v["popup"]["drawing"].as_str().map(|s| s == "on"))
            .unwrap_or(false)
    }

    /// Forget the rows matching `prefix` (they were removed from the bar).
    pub(crate) fn forget_rows(&mut self, prefix: &str) {
        self.rows.retain(|k, _| !k.starts_with(prefix));
    }

    fn row_clicked(&mut self, row: &str, action: RowAction) {
        match action {
            RowAction::Vm { id, verb } => self.vm_row(row, id, verb),
            RowAction::Clawd { id, verb } => self.clawd_row(row, id, verb),
            RowAction::Tray { item, verb } => self.tray_verb(&item, &verb),
            RowAction::Pin { owner, id, app, ws } => {
                let (name, ids) = crate::workspaces::family(&id, &app);
                let _ = crate::workspaces::set(&name, &ws, &ids);
                self.popups.open.remove("workspace");
                self.set(&owner, ["popup.drawing=off"]);
            }
            RowAction::Inert => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::group_of;

    #[test]
    fn groups() {
        assert_eq!(group_of("wifi").as_deref(), Some("wifi"));
        assert_eq!(group_of("wifi.row.2").as_deref(), Some("wifi"));
        assert_eq!(group_of("protonvpn.row.1").as_deref(), Some("protonvpn"));
        assert_eq!(group_of("nextcloud").as_deref(), Some("nextcloud"));
        assert_eq!(group_of("space.3").as_deref(), Some("workspace"));
        assert_eq!(group_of("wsmenu.1").as_deref(), Some("workspace"));
        assert_eq!(group_of("ws_menu").as_deref(), Some("workspace"));
        assert_eq!(group_of("mic_cam.row.1").as_deref(), Some("mic_cam"));
        assert_eq!(group_of("mic_cam.sep"), None);
        assert_eq!(group_of("vms").as_deref(), Some("vms"));
        assert_eq!(group_of("vms.row.3").as_deref(), Some("vms"));
        assert_eq!(group_of("vms.sep"), None);
        assert_eq!(group_of("clawd.s3").as_deref(), Some("clawd"));
        assert_eq!(group_of("clawd.hibernate").as_deref(), Some("clawd"));
        assert_eq!(group_of("cmenu.row.2").as_deref(), Some("clawd"));
        assert_eq!(group_of("cpu"), None);
    }
}
