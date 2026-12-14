//! The VM item: how many virtual machines run (Colima, Lima, Docker Desktop,
//! OrbStack, Podman, and whatever else Virtualization.framework or a VMM of
//! its own runs), orange once one has run past `MINBAR_VMS_STALE` hours.
//!
//! A click lists them, the stopped ones MinBar can start greyed below; a VM's
//! row opens its actions in the same menu (Shell, Restart, Stop, Kill, or
//! Start; Open app for the ones MinBar only counts). A right click acts on
//! them all: Stop all, Restart all, Kill all, the memory they take, and
//! whether the item shows only while one runs. Stop, Restart and Kill ask
//! first: the row turns into the question, and a second click within three
//! seconds does it.
//!
//! Finding them reads processes only (mb_sys::vms); acting runs the
//! manager's CLI on a thread of its own, then the item is polled every few
//! seconds until it settles.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use mb_conf::theme::{DIM, FG, MUTED, RED, TRANSPARENT, WARN};
use mb_sys::vms::{self, Verb, Vm};
use sbar::{Batch, Event};

use crate::daemon::Daemon;
use crate::popup::RowAction;

/// nf-cod-vm, the item's glyph.
pub(crate) const VM_ICON: &str = "\u{ea7a}";
const ICON_SHELL: &str = "\u{f018d}"; // md-console
const ICON_RESTART: &str = "\u{f0453}"; // md-reload
const ICON_STOP: &str = "\u{f04db}"; // md-stop
const ICON_KILL: &str = "\u{f068c}"; // md-skull
const ICON_START: &str = "\u{f040a}"; // md-play
const ICON_OPEN: &str = "\u{f03cc}"; // md-open_in_new
const ICON_BACK: &str = "\u{f004d}"; // md-arrow_left
const ICON_CHECK: &str = "\u{f012c}"; // md-check

/// How long an armed row waits for its second click.
const ARM_WINDOW: Duration = Duration::from_secs(3);
/// After an action: poll every FOLLOW_EVERY, FOLLOW_TICKS times (two minutes:
/// a Colima start takes about one).
const FOLLOW_EVERY: Duration = Duration::from_secs(3);
const FOLLOW_TICKS: u32 = 40;

/// What a row of the VM menu does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum VmVerb {
    /// A VM's row in the list: its actions.
    Open,
    /// Back to the list.
    Back,
    Shell,
    /// Its app.
    Show,
    Act(Verb),
    /// Stop, Restart or Kill every VM MinBar drives.
    All(Verb),
    /// `MINBAR_VMS` between on and auto.
    ToggleAuto,
}

/// Which menu the popup shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum View {
    List,
    Actions(String),
    Bulk,
}

#[derive(Default)]
pub(crate) struct VmState {
    pub running: Vec<Vm>,
    pub stopped: Vec<Vm>,
    /// The popup's menu while it is open.
    pub view: Option<View>,
    /// Actions under way, by VM id: the verb and when it was asked.
    pub busy: HashMap<String, (Verb, i64)>,
    scanning: bool,
    follow: u32,
    /// The item's batch last sent, so an unchanged poll sends nothing.
    drawn: Vec<String>,
}

struct Row {
    icon: String,
    brand: bool,
    icon_color: &'static str,
    label: String,
    label_color: &'static str,
    action: RowAction,
}

impl Row {
    fn new(icon: &str, label: impl Into<String>, action: RowAction) -> Row {
        Row {
            icon: icon.to_string(),
            brand: false,
            icon_color: FG,
            label: label.into(),
            label_color: FG,
            action,
        }
    }

    fn color(mut self, c: &'static str) -> Row {
        self.icon_color = c;
        self.label_color = c;
        self
    }

    fn inert(label: impl Into<String>, color: &'static str) -> Row {
        Row::new(" ", label, RowAction::Inert).color(color)
    }
}

fn now() -> i64 {
    mb_sys::clock::unix_now()
}

/// `stopping…`, `starting…`
fn busy_text(v: Verb) -> &'static str {
    match v {
        Verb::Stop => "stopping…",
        Verb::Kill => "killing…",
        Verb::Restart => "restarting…",
        Verb::Start => "starting…",
    }
}

