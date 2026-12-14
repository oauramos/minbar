//! `minbar vms`: the virtual machines the bar's VM item counts, and what its
//! menus do to them (mb_sys::vms finds them, its managers' CLIs act).

use mb_conf::Settings;
use mb_sys::vms::{self, Verb, Vm};

use crate::common::{daemon_pid, die, note, sb, Exit, R};
use crate::prompt::{self, Choose};
use crate::tui::{action, Doctor};

fn now() -> u64 {
    mb_sys::clock::unix_now().max(0) as u64
}

/// The VMs running, then the ones MinBar can start.
fn all() -> (Vec<Vm>, Vec<Vm>) {
    let running = vms::running();
    let stopped = vms::stopped(&running);
    (running, stopped)
}

/// `running  19 d · 6.0 GB  pid 6802`, `stopped`.
fn state(vm: &Vm, now: u64, stale_hours: u64) -> String {
    if !vm.running() {
        return "stopped".into();
    }
    let mut s = format!(
        "running  {} · {}  pid {}",
        vms::human_uptime(vm.uptime(now)),
        vms::human_bytes(vm.memory),
        vm.pid
    );
    if vm.stale(now, stale_hours) {
        s += &format!("  (over {stale_hours} h)");
    }
    if !vm.kind.managed() {
        s += "  (counted only: use its app)";
    }
    s
}

pub fn list_text() -> String {
    let s = Settings::load();
    let (running, stopped) = all();
    let now = now();
    let mut out = String::new();
    for vm in running.iter().chain(stopped.iter()) {
        out += &format!(
            "{:<32} {:<26} {}\n",
            vm.id(),
            vm.label(),
            state(vm, now, s.vms_stale)
        );
    }
    let mem: u64 = running.iter().map(|v| v.memory).sum();
    out += &match running.len() {
        0 => "no VMs running\n".to_string(),
        n => format!("{n} running, {} in all\n", vms::human_bytes(mem)),
    };
    out
}

/// One line for `minbar status`: `1 running (Colima default, 19 d)`.
pub fn summary() -> String {
    let running = vms::running();
    if running.is_empty() {
        return "none running".into();
    }
    let now = now();
    let names: Vec<String> = running
        .iter()
        .map(|v| format!("{}, {}", v.label(), vms::human_uptime(v.uptime(now))))
        .collect();
    format!("{} running ({})", running.len(), names.join("; "))
}

/// `minbar doctor`: what runs, and a note when one has run past the limit.
pub fn doctor_vms(d: &mut Doctor, s: &Settings) {
    let running = vms::running();
    if running.is_empty() {
        d.ok("VMs: none running");
        return;
    }
    let now = now();
    let stale: Vec<&Vm> = running
        .iter()
        .filter(|v| v.stale(now, s.vms_stale))
        .collect();
    if stale.is_empty() {
        d.ok(format!("VMs: {}", summary()));
    } else {
        for v in stale {
            d.info(format!(
                "VM {} running for {} (minbar vms stop {})",
                v.label(),
                vms::human_uptime(v.uptime(now)),
                v.id()
            ));
        }
    }
}

/// A VM by its id, its label (any case) or its bare name when only one VM
/// has it.
fn find<'a>(q: &str, list: &'a [Vm]) -> Option<&'a Vm> {
    let ql = q.to_ascii_lowercase();
    list.iter()
        .find(|v| v.id() == q || v.label().to_ascii_lowercase() == ql)
        .or_else(|| {
            let by_name: Vec<&Vm> = list.iter().filter(|v| v.name == q).collect();
            (by_name.len() == 1).then(|| by_name[0])
        })
        .or_else(|| {
            list.iter()
                .find(|v| v.kind.label().to_ascii_lowercase() == ql)
        })
}

fn verb_of(word: &str) -> Option<Verb> {
    Some(match word {
        "stop" => Verb::Stop,
        "kill" => Verb::Kill,
        "restart" => Verb::Restart,
        "start" => Verb::Start,
        _ => return None,
    })
}

fn act(vm: &Vm, verb: Verb) -> R {
    match verb {
        Verb::Start => note(format!("starting {} (it takes a minute)", vm.label())),
        Verb::Restart => note(format!("restarting {}", vm.label())),
        _ => {}
    }
    match vms::act(vm, verb) {
        Ok(()) => {
            match verb {
                Verb::Stop => note(format!("{} stopped", vm.label())),
                Verb::Kill => note(format!("{} killed", vm.label())),
                _ => {}
            }
            Ok(())
        }
        Err(e) => die!("{}: {e}", vm.id()),
    }
}

