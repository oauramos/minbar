//! bar/minbarrc as one message: the same items, in the same order, with the
//! same properties. Two changes, both about who runs the code: an item that ran
//! a plugin script gets `mach_helper=<daemon>` instead, and one that ran a
//! click_script subscribes to `mouse.clicked`, so both reach the daemon as
//! events and no shell is spawned.
//!
//! One linear function on purpose, like the rc: the right side is added right
//! to left, so the order of the `--add`s is a cross-section invariant.

use std::path::Path;

use mb_conf::theme::*;
use mb_conf::{Settings, Theme};
use sbar::Batch;

use crate::controls::Control;

/// What the layout depends on besides the settings: probed once per load.
pub struct Env<'a> {
    pub settings: &'a Settings,
    pub theme: &'a Theme,
    pub root: &'a Path,
    /// The daemon's bootstrap name, set as every scripted item's mach_helper.
    pub helper: &'a str,
    pub has_aerospace: bool,
    pub has_battery: bool,
    /// The tray icons to draw, left to right: the ones `MINBAR_TRAY` names
    /// that this Mac has.
    pub tray: Vec<TrayIcon>,
}

pub struct TrayIcon {
    pub control: Control,
    /// Its Simple Icons glyph; empty for the Nerd Font ones, or a brand the
    /// glyph table lacks (then its initial is drawn).
    pub glyph: String,
}

/// The tray icons `settings` asks for, in the bar's order, kept when
/// `installed` says this Mac has them; brands get their glyph from `root`'s
/// table.
pub fn tray_icons(
    settings: &Settings,
    root: &Path,
    installed: impl Fn(Control) -> bool,
) -> Vec<TrayIcon> {
    crate::controls::TRAY
        .into_iter()
        .filter(|c| settings.tray.iter().any(|n| n == c.name()))
        .filter(|&c| installed(c))
        .map(|control| TrayIcon {
            control,
            glyph: control
                .slug()
                .and_then(|slug| mb_conf::si_glyph(root, slug))
                .unwrap_or_default(),
        })
        .collect()
}

/// Polling periods, per variant. mini is the laptop bar: CPU and NET every 5 s
/// instead of 2, the wired link every 15 s instead of 5, the notification count
/// every 30 s instead of 10.
pub struct Freqs {
    pub stat: u32,
    pub wired: u32,
    pub notif: u32,
    pub vms: u32,
}

impl Freqs {
    pub fn for_settings(s: &Settings) -> Freqs {
        if s.mini() {
            Freqs {
                stat: 5,
                wired: 15,
                notif: 30,
                vms: 30,
            }
        } else {
            Freqs {
                stat: 2,
                wired: 5,
                notif: 10,
                vms: 10,
            }
        }
    }
}

/// The box spacing token, per variant: classic has the room.
pub fn box_pad(s: &Settings) -> i32 {
    if s.mini() {
        BOX_PAD_MINI
    } else {
        BOX_PAD_CLASSIC
    }
}

/// classic's stat cells: the widths of "88%" and "0.0 - 0.0" at each font size
/// from 10 to 16, as SketchyBar measures them.
const STAT_WIDTHS: [i32; 7] = [22, 24, 26, 28, 29, 31, 33];
const NET_WIDTHS: [i32; 7] = [42, 46, 49, 53, 56, 59, 63];

const BOX_LINE_W: i32 = 1;

fn kv(k: &str, v: impl std::fmt::Display) -> String {
    format!("{k}={v}")
}

/// Everything the rc's shell arrays held, built once.
struct Styles {
    box_pad: i32,
    helper: String,
    boxstyle: Vec<String>,
    spacer: Vec<String>,
    boxcap: Vec<String>,
    iconbtn: Vec<String>,
    popupstyle: Vec<String>,
}