/// The item's look for `running` VMs: the count, and its colour.
fn item_look(running: &[Vm], now: i64, stale_hours: u64) -> Vec<String> {
    let n = running.len();
    let stale = running
        .iter()
        .any(|v| v.stale(now.max(0) as u64, stale_hours));
    let color = match n {
        0 => MUTED,
        _ if stale => WARN,
        _ => FG,
    };
    let mut p = vec![
        format!("icon.color={color}"),
        format!("label.color={color}"),
    ];
    match n {
        0 => p.push("label.drawing=off".into()),
        1..=99 => p.extend(["label.drawing=on".into(), format!("label={n}")]),
        _ => p.extend(["label.drawing=on".into(), "label=...".into()]),
    }
    p
}

/// The item's batch: its look, and under `auto` (`mode`) whether it, its box
/// and its spacer are drawn: while a VM runs, or while its menu is open.
fn item_batch(running: &[Vm], now: i64, stale_hours: u64, mode: &str, menu_open: bool) -> Batch {
    let mut b = Batch::new();
    b.set("vms", item_look(running, now, stale_hours));
    if mode == "auto" {
        let on = !running.is_empty() || menu_open;
        let draw = format!("drawing={}", if on { "on" } else { "off" });
        for item in [
            "vms",
            "vms_box",
            "vms_box.cap.l",
            "vms_box.cap.r",
            "vms.sep",
        ] {
            b.set(item, [draw.clone()]);
        }
    }
    b
}

impl Daemon {
    pub(crate) fn on_vms(&mut self, ev: &Event) {
        if ev.sender() != "mouse.clicked" {
            self.poll_vms();
            return;
        }
        let right = ev.button() == "right";
        let open = self.popup_is_open("vms");
        // The same button again closes it; the other one switches menus.
        let same = match &self.vm.view {
            Some(View::Bulk) => right,
            Some(_) => !right,
            None => false,
        };
        if open && same {
            self.popup_close("vms");
            return;
        }
        if !open {
            self.popup_start("vms", "vms");
        }
        self.vm.view = Some(if right { View::Bulk } else { View::List });
        let want_stopped = !right;
        self.spawn(
            move || {
                let r = vms::running();
                let s = if want_stopped {
                    vms::stopped(&r)
                } else {
                    Vec::new()
                };
                (r, s)
            },
            move |d, (r, s)| {
                d.vm.running = r;
                if want_stopped {
                    d.vm.stopped = s;
                }
                d.settle_busy();
                d.draw_vms();
                d.draw_vm_popup();
            },
        );
    }

    /// Look again (the item's timer, a wake, an action's follow-up).
    fn poll_vms(&mut self) {
        if self.vm.scanning {
            return;
        }
        self.vm.scanning = true;
        let list = matches!(self.vm.view, Some(View::List) | Some(View::Actions(_)));
        self.spawn(
            move || {
                let r = vms::running();
                let s = if list { vms::stopped(&r) } else { Vec::new() };
                (r, s)
            },
            move |d, (r, s)| {
                d.vm.scanning = false;
                let ids = |v: &[Vm]| v.iter().map(Vm::id).collect::<Vec<_>>();
                let changed = ids(&r) != ids(&d.vm.running) || !d.vm.busy.is_empty();
                d.vm.running = r;
                if list {
                    d.vm.stopped = s;
                }
                d.settle_busy();
                d.draw_vms();
                // An open menu follows, unless a row is waiting for its
                // second click.
                let armed = d.armed.keys().any(|k| k.starts_with("vms.row."));
                if changed && d.vm.view.is_some() && !armed {
                    d.draw_vm_popup();
                }
            },
        );
    }

    /// Forget the actions that are done: a stop once the VM is gone, a start
    /// once it runs, a restart once it runs again.
    fn settle_busy(&mut self) {
        let running = &self.vm.running;
        self.vm.busy.retain(|id, (verb, at)| {
            let vm = running.iter().find(|v| v.id() == *id);
            match verb {
                Verb::Stop | Verb::Kill => vm.is_some(),
                Verb::Start => vm.is_none(),
                Verb::Restart => vm.is_none_or(|v| (v.started as i64) < *at),
            }
        });
    }

