//! plugins/space.sh: the AeroSpace workspace pills. The focused one gets a
//! near-white pill; a click focuses a workspace; a right click opens a menu
//! that pins the front app to that workspace (or frees it).

use std::process::{Command, Stdio};

use mb_conf::theme::{ACTIVE_FG, FG, MUTED};
use sbar::{Batch, Event};

use crate::daemon::Daemon;
use crate::popup::RowAction;

fn aerospace(args: &[&str]) -> Option<String> {
    let out = Command::new("aerospace")
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    Some(
        String::from_utf8_lossy(&out.stdout)
            .trim_end_matches('\n')
            .to_string(),
    )
}

fn pill(item: &str, active: bool) -> Batch {
    let mut b = Batch::new();
    if active {
        b.set(
            item,
            [
                "background.drawing=on".to_string(),
                format!("icon.color={ACTIVE_FG}"),
            ],
        );
    } else {
        b.set(
            item,
            [
                "background.drawing=off".to_string(),
                format!("icon.color={FG}"),
            ],
        );
    }
    b
}

impl Daemon {
    pub(crate) fn on_space(&mut self, name: &str, ev: &Event) {
        let sid = name["space.".len()..].to_string();
        match ev.sender() {
            "mouse.clicked" => {
                if ev.button() == "right" {
                    self.space_menu(name, &sid);
                } else {
                    self.spawn(move || aerospace(&["workspace", &sid]), |_, _| {});
                }
            }
            // AeroSpace's exec-on-workspace-change trigger names the focused
            // workspace: no need to ask.
            "aerospace_workspace_change" => {
                let focused = ev.get("FOCUSED_WORKSPACE").unwrap_or("").to_string();
                self.send(&pill(name, focused == sid));
            }
            // Load, wake: ask AeroSpace once, for every pill. The bar sends
            // one event per pill; the first asks, the others find it asking.
            _ => {
                if self.spaces_busy {
                    return;
                }
                self.spaces_busy = true;
                self.spawn(
                    || aerospace(&["list-workspaces", "--focused"]).unwrap_or_default(),
                    |d, focused| {
                        d.spaces_busy = false;
                        let mut b = Batch::new();
                        for n in 1..=d.settings.workspace_count {
                            b.extend(&pill(&format!("space.{n}"), focused == n.to_string()));
                        }
                        d.send(&b);
                    },
                );
            }
        }
    }

    /// Which workspace the front app opens on, and the rows that change it.
    fn space_menu(&mut self, name: &str, sid: &str) {
        if self.popup_is_open(name) {
            self.popup_close("workspace");
            return;
        }
        self.popup_start("workspace", name);
        let (name, sid) = (name.to_string(), sid.to_string());
        self.spawn(
            || {
                let line = aerospace(&[
                    "list-windows",
                    "--focused",
                    "--format",
                    "%{app-bundle-id}%{tab}%{app-name}",
                ])
                .unwrap_or_default();
                let mut parts = line.splitn(2, '\t');
                let id = parts.next().unwrap_or("").to_string();
                let app = parts.next().unwrap_or("").to_string();
                (id, app)
            },
            move |d, (id, app)| d.show_space_menu(&name, &sid, &id, &app),
        );
    }

    fn show_space_menu(&mut self, name: &str, sid: &str, id: &str, app: &str) {
        let pinned: Vec<String> = crate::workspaces::apps()
            .into_iter()
            .filter(|(_, ws, _)| ws == sid)
            .map(|(n, _, _)| n)
            .collect();
        let mut rows: Vec<(String, &str, RowAction)> = Vec::new();
        let pin = |ws: &str| RowAction::Pin {
            owner: name.to_string(),
            id: id.to_string(),
            app: app.to_string(),
            ws: ws.to_string(),
        };
        if !id.is_empty() {
            let ws = crate::workspaces::lookup(id);
            if ws == "dynamic" {
                rows.push((format!("{app} opens anywhere"), MUTED, RowAction::Inert));
            } else {
                rows.push((format!("{app} opens on {ws}"), MUTED, RowAction::Inert));
            }
            if ws != sid {
                rows.push((format!("Always open {app} on {sid}"), FG, pin(sid)));
            }
            if ws != "dynamic" {
                rows.push((format!("Open {app} anywhere"), FG, pin("dynamic")));
            }
        }
        if !pinned.is_empty() {
            rows.push((
                format!("Pinned here: {}", pinned.join(", ")),
                MUTED,
                RowAction::Inert,
            ));
        }
        if rows.is_empty() {
            rows.push((
                "No app in front, nothing pinned here".into(),
                MUTED,
                RowAction::Inert,
            ));
        }
        let mut b = Batch::new();
        b.remove("/wsmenu\\..*/");
        self.forget_rows("wsmenu.");
        b.set("/space\\..*/", ["popup.drawing=off"]);
        for (n, (label, color, action)) in rows.into_iter().enumerate() {
            let row = format!("wsmenu.{}", n + 1);
            b.add_item(&row, &format!("popup.{name}"))
                .set(
                    &row,
                    [
                        "icon.drawing=off".to_string(),
                        format!("label.font={}", self.theme.font_text),
                        format!("label.color={FG}"),
                        "label.padding_left=12".into(),
                        "label.padding_right=12".into(),
                        format!("mach_helper={}", self.helper),
                        format!("label={label}"),
                        format!("label.color={color}"),
                    ],
                )
                .subscribe(&row, ["mouse.entered", "mouse.exited", "mouse.clicked"]);
            self.rows.insert(row, action);
        }
        b.set(name, ["popup.drawing=on"]);
        self.send(&b);
    }
}