impl Styles {
    fn new(box_pad: i32, helper: &str) -> Styles {
        let v = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        Styles {
            box_pad,
            helper: helper.to_string(),
            // Shared box (bracket) appearance: every cluster gets the same
            // rounded fill. The border line is drawn inside the bracket, so
            // `boxed` adds its width to the cap.
            boxstyle: vec![
                kv("background.drawing", "on"),
                kv("background.color", BOX_BG),
                kv("background.border_color", BOX_BORDER),
                kv("background.border_width", BOX_LINE_W),
                kv("background.corner_radius", 9),
                kv("background.height", 26),
            ],
            // Invisible fixed-width spacer: the gaps between boxes.
            spacer: v(&[
                "width=10",
                "icon.drawing=off",
                "label.drawing=off",
                "background.drawing=off",
            ]),
            // The caps `boxed` puts beyond a box's end items: BOX_PAD + the
            // border line wide, so exactly BOX_PAD empty pixels sit between
            // the line and the content.
            boxcap: vec![
                kv("padding_left", 0),
                kv("padding_right", 0),
                kv("icon", " "),
                kv("icon.width", box_pad + BOX_LINE_W),
                kv("icon.padding_left", 0),
                kv("icon.padding_right", 0),
                kv("label.drawing", "off"),
            ],
            // Icon-only buttons laid out on their ink: no icon paddings and no
            // fixed width; padding_left puts BOX_PAD between one icon's ink and
            // the next.
            iconbtn: vec![
                kv("padding_left", box_pad),
                kv("padding_right", 0),
                kv("icon.padding_left", 0),
                kv("icon.padding_right", 0),
            ],
            // A menu hanging from an item: the box's look.
            popupstyle: vec![
                kv("popup.align", "center"),
                kv("popup.y_offset", 4),
                kv("popup.blur_radius", 30),
                kv("popup.background.color", BOX_BG),
                kv("popup.background.border_color", BOX_BORDER),
                kv("popup.background.border_width", 1),
                kv("popup.background.corner_radius", 9),
            ],
        }
    }

    /// The item's events go to the daemon (was `script=…`).
    fn helper(&self) -> String {
        kv("mach_helper", &self.helper)
    }

    /// `box NAME SIDE FIRST LAST MEMBER...`: strips the padding on the outer
    /// side of FIRST and LAST and puts an invisible cap beyond each, so every
    /// box meets the BOX_PAD rule whatever sits at its ends. Right-side items
    /// are listed right to left: "left of" is "after" there.
    fn boxed(
        &self,
        b: &mut Batch,
        name: &str,
        side: &str,
        first: &str,
        last: &str,
        members: &[&str],
    ) {
        let (l, r) = if side == "right" {
            ("after", "before")
        } else {
            ("before", "after")
        };
        let cap_l = format!("{name}.cap.l");
        let cap_r = format!("{name}.cap.r");
        b.set(first, ["padding_left=0", "icon.padding_left=0"])
            .set(last, ["padding_right=0", "label.padding_right=0"])
            .add_item(&cap_l, side)
            .set(&cap_l, self.boxcap.clone())
            .move_item(&cap_l, l, first)
            .add_item(&cap_r, side)
            .set(&cap_r, self.boxcap.clone())
            .move_item(&cap_r, r, last);
        let mut all = vec![cap_l.clone()];
        all.extend(members.iter().map(|m| m.to_string()));
        all.push(cap_r);
        b.add_bracket(name, all).set(name, self.boxstyle.clone());
    }

    /// `control <item>`: a control's events (its right click opens On / Off /
    /// Settings) go to the daemon.
    fn control(&self, b: &mut Batch, item: &str) {
        let mut props = self.popupstyle.clone();
        props.push(self.helper());
        b.set(item, props).subscribe(
            item,
            [
                "system_woke",
                "mouse.entered",
                "mouse.exited",
                "mouse.clicked",
            ],
        );
    }
}

/// The spacers between the right side's boxes: one before every box but the
/// first, so a box `MINBAR_HIDE` leaves out leaves no double gap behind.
#[derive(Default)]
struct Gaps {
    any: bool,
}

impl Gaps {
    /// A box is about to be added (right to left): the spacer on its right,
    /// unless nothing is there yet.
    fn next(&mut self, b: &mut Batch, st: &Styles, name: &str) {
        if self.any {
            b.add_item(name, "right").set(name, st.spacer.clone());
        }
        self.any = true;
    }
}