    fn draw_vms(&mut self) {
        let b = item_batch(
            &self.vm.running,
            now(),
            self.settings.vms_stale,
            &self.settings.vms,
            self.vm.view.is_some(),
        );
        if b.args == self.vm.drawn {
            return;
        }
        self.vm.drawn = b.args.clone();
        self.send(&b);
    }

    /// The menu closed (popup_close): an `auto` item with no VM goes.
    pub(crate) fn vm_popup_closed(&mut self) {
        self.vm.view = None;
        self.draw_vms();
    }

    fn vm_find(&self, id: &str) -> Option<Vm> {
        self.vm
            .running
            .iter()
            .chain(self.vm.stopped.iter())
            .find(|v| v.id() == id)
            .cloned()
    }

    /// The VM's row text: `Colima default   19 d · 6.0 GB`.
    fn vm_line(&self, vm: &Vm, now: i64) -> String {
        if let Some((verb, _)) = self.vm.busy.get(&vm.id()) {
            return format!("{}   {}", vm.label(), busy_text(*verb));
        }
        if !vm.running() {
            return format!("{}   stopped", vm.label());
        }
        format!(
            "{}   {} · {}",
            vm.label(),
            vms::human_uptime(vm.uptime(now.max(0) as u64)),
            vms::human_bytes(vm.memory)
        )
    }

    fn vm_glyph(&self, vm: &Vm) -> (String, bool) {
        let root = mb_conf::minbar_root();
        match vm.kind.slug().and_then(|s| mb_conf::si_glyph(&root, s)) {
            Some(g) if !g.is_empty() => (g, true),
            _ => (VM_ICON.to_string(), false),
        }
    }

    fn vm_list_rows(&self) -> Vec<Row> {
        let now = now();
        let mut rows = Vec::new();
        for vm in self.vm.running.iter().chain(self.vm.stopped.iter()) {
            let (icon, brand) = self.vm_glyph(vm);
            let color = if !vm.running() {
                MUTED
            } else if vm.stale(now.max(0) as u64, self.settings.vms_stale) {
                WARN
            } else {
                FG
            };
            let mut r = Row::new(
                &icon,
                self.vm_line(vm, now),
                RowAction::Vm {
                    id: vm.id(),
                    verb: VmVerb::Open,
                },
            )
            .color(color);
            r.brand = brand;
            rows.push(r);
        }
        if rows.is_empty() {
            rows.push(Row::inert("No VMs", MUTED));
        }
        rows
    }

    fn vm_action_rows(&self, id: &str) -> Vec<Row> {
        let back = Row::new(
            ICON_BACK,
            "Back",
            RowAction::Vm {
                id: id.to_string(),
                verb: VmVerb::Back,
            },
        )
        .color(MUTED);
        let Some(vm) = self.vm_find(id) else {
            return vec![back, Row::inert("gone", MUTED)];
        };
        let act = |icon: &str, label: &str, verb: VmVerb| {
            Row::new(
                icon,
                label,
                RowAction::Vm {
                    id: id.to_string(),
                    verb,
                },
            )
        };
        let (icon, brand) = self.vm_glyph(&vm);
        let mut head = Row::inert(self.vm_line(&vm, now()), FG);
        head.icon = icon;
        head.brand = brand;
        let mut rows = vec![head, back];
        if self.vm.busy.contains_key(id) {
            return rows;
        }
        let app = vm.kind.bundle_id().is_some();
        match (vm.running(), vm.kind.managed()) {
            (true, true) => {
                rows.push(act(ICON_SHELL, "Shell", VmVerb::Shell));
                rows.push(act(ICON_RESTART, "Restart", VmVerb::Act(Verb::Restart)));
                rows.push(act(ICON_STOP, "Stop", VmVerb::Act(Verb::Stop)));
                rows.push(act(ICON_KILL, "Kill", VmVerb::Act(Verb::Kill)).color(RED));
            }
            (false, true) => rows.push(act(ICON_START, "Start", VmVerb::Act(Verb::Start))),
            _ => {}
        }
        if app {
            rows.push(act(ICON_OPEN, "Open app", VmVerb::Show));
        } else if !vm.kind.managed() {
            rows.push(Row::inert("MinBar only counts it", MUTED));
        }
        rows
    }

