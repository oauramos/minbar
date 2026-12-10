//! The control box (plugins/tray.sh and its controls): caffeine, the VPNs
//! (Tailscale, Proton VPN), bluetooth, wifi, the wired link, and apps whose
//! own menu bar icon the hidden macOS menu bar keeps out of sight (Nextcloud,
//! LocalSend). One contract for all: a right click opens a menu under the
//! icon, On / Off / Settings (tailscale: the admin console; an app: its
//! window), the current state ticked; a left click does nothing. Each control
//! is is_on / turn / settings / render, as in the shell.
//!
//! [`TRAY`] lists them in the bar's order; `MINBAR_TRAY` (and `minbar tray`)
//! picks the ones shown.

use std::process::{Command, Stdio};
use std::time::Duration;

use mb_conf::theme::{FG, MUTED, TRANSPARENT};
use sbar::{Bar, Batch, Event};

use crate::daemon::Daemon;
use crate::popup::RowAction;

/// An app the tray switches: on while it runs, started in the background,
/// asked to quit, its window opened by Settings.
#[derive(Debug, PartialEq, Eq)]
pub struct App {
    /// The bar item and `MINBAR_TRAY` name.
    pub name: &'static str,
    pub label: &'static str,
    pub bundle_id: &'static str,
    /// Its Simple Icons glyph.
    pub slug: &'static str,
}

/// File sync and nearby sharing: services one keeps running or not. Apps
/// that run a system service of their own (RustDesk) are left out: quitting
/// the app would not stop it.
pub const APPS: [App; 2] = [
    App {
        name: "nextcloud",
        label: "Nextcloud",
        bundle_id: "com.nextcloud.desktopclient",
        slug: "nextcloud",
    },
    App {
        name: "localsend",
        label: "LocalSend",
        bundle_id: "org.localsend.localsendApp",
        slug: "localsend",
    },
];

/// Proton VPN's app, and the provider of its VPN configuration.
const PROTON: &str = "ch.protonvpn.mac";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    Connection,
    Wifi,
    Bluetooth,
    Caffeine,
    Tailscale,
    ProtonVpn,
    App(&'static App),
}

/// Every tray icon, left to right on the bar.
pub const TRAY: [Control; 8] = [
    Control::App(&APPS[0]),
    Control::App(&APPS[1]),
    Control::Caffeine,
    Control::ProtonVpn,
    Control::Tailscale,
    Control::Bluetooth,
    Control::Wifi,
    Control::Connection,
];

/// caffeine.sh's own process: the toggle only ever stops this one.
const OURS: &str = "caffeinate -disu";

impl Control {
    pub fn from_name(item: &str) -> Option<Control> {
        TRAY.into_iter().find(|c| c.name() == item)
    }

