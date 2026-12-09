//! clawd's pieces from the command line, for checking them against the shell
//! (run under SBAR_RECORD and a scratch HOME / XDG_CACHE_HOME):
//!
//!   clawd hook <state>          the Claude Code hook, JSON on stdin
//!   clawd ctl [args…]           `sketchybar-clawd`
//!   clawd widget [helper]       the rc's commands (sent to the bar), the layout on stdout
//!   clawd simulate <frames>     one render then N frames, one JSON array per line
//!   clawd daemon <seconds>      Clawd running on its thread, one event, then exit
//!   clawd stamp <pid>           the owner stamp of a pid
//!   clawd hooks-install <settings.json> <command>, hooks-remove <file>, hooks-status <file>

use std::path::PathBuf;
use std::sync::Arc;

fn root() -> PathBuf {
    match std::env::var_os("MINBAR_ROOT") {
        Some(p) => PathBuf::from(p),
        None => PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let rest = args.get(1..).unwrap_or(&[]).to_vec();
    let code = match args.first().map(String::as_str).unwrap_or("") {
        "hook" => mb_clawd::hook_main(&rest),
        "ctl" => mb_clawd::ctl_main(&rest),
        "widget" => {
            let s = mb_conf::Settings::load();
            let t = mb_conf::Theme::new(s.font_size);
            let mut b = sbar::Batch::new();
            let helper = rest
                .first()
                .cloned()
                .unwrap_or_else(|| "minbar.helper".into());
            let l = mb_clawd::add_widget(&mut b, &s, &t, &root(), &helper);
            sbar::Bar::new().apply(&b).expect("send");
            println!("{:?} {}", l.mode, l.box_members.join(" "));
            0
        }
        "simulate" => {
            let n = rest.first().and_then(|v| v.parse().ok()).unwrap_or(10);
            for b in mb_clawd::simulate(&mb_conf::Settings::load(), &root(), n) {
                println!("{}", serde_json::to_string(&b.args).unwrap());
            }
            0
        }
        "daemon" => {
            let secs: f64 = rest.first().and_then(|v| v.parse().ok()).unwrap_or(1.0);
            let c = mb_clawd::Clawd::start(
                Arc::new(sbar::Bar::new()),
                &mb_conf::Settings::load(),
                &root(),
            );
            let mut ev = sbar::Event::default();
            ev.set("NAME", "clawd");
            ev.set("SENDER", "claude_state");
            for _ in 0..5 {
                c.on_event(&ev);
            }
            std::thread::sleep(std::time::Duration::from_secs_f64(secs));
            0
        }
        "stamp" => {
            let pid = rest.first().and_then(|v| v.parse().ok()).unwrap_or(0);
            println!("{}", mb_clawd::procs::start_stamp(pid).unwrap_or_default());
            0
        }
        "hooks-install" | "hooks-remove" | "hooks-status" => {
            let path = std::path::PathBuf::from(rest.first().cloned().unwrap_or_default());
            let r = match args[0].as_str() {
                "hooks-install" => mb_clawd::hooks::install_at(
                    &path,
                    rest.get(1).map(String::as_str).unwrap_or(""),
                ),
                "hooks-remove" => mb_clawd::hooks::remove_at(&path),
                _ => {
                    println!(
                        "{}",
                        if mb_clawd::hooks::installed_at(&path) {
                            "installed"
                        } else {
                            "missing"
                        }
                    );
                    Ok(())
                }
            };
            match r {
                Ok(()) => 0,
                Err(e) => {
                    eprintln!("{e}");
                    1
                }
            }
        }
        _ => {
            eprintln!("clawd hook|ctl|widget|simulate|daemon|stamp|hooks-install|hooks-remove|hooks-status");
            64
        }
    };
    std::process::exit(code);
}