    fn vm_bulk_rows(&self) -> Vec<Row> {
        let running = &self.vm.running;
        let mem: u64 = running.iter().map(|v| v.memory).sum();
        let n = running.len();
        let mut rows = vec![if n == 0 {
            Row::inert("No VMs running", MUTED)
        } else {
            Row::inert(
                format!(
                    "{n} VM{} running · {}",
                    if n == 1 { "" } else { "s" },
                    vms::human_bytes(mem)
                ),
                FG,
            )
        }];
        let managed = running.iter().filter(|v| v.kind.managed()).count();
        if managed > 0 {
            let all = |icon: &str, label: &str, verb: Verb| {
                Row::new(
                    icon,
                    label,
                    RowAction::Vm {
                        id: String::new(),
                        verb: VmVerb::All(verb),
                    },
                )
            };
            rows.push(all(ICON_STOP, "Stop all", Verb::Stop));
            rows.push(all(ICON_RESTART, "Restart all", Verb::Restart));
            rows.push(all(ICON_KILL, "Kill all", Verb::Kill).color(RED));
            for v in running.iter().filter(|v| !v.kind.managed()) {
                rows.push(Row::inert(format!("{} not included", v.label()), DIM));
            }
        }
        let auto = self.settings.vms == "auto";
        rows.push(
            Row::new(
                ICON_CHECK,
                "Show only while running",
                RowAction::Vm {
                    id: String::new(),
                    verb: VmVerb::ToggleAuto,
                },
            )
            .color(FG),
        );
        if !auto {
            rows.last_mut().unwrap().icon_color = TRANSPARENT;
        }
        rows
    }