    pub fn name(self) -> &'static str {
        match self {
            Control::Connection => "connection",
            Control::Wifi => "wifi",
            Control::Bluetooth => "bluetooth",
            Control::Caffeine => "caffeine",
            Control::Tailscale => "tailscale",
            Control::ProtonVpn => "protonvpn",
            Control::App(a) => a.name,
        }
    }

    /// What `minbar tray` calls it.
    pub fn label(self) -> &'static str {
        match self {
            Control::Connection => "Wired network",
            Control::Wifi => "Wi-Fi",
            Control::Bluetooth => "Bluetooth",
            Control::Caffeine => "Caffeine (keep awake)",
            Control::Tailscale => "Tailscale",
            Control::ProtonVpn => "Proton VPN",
            Control::App(a) => a.label,
        }
    }

    /// A brand drawn from Simple Icons, not a Nerd Font glyph.
    pub fn slug(self) -> Option<&'static str> {
        match self {
            Control::Tailscale => Some("tailscale"),
            Control::ProtonVpn => Some("protonvpn"),
            Control::App(a) => Some(a.slug),
            _ => None,
        }
    }

    /// Can it show on this Mac: the tool or the app is there. The wired link
    /// hides itself without a wired port. May block briefly (Launch Services).
    pub fn installed(self) -> bool {
        match self {
            Control::Tailscale => mb_sys::procs::has_command("tailscale"),
            Control::ProtonVpn => {
                mb_sys::apps::installed(PROTON) || mb_sys::vpn::service(PROTON).is_some()
            }
            Control::App(a) => mb_sys::apps::installed(a.bundle_id),
            _ => true,
        }
    }

    /// Is it on? May block (tailscale runs its CLI): off the daemon's loop.
    pub fn is_on(self) -> bool {
        match self {
            // On while any wired service is enabled.
            Control::Connection => wired_services().iter().any(|(on, _)| *on),
            Control::Wifi => wifi_iface()
                .and_then(|i| mb_sys::net::wifi_power(&i))
                .unwrap_or(false),
            Control::Bluetooth => bluetooth_on(),
            Control::Caffeine => !mb_sys::procs::pids_with_cmdline(OURS).is_empty(),
            Control::Tailscale => mb_sys::tailscale::running() == Some(true),
            Control::ProtonVpn => mb_sys::vpn::connected(PROTON) == Some(true),
            Control::App(a) => mb_sys::apps::running(a.bundle_id),
        }
    }

    /// Turn it on or off. Blocks until the tool returns.
    pub(crate) fn turn(self, on: bool) {
        match self {
            // Every wired service not already in that state.
            Control::Connection => {
                for (state, service) in wired_services() {
                    if state != on {
                        let _ = mb_sys::net::set_service_enabled(&service, on);
                    }
                }
            }
            Control::Wifi => {
                if let Some(i) = wifi_iface() {
                    let _ = mb_sys::net::set_wifi_power(&i, on);
                }
            }
            // Without the Bluetooth permission the switch fails: show where to
            // grant it instead of failing silently.
            Control::Bluetooth => {
                if !mb_sys::bluetooth::set_power(on) {
                    open(
                        "x-apple.systempreferences:com.apple.preference.security?Privacy_Bluetooth",
                    );
                }
            }
            // Its own caffeinate in its own session, so it outlives the bar;
            // wait up to half a second for it to show, so the render after
            // this sees it.
            Control::Caffeine => {
                if !on {
                    for pid in mb_sys::procs::pids_with_cmdline(OURS) {
                        // SAFETY: plain kill(2) on a pid we just listed.
                        unsafe { libc::kill(pid, libc::SIGTERM) };
                    }
                } else if !self.is_on() {
                    let _ = mb_sys::procs::spawn_detached(&["caffeinate", "-disu"]);
                    for _ in 0..5 {
                        if self.is_on() {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(100));
                    }
                }
            }
            Control::Tailscale => {
                mb_sys::tailscale::set(on);
            }
            // Without its VPN configuration (never connected on this Mac) the
            // app has to make it: open it.
            Control::ProtonVpn => {
                if !mb_sys::vpn::set(PROTON, on) && on {
                    mb_sys::apps::show(PROTON);
                }
            }
            Control::App(a) => {
                if on {
                    mb_sys::apps::launch(a.bundle_id);
                } else {
                    mb_sys::apps::quit(a.bundle_id);
                }
            }
        }
    }

    pub(crate) fn settings(self) {
        open(match self {
            Control::Connection => "x-apple.systempreferences:com.apple.Network-Settings.extension",
            Control::Wifi => "x-apple.systempreferences:com.apple.wifi-settings-extension",
            Control::Bluetooth => "x-apple.systempreferences:com.apple.BluetoothSettings",
            Control::Caffeine => "x-apple.systempreferences:com.apple.Battery-Settings.extension",
            Control::Tailscale => "https://login.tailscale.com/admin/machines",
            Control::ProtonVpn => {
                mb_sys::apps::show(PROTON);
                return;
            }
            Control::App(a) => {
                mb_sys::apps::show(a.bundle_id);
                return;
            }
        });
    }

    /// The item's look for the current state. May block (see is_on).
    pub(crate) fn render(self, show_wifi_name: bool) -> Batch {
        let mut b = Batch::new();
        let n = self.name();
        match self {
            // The wired link: hidden without a wired port; lit while one has
            // an IPv4 address.
            Control::Connection => {
                let wired = wired_ifaces();
                if wired.is_empty() {
                    b.set(n, props!["drawing=off"]);
                } else if wired.iter().any(|i| mb_sys::net::ipv4_address(i).is_some()) {
                    b.set(
                        n,
                        props![
                            "drawing=on",
                            "icon=󰒍",
                            format!("icon.color={FG}"),
                            "label.drawing=off"
                        ],
                    );
                } else {
                    b.set(
                        n,
                        props![
                            "drawing=on",
                            "icon=󰒎",
                            format!("icon.color={MUTED}"),
                            "label.drawing=off"
                        ],
                    );
                }
            }
            Control::Wifi => {
                if self.is_on() {
                    let name = if show_wifi_name {
                        wifi_iface().and_then(|i| mb_sys::net::wifi_ssid(&i))
                    } else {
                        None
                    };
                    match name {
                        Some(ssid) if !ssid.is_empty() => b.set(
                            n,
                            props![
                                "icon=󰖩",
                                format!("icon.color={FG}"),
                                format!("label={ssid}"),
                                "label.drawing=on"
                            ],
                        ),
                        _ => b.set(
                            n,
                            props!["icon=󰖩", format!("icon.color={FG}"), "label.drawing=off"],
                        ),
                    };
                } else {
                    b.set(
                        n,
                        props!["icon=󰖪", format!("icon.color={MUTED}"), "label.drawing=off"],
                    );
                }
            }
            Control::Bluetooth => {
                if self.is_on() {
                    b.set(n, props!["icon=󰂯", format!("icon.color={FG}")]);
                } else {
                    b.set(n, props!["icon=󰂲", format!("icon.color={MUTED}")]);
                }
            }
            Control::Caffeine => {
                if self.is_on() {
                    b.set(n, props!["icon=󰅶", format!("icon.color={FG}")]);
                } else {
                    b.set(n, props!["icon=󰛊", format!("icon.color={MUTED}")]);
                }
            }
            Control::Tailscale | Control::ProtonVpn | Control::App(_) => {
                let c = if self.is_on() { FG } else { MUTED };
                b.set(n, props![format!("icon.color={c}")]);
            }
        }
        b
    }
}