pub fn build(env: &Env, freqs: &Freqs) -> (Batch, Option<mb_clawd::Layout>) {
    let s = env.settings;
    let t = env.theme;
    let st = Styles::new(box_pad(s), env.helper);
    let pad = st.box_pad;
    let mut b = Batch::new();

    b.bar([
        kv("position", "top"),
        kv("height", 36),
        kv("color", BAR_COLOR),
        kv("blur_radius", 30),
        kv("padding_left", 10),
        kv("padding_right", 10),
        kv("sticky", "on"),
        kv("shadow", "on"),
        kv("font_smoothing", "on"),
        kv("display", "all"),
    ]);

    // Defaults: apply to every item added after this.
    b.default_props([
        kv("updates", "when_shown"),
        kv("padding_left", ITEM_PAD),
        kv("padding_right", ITEM_PAD),
        kv("icon.font", &t.font_icon),
        kv("icon.y_offset", t.icon_y),
        kv("label.font", &t.font_text),
        kv("label.font.features", FONT_FEATURES),
        kv("icon.color", FG),
        kv("label.color", FG),
        kv("icon.padding_left", 8),
        kv("icon.padding_right", 4),
        kv("label.padding_left", 4),
        kv("label.padding_right", 8),
        kv("background.height", 26),
        kv("background.corner_radius", 9),
        kv("background.drawing", "off"),
    ]);

    // ======================================================== LEFT: menus ====
    // The frontmost app's native menus, read through Accessibility. The Apple
    // glyph (click: the Apple menu), then MENU_SLOTS slots the daemon fills on
    // every front_app_switched; they start hidden.
    let menus = s.shown("menus");
    if menus {
        b.add_item("chevron", "left").set(
            "chevron",
            [
                kv("icon", "󰀵"),
                kv("icon.color", FG),
                kv("icon.y_offset", t.icon_y + 1),
                kv("label.drawing", "off"),
                st.helper(),
            ],
        );
        b.subscribe("chevron", ["mouse.clicked"]);
        // How many titles show changes per app, so the 2 * BOX_PAD between them
        // is all padding_left; menu.1 takes 8 of its own from the chevron's.
        for i in 1..=MENU_SLOTS {
            let name = format!("menu.{i}");
            b.add_item(&name, "left").set(
                &name,
                [
                    kv("drawing", "off"),
                    kv("icon.drawing", "off"),
                    kv("padding_left", 2 * pad),
                    kv("padding_right", 0),
                    kv("label.padding_left", 0),
                    kv("label.padding_right", 0),
                    st.helper(),
                ],
            );
            b.subscribe(&name, ["mouse.clicked"]);
        }
        b.set("menu.1", [kv("padding_left", 2 * pad - 8)]);
    }

    // Invisible probe for `minbar doctor`: on minbar_probe the daemon records
    // whether Accessibility and Full Disk Access are in force for it.
    b.add_event("minbar_probe")
        .add_item("minbar_probe", "left")
        .set(
            "minbar_probe",
            [kv("drawing", "off"), kv("updates", "on"), st.helper()],
        )
        .subscribe("minbar_probe", ["minbar_probe"]);

    if menus {
        // Invisible watcher: refill the menu titles when the focused app changes.
        b.add_item("menu_watcher", "left")
            .set(
                "menu_watcher",
                [kv("drawing", "off"), kv("updates", "on"), st.helper()],
            )
            .subscribe("menu_watcher", ["front_app_switched"]);

        let last_menu = format!("menu.{MENU_SLOTS}");
        st.boxed(
            &mut b,
            "left_box",
            "left",
            "chevron",
            &last_menu,
            &["chevron", "/menu\\..*/"],
        );
    }

    // ======================================= CENTER: AeroSpace workspaces ====
    // Only with AeroSpace installed. The event is added before anything
    // subscribes to it: SketchyBar ignores a subscription to an unknown event.
    if s.workspaces != "off" && env.has_aerospace {
        b.add_event("aerospace_workspace_change");
        for sid in 1..=s.workspace_count {
            let name = format!("space.{sid}");
            let mut props = vec![
                kv("icon", sid),
                kv("icon.font", &t.font_text),
                kv("icon.font.features", FONT_FEATURES),
                kv("icon.y_offset", 0),
                kv("icon.padding_left", 10),
                kv("icon.padding_right", 10),
            ];
            // One-figure pills are all as wide as the widest figure.
            if sid <= 9 {
                props.push(kv("icon.width", 20 + (t.font_size as i32 * 62 + 50) / 100));
                props.push(kv("icon.align", "center"));
            }
            props.extend([
                kv("icon.color", FG),
                kv("background.color", ACTIVE_BG),
                kv("background.corner_radius", 6),
                kv("background.height", 22),
                kv("background.drawing", "off"),
                kv("label.drawing", "off"),
                st.helper(),
            ]);
            props.extend(st.popupstyle.iter().cloned());
            b.add_item(&name, "center").set(&name, props).subscribe(
                &name,
                [
                    "aerospace_workspace_change",
                    "mouse.entered",
                    "mouse.exited",
                    "mouse.clicked",
                ],
            );
        }
        // The workspace menu closes when the mouse leaves the bar as a whole.
        b.add_item("ws_menu", "center")
            .set(
                "ws_menu",
                [kv("drawing", "off"), kv("updates", "on"), st.helper()],
            )
            .subscribe("ws_menu", ["mouse.exited.global"]);
        // End pills sit PILL_INSET from the border on all four sides: the one
        // box not made by `boxed`, its ends are pills, not content.
        b.set("space.1", [kv("padding_left", PILL_INSET)]).set(
            &format!("space.{}", s.workspace_count),
            [kv("padding_right", PILL_INSET)],
        );
        b.add_bracket("spaces_box", ["/space\\..*/"])
            .set("spaces_box", st.boxstyle.clone());
    }

    // =========================== RIGHT: stats | controls | clock ============
    // Added right to left: the clock lands at the far right. Every box but
    // the first gets a spacer on its right (`gaps`), so one MINBAR_HIDE
    // leaves out takes its gap along.
    let mut gaps = Gaps::default();
    if s.shown("clock") {
        gaps.next(&mut b, &st, "sep.rclock");
        b.add_item("clock", "right").set(
            "clock",
            [
                kv("update_freq", 10),
                kv("icon", "󰅐"),
                kv("icon.color", FG),
                st.helper(),
            ],
        );
        st.boxed(&mut b, "clock_box", "right", "clock", "clock", &["clock"]);
    }

    // Battery, laptops only: right after the clock, so left of it on screen.
    if env.has_battery && s.shown("battery") {
        gaps.next(&mut b, &st, "sep.rbatt");
        b.add_item("battery", "right")
            .set(
                "battery",
                [
                    kv("update_freq", 120),
                    st.helper(),
                    kv("icon", "󰁹"),
                    kv("icon.color", FG),
                ],
            )
            .subscribe("battery", ["system_woke", "power_source_change"]);
        st.boxed(
            &mut b,
            "battery_box",
            "right",
            "battery",
            "battery",
            &["battery"],
        );
    }

    // Control cluster: the tray icons MINBAR_TRAY shows, in TRAY's order,
    // added right to left. connection is the wired link, polled: unplugging
    // fires no event. Brands (the VPNs, the apps) are Simple Icons glyphs,
    // grey while off; the daemon colours them.
    if !env.tray.is_empty() && s.shown("tray") {
        gaps.next(&mut b, &st, "sep.r1");
        for icon in env.tray.iter().rev() {
            let name = icon.control.name();
            let mut props = st.iconbtn.clone();
            match icon.control {
                Control::Connection => props.extend([
                    kv("update_freq", freqs.wired),
                    kv("icon", "󰒍"),
                    kv("icon.color", FG),
                    kv("label.drawing", "off"),
                ]),
                Control::Wifi => props.extend([
                    kv("update_freq", 15),
                    kv("icon", "󰖩"),
                    kv("icon.color", FG),
                    kv("label.drawing", "off"),
                    kv("label.padding_left", 8),
                    kv("label.padding_right", 0),
                ]),
                Control::Bluetooth => props.extend([
                    kv("update_freq", 180),
                    kv("icon", "󰂯"),
                    kv("icon.color", FG),
                    kv("label.drawing", "off"),
                ]),
                Control::Caffeine => {
                    props.extend([kv("update_freq", 30), kv("label.drawing", "off")])
                }
                Control::Tailscale | Control::ProtonVpn | Control::App(_) => {
                    props.extend([kv("update_freq", 30), kv("label.drawing", "off")]);
                    if icon.glyph.is_empty() {
                        let initial: String = icon.control.label().chars().take(1).collect();
                        props.extend([
                            kv("icon.font", &t.font_text),
                            kv("icon.y_offset", 0),
                            kv("icon", initial),
                        ]);
                    } else {
                        props.extend([
                            kv("icon.font", &t.font_brand),
                            kv("icon.y_offset", 0),
                            kv("icon", &icon.glyph),
                        ]);
                    }
                    props.push(kv("icon.color", MUTED));
                }
            }
            b.add_item(name, "right").set(name, props);
            if matches!(icon.control, Control::Connection | Control::Wifi) {
                b.subscribe(name, ["wifi_change"]);
            }
        }
        let names: Vec<&str> = env.tray.iter().map(|i| i.control.name()).collect();
        for c in &names {
            st.control(&mut b, c);
        }
        st.boxed(
            &mut b,
            "control_box",
            "right",
            names[0],
            names[names.len() - 1],
            &names,
        );
    }

    // The bell: toggles Notification Center and counts what arrived since the
    // last click. Polled: usernoted fires no event.
    if s.shown("notifications") {
        gaps.next(&mut b, &st, "sep.rbell");
        b.add_item("notifications", "right")
            .set(
                "notifications",
                [
                    kv("update_freq", freqs.notif),
                    kv("icon", "󰂚"),
                    kv("icon.color", FG),
                    kv("icon.padding_right", 0),
                    kv("label.drawing", "off"),
                    kv("label.padding_left", 8),
                    st.helper(),
                ],
            )
            .subscribe("notifications", ["system_woke", "mouse.clicked"]);
        st.boxed(
            &mut b,
            "notifications_box",
            "right",
            "notifications",
            "notifications",
            &["notifications"],
        );
    }

    // Volume: scroll adjusts, click mutes, double click opens Sound settings.
    if s.shown("volume") {
        gaps.next(&mut b, &st, "sep.rvol");
        b.add_item("volume", "right")
            .set(
                "volume",
                [
                    kv("icon", "󰕾"),
                    kv("icon.font", &t.font_icon_volume),
                    kv("icon.color", FG),
                    st.helper(),
                ],
            )
            .subscribe(
                "volume",
                ["volume_change", "mouse.scrolled", "mouse.clicked"],
            );
        st.boxed(
            &mut b,
            "volume_box",
            "right",
            "volume",
            "volume",
            &["volume"],
        );
    }

    // Microphone / camera in use: drawn only while something records. The
    // daemon watches CoreAudio and CoreMediaIO itself; mic_cam_change stays so
    // a `mic-cam --watch` agent left from a shell install still works. Its
    // spacer is its own, hidden with it: `gaps` only learns something is there.
    if s.shown("mic-cam") {
        let mut mc2 = st.iconbtn.clone();
        mc2.extend([
            kv("label.drawing", "off"),
            kv("icon", "󰕧"),
            kv("icon.color", FG),
            st.helper(),
        ]);
        let mut mc1 = st.iconbtn.clone();
        mc1.extend([kv("label.drawing", "off"), kv("updates", "on"), st.helper()]);
        mc1.extend(st.popupstyle.iter().cloned());
        b.add_event("mic_cam_change");
        if gaps.any {
            b.add_item("mic_cam.sep", "right")
                .set("mic_cam.sep", st.spacer.clone());
        }
        gaps.any = true;
        b.add_item("mic_cam.2", "right")
            .set("mic_cam.2", mc2)
            .subscribe(
                "mic_cam.2",
                ["mouse.entered", "mouse.exited", "mouse.clicked"],
            )
            .add_item("mic_cam.1", "right")
            .set("mic_cam.1", mc1)
            .subscribe(
                "mic_cam.1",
                [
                    "mic_cam_change",
                    "system_woke",
                    "mouse.entered",
                    "mouse.exited",
                    "mouse.exited.global",
                    "mouse.clicked",
                ],
            );
        st.boxed(
            &mut b,
            "mic_cam_box",
            "right",
            "mic_cam.1",
            "mic_cam.2",
            &["mic_cam.1", "mic_cam.2"],
        );
        b.set("/mic_cam.*/", ["drawing=off"]);
    }

    // System monitor, one look per variant: classic writes "CPU: 12% | RAM: …",
    // mini draws four bars. Added in reverse, so the visual order is CPU RAM
    // DISK NET.
    if s.show_stats && s.mini() {
        gaps.next(&mut b, &st, "sep.r2");
        // A bar: no text, a coloured background whose height the daemon sets.
        // The width comes from a blank icon of fixed icon.width.
        let statbar = |color: &str, freq: u32| {
            vec![
                kv("padding_left", STAT_BAR_GAP),
                kv("padding_right", 0),
                kv("icon", " "),
                kv("icon.width", STAT_BAR_W),
                kv("icon.padding_left", 0),
                kv("icon.padding_right", 0),
                kv("label.drawing", "off"),
                kv("background.drawing", "on"),
                kv("background.corner_radius", 1),
                kv("background.height", STAT_BAR_MIN),
                kv("background.y_offset", (STAT_BAR_MIN - STAT_BAR_MAX) / 2),
                kv("update_freq", freq),
                kv("background.color", color),
                st.helper(),
            ]
        };
        let mut items: Vec<&str> = Vec::new();
        if s.show_network {
            b.add_item("network", "right")
                .set("network", statbar(STAT_NET, freqs.stat));
            items.push("network");
        }
        b.add_item("disk", "right")
            .set("disk", statbar(STAT_DISK, 60))
            .add_item("ram", "right")
            .set("ram", statbar(STAT_RAM, 5))
            .add_item("cpu", "right")
            .set("cpu", statbar(STAT_CPU, freqs.stat));
        items.extend(["disk", "ram", "cpu"]);
        // items[0] is the rightmost bar: network, or disk without NET.
        st.boxed(&mut b, "stats_box", "right", "cpu", items[0], &items);
    } else if s.show_stats {
        gaps.next(&mut b, &st, "sep.r2");
        let idx = (t.font_size as usize).clamp(10, 16) - 10;
        let stat_w = STAT_WIDTHS[idx];
        let net_w = NET_WIDTHS[idx];
        // A grey "WORD:" prefix (icon) and a white value (label) in a cell as
        // wide as two figures, so nothing moves as the value changes.
        let statstyle = || {
            vec![
                kv("padding_left", 0),
                kv("padding_right", 0),
                kv("icon.font", &t.font_text),
                kv("icon.y_offset", 0),
                kv("icon.color", PREFIX),
                kv("icon.padding_left", 8),
                kv("icon.padding_right", 2),
                kv("label.padding_left", 3),
                kv("label.padding_right", 6),
                kv("label.width", 3 + stat_w + 6),
                kv("label.align", "left"),
            ]
        };
        // A thin "|" divider: a line, not text, so it keeps its own size.
        let vsep = || {
            vec![
                kv("icon", "|"),
                kv("icon.color", DIM),
                kv("icon.font", "SF Pro:Thin:14.0"),
                kv("icon.y_offset", 1),
                kv("padding_left", 0),
                kv("padding_right", 0),
                kv("icon.padding_left", 4),
                kv("icon.padding_right", 4),
                kv("label.drawing", "off"),
                kv("background.drawing", "off"),
            ]
        };
        let mut items: Vec<&str> = Vec::new();
        if s.show_network {
            // NET is the bare "<down> - <up>", no prefix; right-aligned in a
            // cell that holds "999 - 999".
            let mut net = statstyle();
            net.extend([
                kv("update_freq", freqs.stat),
                kv("icon.drawing", "off"),
                st.helper(),
                kv("label.padding_left", 8),
                kv("label.width", 8 + net_w),
                kv("label.align", "right"),
            ]);
            b.add_item("network", "right")
                .set("network", net)
                .add_item("statsep.3", "right")
                .set("statsep.3", vsep());
            items.extend(["network", "statsep.3"]);
        }
        let mut disk = statstyle();
        disk.extend([kv("update_freq", 60), kv("icon", "DISK:"), st.helper()]);
        b.add_item("disk", "right").set("disk", disk);
        // Without NET, DISK ends the box, and `boxed` takes its right padding.
        if !s.show_network {
            b.set("disk", [kv("label.width", 3 + stat_w)]);
        }
        let mut ram = statstyle();
        ram.extend([kv("update_freq", 5), kv("icon", "RAM:"), st.helper()]);
        let mut cpu = statstyle();
        cpu.extend([
            kv("update_freq", freqs.stat),
            kv("icon", "CPU:"),
            st.helper(),
        ]);
        b.add_item("statsep.2", "right")
            .set("statsep.2", vsep())
            .add_item("ram", "right")
            .set("ram", ram)
            .add_item("statsep.1", "right")
            .set("statsep.1", vsep())
            .add_item("cpu", "right")
            .set("cpu", cpu);
        items.extend(["disk", "statsep.2", "ram", "statsep.1", "cpu"]);
        st.boxed(&mut b, "stats_box", "right", "cpu", items[0], &items);
    }

    // Running VMs (mb_sys::vms), between the system monitor and clawd: how
    // many, in white; a click lists them, a right click acts on them all.
    // Polled: a VM coming up fires no event. Its spacer is its own, so
    // MINBAR_VMS=auto hides it with the item; `updates=on` keeps a hidden
    // item polling.
    if s.vms != "off" {
        if gaps.any {
            b.add_item("vms.sep", "right")
                .set("vms.sep", st.spacer.clone());
        }
        gaps.any = true;
        let mut props = vec![
            kv("update_freq", freqs.vms),
            kv("updates", "on"),
            kv("icon", crate::vms::VM_ICON),
            kv("icon.color", FG),
            kv("icon.padding_right", 0),
            kv("label.drawing", "off"),
            kv("label.padding_left", 8),
            st.helper(),
        ];
        props.extend(st.popupstyle.iter().cloned());
        b.add_item("vms", "right").set("vms", props).subscribe(
            "vms",
            [
                "system_woke",
                "mouse.entered",
                "mouse.exited",
                "mouse.exited.global",
                "mouse.clicked",
            ],
        );
        st.boxed(&mut b, "vms_box", "right", "vms", "vms", &["vms"]);
        if s.vms == "auto" {
            for item in [
                "vms",
                "vms_box",
                "vms_box.cap.l",
                "vms_box.cap.r",
                "vms.sep",
            ] {
                b.set(item, [kv("drawing", "off")]);
            }
        }
    }

    // ============================== clawd (clawd/, MINBAR_CLAWD) ============
    let mut clawd = None;
    if s.clawd {
        gaps.next(&mut b, &st, "sep.r3");
        let layout = mb_clawd::add_widget(&mut b, s, t, env.root, env.helper);
        // Its menu (clawd_menu.rs): a right click on any clawd, so their
        // mouse events come to the daemon, and the menu hangs from the one
        // clicked. Hero mode: the mascot.
        let menu_items: Vec<String> = if layout.mode == mb_clawd::Mode::Herd {
            layout
                .box_members
                .iter()
                .filter(|m| !m.starts_with('/'))
                .cloned()
                .collect()
        } else {
            vec!["clawd".to_string()]
        };
        for item in &menu_items {
            let mut props = st.popupstyle.clone();
            props.push(st.helper());
            b.set(item, props).subscribe(
                item,
                [
                    "mouse.entered",
                    "mouse.exited",
                    "mouse.exited.global",
                    "mouse.clicked",
                ],
            );
        }
        // The widget builds clawd_box without a right cap: a cap beyond the
        // rightmost member tops the sprite's own margin up to BOX_PAD (the
        // clawd ink ends CLAWD_INK_TRAIL px before its frame, then ITEM_PAD).
        // The bracket is rebuilt with the same name and members, so the
        // waiting glow still finds it. Herd mode only.
        const CLAWD_INK_TRAIL: i32 = 6;
        if layout.mode == mb_clawd::Mode::Herd {
            let mut cap = st.boxcap.clone();
            cap.push(kv(
                "icon.width",
                pad + BOX_LINE_W - CLAWD_INK_TRAIL - ITEM_PAD,
            ));
            let mut members = layout.box_members.clone();
            members.push("clawd_box.cap.r".into());
            let mut style = st.boxstyle.clone();
            style.push(kv("background.color", s.raw_or("CLAWD_BG", BOX_BG)));
            style.push(kv(
                "background.border_color",
                s.raw_or("CLAWD_BORDER", BOX_BORDER),
            ));
            b.add_item("clawd_box.cap.r", "right")
                .set("clawd_box.cap.r", cap)
                .move_item("clawd_box.cap.r", "before", "clawd.hibernate")
                .remove("clawd_box")
                .add_bracket("clawd_box", members)
                .set("clawd_box", style);
        }
        clawd = Some(layout);
    }

    // Force an initial render: every item with a helper gets a `forced` event.
    b.update();
    (b, clawd)
}