    /// Fill the popup with the menu `view` asks for.
    pub(crate) fn draw_vm_popup(&mut self) {
        let Some(view) = self.vm.view.clone() else {
            return;
        };
        let rows = match &view {
            View::List => self.vm_list_rows(),
            View::Actions(id) => self.vm_action_rows(id),
            View::Bulk => self.vm_bulk_rows(),
        };
        let mut b = Batch::new();
        b.remove("/vms\\.row\\..*/");
        self.forget_rows("vms.row.");
        self.armed.retain(|k, _| !k.starts_with("vms.row."));
        for (i, r) in rows.into_iter().enumerate() {
            let name = format!("vms.row.{}", i + 1);
            let font = if r.brand {
                &self.theme.font_brand
            } else {
                &self.theme.font_icon
            };
            b.add_item(&name, "popup.vms")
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
        b.set("vms", ["popup.drawing=on"]);
        self.send(&b);
    }

    /// A row of the VM menu was clicked.
    pub(crate) fn vm_row(&mut self, row: &str, id: String, verb: VmVerb) {
        match verb {
            VmVerb::Open => {
                self.vm.view = Some(View::Actions(id));
                self.draw_vm_popup();
            }
            VmVerb::Back => {
                self.vm.view = Some(View::List);
                self.draw_vm_popup();
            }
            VmVerb::Shell => {
                self.popup_close("vms");
                if let Some(vm) = self.vm_find(&id) {
                    let pref = self.settings.terminal.clone();
                    self.spawn(
                        move || open_shell(&vm, &pref),
                        |_, r| {
                            if let Err(e) = r {
                                eprintln!("minbar: shell: {e}");
                            }
                        },
                    );
                }
            }
            VmVerb::Show => {
                self.popup_close("vms");
                if let Some(vm) = self.vm_find(&id) {
                    self.spawn(move || vms::show(&vm), |_, _| {});
                }
            }
            VmVerb::Act(Verb::Start) => self.vm_run(vec![id], Verb::Start),
            VmVerb::Act(v) => {
                let Some(vm) = self.vm_find(&id) else { return };
                let q = format!("{} {}?", v.label(), vm.label());
                self.arm(row, q, v, move |d| d.vm_run(vec![id], v));
            }
            VmVerb::All(v) => {
                let ids: Vec<String> = self
                    .vm
                    .running
                    .iter()
                    .filter(|v| v.kind.managed())
                    .map(Vm::id)
                    .collect();
                let n = ids.len();
                let q = format!("{} {n} VM{}?", v.label(), if n == 1 { "" } else { "s" });
                self.arm(row, q, v, move |d| d.vm_run(ids, v));
            }
            VmVerb::ToggleAuto => {
                self.popup_close("vms");
                let next = if self.settings.vms == "auto" {
                    "on"
                } else {
                    "auto"
                };
                let base = mb_conf::Settings::load_without_overrides().vms;
                let keep = (next != base).then_some(next);
                if let Err(e) = mb_conf::write_override("MINBAR_VMS", keep) {
                    eprintln!("minbar: layout.env: {e}");
                    return;
                }
                // The rc builds the item again, under a new daemon.
                let _ = self.bar.request_timeout(&["--reload"], 2000);
            }
        }
    }

    /// The first click turns `row` into `question`; a second one within
    /// ARM_WINDOW runs `then`. Left alone, the menu comes back as it was.
    fn arm(
        &mut self,
        row: &str,
        question: String,
        verb: Verb,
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
        self.armed.insert(row.to_string(), (token, Instant::now()));
        let color = if verb == Verb::Kill { RED } else { WARN };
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
                d.draw_vm_popup();
            }
        });
    }

    /// Do `verb` to the VMs `ids`, one after the other on a thread, then
    /// follow them until they settle.
    fn vm_run(&mut self, ids: Vec<String>, verb: Verb) {
        let list: Vec<Vm> = ids.iter().filter_map(|id| self.vm_find(id)).collect();
        if list.is_empty() {
            return;
        }
        let at = now();
        for vm in &list {
            self.vm.busy.insert(vm.id(), (verb, at));
        }
        self.popup_close("vms");
        self.spawn(
            move || {
                list.iter()
                    .map(|vm| (vm.id(), vms::act(vm, verb)))
                    .collect::<Vec<_>>()
            },
            move |d, results| {
                for (id, r) in results {
                    if let Err(e) = r {
                        eprintln!("minbar: {} {id}: {e}", verb.label());
                        d.vm.busy.remove(&id);
                    }
                }
                d.vm_follow();
            },
        );
        self.vm_follow();
    }

    /// Poll every FOLLOW_EVERY for a while: a VM takes its time to go or come.
    fn vm_follow(&mut self) {
        let ticking = self.vm.follow > 0;
        self.vm.follow = FOLLOW_TICKS;
        if !ticking {
            self.later(FOLLOW_EVERY, Daemon::vm_follow_tick);
        }
    }

    fn vm_follow_tick(&mut self) {
        self.vm.follow = self.vm.follow.saturating_sub(1);
        if self.vm.follow == 0 {
            // Whatever has not settled by now is not coming.
            self.vm.busy.clear();
        }
        self.poll_vms();
        if self.vm.follow > 0 {
            self.later(FOLLOW_EVERY, Daemon::vm_follow_tick);
        }
    }
}

// ---------------------------------------------------------------- the shell

/// Herdr's server answers: a tab can open there.
fn herdr_ready(herdr: &str) -> bool {
    std::process::Command::new(herdr)
        .args(["status", "server"])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains("status: running"))
}

const GHOSTTY: &str = "com.mitchellh.ghostty";