/// The hardware ports change when an adapter is plugged in, and listing them
/// through SystemConfiguration costs a few milliseconds: at the wired link's
/// 5 s poll that was most of what the daemon spent. They are listed again
/// after 30 s, so a new USB adapter shows within that.
const PORTS_TTL: Duration = Duration::from_secs(30);

struct Ports {
    at: std::time::Instant,
    wifi: Option<String>,
    wired: Vec<String>,
}

static PORTS: std::sync::Mutex<Option<Ports>> = std::sync::Mutex::new(None);

fn ports<R>(f: impl FnOnce(&Ports) -> R) -> R {
    let mut p = PORTS.lock().unwrap();
    if p.as_ref().is_none_or(|p| p.at.elapsed() > PORTS_TTL) {
        *p = Some(Ports {
            at: std::time::Instant::now(),
            wifi: mb_sys::net::wifi_interface(),
            wired: mb_sys::net::wired_interfaces(),
        });
    }
    f(p.as_ref().unwrap())
}

fn wifi_iface() -> Option<String> {
    ports(|p| p.wifi.clone())
}

fn wired_ifaces() -> Vec<String> {
    ports(|p| p.wired.clone())
}

/// The enabled state and name of every network service on a wired port.
fn wired_services() -> Vec<(bool, String)> {
    let wired = wired_ifaces();
    mb_sys::net::network_services()
        .into_iter()
        .filter(|s| !s.device.is_empty() && wired.contains(&s.device))
        .map(|s| (s.enabled, s.name))
        .collect()
}

/// blueutil's answer; without the Bluetooth grant, what System Information
/// says (slow, so only then).
fn bluetooth_on() -> bool {
    mb_sys::bluetooth::power()
        .or_else(mb_sys::bluetooth::power_from_system_profiler)
        .unwrap_or(false)
}