pub fn do_vms(args: &[&str]) -> R {
    let a1 = args.first().copied().unwrap_or("");
    let a2 = args.get(1).copied().unwrap_or("");
    match a1 {
        "" | "list" => {
            print!("{}", list_text());
            Ok(())
        }
        "show" => {
            if !matches!(a2, "on" | "auto" | "off") {
                die!("vms show on|auto|off (always, only while one runs, never)");
            }
            let base = Settings::load_without_overrides().vms;
            let keep = (a2 != base).then_some(a2);
            if let Err(e) = mb_conf::write_override("MINBAR_VMS", keep) {
                die!("{}: {e}", mb_conf::layout_env().display());
            }
            if daemon_pid().is_some() {
                sb(&["--reload"])?;
            }
            note(format!("the VM item: {a2}"));
            Ok(())
        }
        "shell" => {
            let running = vms::running();
            let Some(vm) = find(a2, &running) else {
                die!("vms shell <vm>: no running VM '{a2}' (minbar vms)")
            };
            let pref = Settings::load().terminal;
            mb_bar::vms::open_shell(vm, &pref).map_err(|e| {
                eprintln!("minbar: {e}");
                Exit(1)
            })
        }
        word => {
            let Some(verb) = verb_of(word) else {
                die!("vms: unknown verb '{word}' (stop, restart, kill, start, shell, show)")
            };
            if a2.is_empty() {
                die!("vms {word} <vm|all> (minbar vms lists them)");
            }
            let (running, stopped) = all();
            if a2 == "all" {
                if verb == Verb::Start {
                    die!("vms start all: name the VM to start");
                }
                let managed: Vec<&Vm> = running.iter().filter(|v| v.kind.managed()).collect();
                if managed.is_empty() {
                    note("no running VM MinBar drives");
                }
                let mut failed = false;
                for vm in managed {
                    failed |= act(vm, verb).is_err();
                }
                return if failed { Err(Exit(1)) } else { Ok(()) };
            }
            let pool = if verb == Verb::Start {
                &stopped
            } else {
                &running
            };
            let Some(vm) = find(a2, pool) else {
                let what = if verb == Verb::Start {
                    "stopped"
                } else {
                    "running"
                };
                die!("vms {word}: no {what} VM '{a2}' (minbar vms)")
            };
            if !vm.kind.managed() {
                die!(
                    "{}: MinBar does not drive {}: use its app",
                    vm.id(),
                    vm.kind.label()
                );
            }
            act(vm, verb)
        }
    }
}

/// The interactive menu's "VMs": pick one, then what to do to it.
pub fn menu_vms() -> R {
    loop {
        let (running, stopped) = all();
        let s = Settings::load();
        let now = now();
        let list: Vec<&Vm> = running.iter().chain(stopped.iter()).collect();
        let mut rows: Vec<String> = list
            .iter()
            .map(|v| format!("{:<26} {}", v.label(), state(v, now, s.vms_stale)))
            .collect();
        if running.iter().any(|v| v.kind.managed()) {
            rows.push("Stop all".into());
            rows.push("Kill all".into());
        }
        if rows.is_empty() {
            rows.push("no VMs".into());
        }
        let header = "VMs — enter picks one  (esc: back)";
        let Ok(choice) = prompt::choose(header, &rows, Choose::default()) else {
            return Ok(());
        };
        let at = rows.iter().position(|r| *r == choice).unwrap_or(0);
        match (list.get(at), choice.as_str()) {
            (Some(vm), _) => menu_vm(vm),
            (None, "Stop all") => action(&["vms", "stop", "all"]),
            (None, "Kill all") => {
                if prompt::confirm("Kill every VM MinBar drives?") {
                    action(&["vms", "kill", "all"])
                }
            }
            _ => return Ok(()),
        }
    }
}

fn menu_vm(vm: &Vm) {
    let mut verbs: Vec<&str> = Vec::new();
    if vm.kind.managed() {
        if vm.running() {
            verbs.extend(["shell", "restart", "stop", "kill"]);
        } else {
            verbs.push("start");
        }
    }
    if verbs.is_empty() {
        note(format!(
            "{}: MinBar only counts it; use its app",
            vm.label()
        ));
        return;
    }
    let header = format!("{} — enter does it  (esc: back)", vm.label());
    let Ok(verb) = prompt::choose(&header, &verbs, Choose::default()) else {
        return;
    };
    if verb == "kill" && !prompt::confirm(&format!("Kill {}?", vm.label())) {
        return;
    }
    action(&["vms", &verb, &vm.id()]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use mb_sys::vms::Kind;

    fn vm(kind: Kind, name: &str) -> Vm {
        Vm {
            kind,
            name: name.into(),
            env: Vec::new(),
            pid: 1,
            started: 0,
            memory: 0,
        }
    }

    #[test]
    fn finds_by_id_label_or_name() {
        let list = [
            vm(Kind::Colima, "default"),
            vm(Kind::Lima, "dev"),
            vm(Kind::Docker, ""),
            vm(Kind::Lima, "default"),
        ];
        assert_eq!(find("colima:default", &list), Some(&list[0]));
        assert_eq!(find("lima dev", &list), Some(&list[1]));
        assert_eq!(find("dev", &list), Some(&list[1]));
        // Two VMs are called default: the name alone is not enough.
        assert_eq!(find("default", &list), None);
        assert_eq!(find("docker", &list), Some(&list[2]));
        assert_eq!(find("docker desktop", &list), Some(&list[2]));
        assert_eq!(find("nope", &list), None);
        assert_eq!(verb_of("kill"), Some(Verb::Kill));
        assert_eq!(verb_of("pause"), None);
    }
}