/// Open a terminal running `vm`'s shell: a Herdr tab, a Ghostty window or a
/// Terminal window, as `pref` (`MINBAR_TERMINAL`) says; `auto` takes the
/// first of the three this Mac has (Herdr: its server running).
pub fn open_shell(vm: &Vm, pref: &str) -> Result<(), String> {
    let cmd = vms::shell_command(vm)
        .ok_or_else(|| format!("{} has no shell MinBar knows", vm.label()))?;
    let herdr = mb_sys::procs::which("herdr").map(|p| p.to_string_lossy().into_owned());
    let pick = match pref {
        "herdr" | "ghostty" | "terminal" => pref,
        _ if herdr.as_deref().is_some_and(herdr_ready) => "herdr",
        _ if mb_sys::apps::installed(GHOSTTY) => "ghostty",
        _ => "terminal",
    };
    match pick {
        "herdr" => {
            let herdr = herdr.ok_or("herdr not found on PATH")?;
            let home = mb_conf::home();
            let out = std::process::Command::new(&herdr)
                .args(["tab", "create", "--label", &vm.label(), "--focus", "--cwd"])
                .arg(&home)
                .stdin(std::process::Stdio::null())
                .output()
                .map_err(|e| format!("herdr: {e}"))?;
            let v: serde_json::Value = serde_json::from_slice(&out.stdout)
                .map_err(|_| "herdr: no tab created".to_string())?;
            let pane = v["result"]["root_pane"]["pane_id"]
                .as_str()
                .ok_or("herdr: no pane in the new tab")?;
            let ok = std::process::Command::new(&herdr)
                .args(["pane", "run", pane, &cmd])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .status()
                .is_ok_and(|s| s.success());
            ok.then_some(())
                .ok_or_else(|| "herdr: pane run failed".into())
        }
        "ghostty" => {
            // A login shell, so the manager's CLI is on its PATH.
            let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".into());
            let ok = std::process::Command::new("/usr/bin/open")
                .args(["-na", "Ghostty", "--args", "-e", &shell, "-l", "-c", &cmd])
                .status()
                .is_ok_and(|s| s.success());
            ok.then_some(())
                .ok_or_else(|| "Ghostty did not open".into())
        }
        _ => {
            // A .command file opens in Terminal and runs.
            let file = mb_conf::tmp_dir().join(format!(
                "minbar-shell-{}.command",
                vm.id().replace([':', '/', ' '], "-")
            ));
            let script = format!("#!/bin/zsh -l\n{cmd}\n");
            std::fs::write(&file, script).map_err(|e| format!("{}: {e}", file.display()))?;
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755));
            let ok = std::process::Command::new("/usr/bin/open")
                .arg(&file)
                .status()
                .is_ok_and(|s| s.success());
            ok.then_some(())
                .ok_or_else(|| "Terminal did not open".into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mb_sys::vms::Kind;

    fn vm(kind: Kind, started: u64) -> Vm {
        Vm {
            kind,
            name: "default".into(),
            env: Vec::new(),
            pid: 7,
            started,
            memory: 1 << 30,
        }
    }

    #[test]
    fn auto_shows_the_item_while_a_vm_runs() {
        let drawing = |b: &Batch| -> Vec<String> {
            b.args
                .iter()
                .filter(|a| a.starts_with("drawing="))
                .cloned()
                .collect()
        };
        let one = [vm(Kind::Colima, 0)];
        // `on`: never hidden.
        assert!(drawing(&item_batch(&[], 0, 12, "on", false)).is_empty());
        // `auto`: off with no VM, on with one, on while the menu is open.
        let off = item_batch(&[], 0, 12, "auto", false);
        assert_eq!(drawing(&off), vec!["drawing=off".to_string(); 5]);
        assert!(off.args.iter().any(|a| a == "vms.sep"));
        assert_eq!(
            drawing(&item_batch(&one, 0, 12, "auto", false)),
            vec!["drawing=on".to_string(); 5]
        );
        assert_eq!(
            drawing(&item_batch(&[], 0, 12, "auto", true)),
            vec!["drawing=on".to_string(); 5]
        );
    }

    #[test]
    fn the_item_counts_and_warns() {
        assert_eq!(
            item_look(&[], 100, 12),
            [
                format!("icon.color={MUTED}"),
                format!("label.color={MUTED}"),
                "label.drawing=off".into()
            ]
        );
        let now = 1_000_000;
        let fresh = vm(Kind::Colima, now - 3600);
        let old = vm(Kind::Lima, now - 13 * 3600);
        let look = item_look(std::slice::from_ref(&fresh), now as i64, 12);
        assert_eq!(look[0], format!("icon.color={FG}"));
        assert_eq!(look[3], "label=1");
        let look = item_look(&[fresh.clone(), old.clone()], now as i64, 12);
        assert_eq!(look[0], format!("icon.color={WARN}"));
        assert_eq!(look[3], "label=2");
        // MINBAR_VMS_STALE=0: never orange.
        assert_eq!(
            item_look(&[old], now as i64, 0)[0],
            format!("icon.color={FG}")
        );
        let many: Vec<Vm> = (0..120).map(|_| fresh.clone()).collect();
        assert_eq!(item_look(&many, now as i64, 12)[3], "label=...");
    }
}