/// `open <url>`, waited for so no zombie is left.
pub(crate) fn open(url: &str) {
    let _ = Command::new("open")
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// `minbar toggle`: off when on, on when off, then redraw on `bar`.
pub fn toggle(bar: &Bar, item: &str) -> bool {
    let Some(c) = Control::from_name(item) else {
        return false;
    };
    let on = c.is_on();
    c.turn(!on);
    let show = mb_conf::Settings::load().show_wifi_name;
    let _ = bar.apply(&c.render(show));
    true
}

/// The CLI's `state_of`.
pub fn state(item: &str) -> String {
    match item {
        "caffeine" | "wifi" | "bluetooth" => {
            let on = Control::from_name(item).map(|c| c.is_on()).unwrap_or(false);
            (if on { "on" } else { "off" }).into()
        }
        "tailscale" => {
            if !mb_sys::procs::has_command("tailscale") {
                return "not installed".into();
            }
            mb_sys::tailscale::backend_state().unwrap_or_else(|| "unknown".into())
        }
        "protonvpn" => {
            if !Control::ProtonVpn.installed() {
                return "not installed".into();
            }
            mb_sys::vpn::status(PROTON).unwrap_or_else(|| "not set up (open the app once)".into())
        }
        "mute" | "volume" => {
            let v = mb_sys::audio::output_volume()
                .map(|v| v.to_string())
                .unwrap_or_else(|| "?".into());
            if mb_sys::audio::output_muted() == Some(true) {
                format!("muted ({v}%)")
            } else {
                format!("{v}%")
            }
        }
        n => match Control::from_name(n) {
            Some(c @ Control::App(_)) if !c.installed() => "not installed".into(),
            Some(c @ Control::App(_)) => (if c.is_on() { "running" } else { "not running" }).into(),
            _ => String::new(),
        },
    }
}

impl Daemon {
    pub(crate) fn on_control(&mut self, name: &str, ev: &Event) {
        let Some(c) = Control::from_name(name) else {
            return;
        };
        if ev.sender() == "mouse.clicked" {
            if ev.button() == "right" {
                self.tray_menu(c);
            }
            return;
        }
        self.render_control(c);
    }

    pub(crate) fn render_control(&mut self, c: Control) {
        let show = self.settings.show_wifi_name;
        self.spawn(move || c.render(show), |d, b| d.send(&b));
    }

    /// The right-click menu: On / Off / Settings, the current state ticked.
    /// A second right click closes it.
    fn tray_menu(&mut self, c: Control) {
        let name = c.name();
        if self.popup_is_open(name) {
            self.popup_close(name);
            return;
        }
        self.popup_start(name, name);
        self.spawn(move || c.is_on(), move |d, on| d.show_tray_menu(c, on));
    }

    fn show_tray_menu(&mut self, c: Control, on: bool) {
        let name = c.name();
        let state = if on { "on" } else { "off" };
        let mut b = Batch::new();
        b.remove(&format!("/{name}\\.row\\..*/"));
        self.forget_rows(&format!("{name}.row."));
        for (n, (verb, label)) in [("on", "On"), ("off", "Off"), ("settings", "Settings")]
            .into_iter()
            .enumerate()
        {
            let row = format!("{name}.row.{}", n + 1);
            let color = if verb == state { FG } else { TRANSPARENT };
            b.add_item(&row, &format!("popup.{name}"))
                .set(
                    &row,
                    [
                        "icon=󰄬".into(),
                        format!("icon.font={}", self.theme.font_icon),
                        format!("icon.color={color}"),
                        "icon.padding_left=10".into(),
                        "icon.padding_right=6".into(),
                        format!("label={label}"),
                        format!("label.font={}", self.theme.font_text),
                        format!("label.color={FG}"),
                        "label.padding_left=0".into(),
                        "label.padding_right=16".into(),
                        format!("mach_helper={}", self.helper),
                    ],
                )
                .subscribe(&row, ["mouse.entered", "mouse.exited", "mouse.clicked"]);
            self.rows.insert(
                row,
                RowAction::Tray {
                    item: name.to_string(),
                    verb: verb.to_string(),
                },
            );
        }
        b.set(name, ["popup.drawing=on"]);
        self.send(&b);
    }

    /// A menu row: close the menu, then act. A radio or a link takes a moment
    /// to settle, so the icon is drawn again two seconds later.
    pub(crate) fn tray_verb(&mut self, item: &str, verb: &str) {
        let Some(c) = Control::from_name(item) else {
            return;
        };
        self.popup_close(item);
        let show = self.settings.show_wifi_name;
        match verb {
            "on" | "off" => {
                let on = verb == "on";
                self.spawn(
                    move || {
                        c.turn(on);
                        c.render(show)
                    },
                    move |d, b| {
                        d.send(&b);
                        d.later(Duration::from_secs(2), move |d| d.render_control(c));
                    },
                );
            }
            "settings" => self.spawn(move || c.settings(), |_, _| {}),
            _ => {}
        }
    }
}
