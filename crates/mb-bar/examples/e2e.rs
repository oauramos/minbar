//! End to end, without the real bar: a fake SketchyBar (sbar::BarServer)
//! under a bar name of its own, the real `minbarrc` forking the real daemon
//! against it, events posted the way the bar posts them, and the commands the
//! daemon sends back printed per event.
//!
//!   cargo build -p mb-bar && cargo run -p mb-bar --example e2e -- target/debug/minbarrc
//!
//! Only events that read the system are sent: no click that mutes, switches a
//! radio, opens a menu or types a key.
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use sbar::{BarServer, Event, EventServer};

#[derive(Default)]
struct Fake {
    log: Vec<Vec<String>>,
    items: HashSet<String>,
    popup: HashMap<String, String>,
}

fn serve(server: BarServer, state: Arc<Mutex<Fake>>) {
    while let Some(req) = server.recv(None) {
        let mut st = state.lock().unwrap();
        let args = req.args.clone();
        // Track what a query needs: the items, and each popup's drawing.
        let mut i = 0;
        while i < args.len() {
            match args[i].as_str() {
                "--add" if i + 2 < args.len() => {
                    st.items.insert(args[i + 2].clone());
                }
                "--remove" if i + 1 < args.len() => {
                    let pat = args[i + 1]
                        .trim_matches('/')
                        .replace("\\.", ".")
                        .replace(".*", "");
                    st.items.retain(|n| !n.starts_with(&pat));
                }
                "--set" if i + 1 < args.len() => {
                    let item = args[i + 1].clone();
                    for a in args[i + 2..].iter().take_while(|a| !a.starts_with("--")) {
                        if let Some(v) = a.strip_prefix("popup.drawing=") {
                            st.popup.insert(item.clone(), v.to_string());
                        }
                    }
                }
                _ => {}
            }
            i += 1;
        }
        let answer = if args.first().map(String::as_str) == Some("--query") {
            let item = args.get(1).cloned().unwrap_or_default();
            if item == "bar" {
                serde_json::json!({ "items": st.items.iter().collect::<Vec<_>>() }).to_string()
            } else if st.items.contains(&item) {
                let d = st.popup.get(&item).cloned().unwrap_or_else(|| "off".into());
                serde_json::json!({ "name": item, "popup": { "drawing": d } }).to_string()
            } else {
                format!("[!] Query: Item not found '{item}'\n")
            }
        } else {
            String::new()
        };
        if args.first().map(String::as_str) != Some("--query") {
            st.log.push(args);
        }
        drop(st);
        req.reply(&answer);
    }
}

fn main() {
    let rc = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "target/debug/minbarrc".into());
    let bar = format!("minbar-e2e-{}", std::process::id());
    let work = std::env::temp_dir().join(&bar);
    std::fs::create_dir_all(work.join("home")).unwrap();
    std::fs::create_dir_all(work.join("tmp")).unwrap();
    let conf = work.join("minbar.conf");
    std::fs::write(
        &conf,
        std::env::var("E2E_CONF").unwrap_or_else(|_| "MINBAR_CLAWD=off\n".into()),
    )
    .unwrap();

    let state = Arc::new(Mutex::new(Fake::default()));
    let server = BarServer::register(&bar).expect("fake bar");
    let st = state.clone();
    std::thread::spawn(move || serve(server, st));

    let status = std::process::Command::new(&rc)
        .env("BAR_NAME", &bar)
        .env("MINBAR_E2E", "1")
        .env("HOME", work.join("home"))
        .env("MINBAR_CONF", &conf)
        .env("TMPDIR", work.join("tmp"))
        .env("MINBAR_ROOT", std::env::current_dir().unwrap())
        .status()
        .expect("run minbarrc");
    assert!(status.success(), "minbarrc exited {status}");
    // The daemon builds the bar in one message.
    for _ in 0..100 {
        if state.lock().unwrap().items.contains("minbar.daemon") {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let n = state.lock().unwrap().items.len();
    println!(
        "== load: {n} items, {} messages",
        state.lock().unwrap().log.len()
    );
    let helper = mb_bar::helper_name(&bar);

    let post = |vars: &[(&str, &str)], wait_ms: u64| {
        state.lock().unwrap().log.clear();
        let mut ev = Event::default();
        for (k, v) in vars {
            ev.set(k, v);
        }
        EventServer::post(&helper, &ev).expect("post");
        std::thread::sleep(Duration::from_millis(wait_ms));
        let log = std::mem::take(&mut state.lock().unwrap().log);
        let shown: Vec<String> = log.iter().map(|m| m.join(" ")).collect();
        println!(
            "== {:?}\n   {}",
            vars,
            if shown.is_empty() {
                "(nothing)".into()
            } else {
                shown.join("\n   ")
            }
        );
    };
    let forced = |name: &str| post(&[("NAME", name), ("SENDER", "forced")], 300);

    for item in [
        "clock",
        "cpu",
        "ram",
        "disk",
        "network",
        "battery",
        "notifications",
        "volume",
    ] {
        forced(item);
    }
    std::thread::sleep(Duration::from_secs(2));
    post(&[("NAME", "cpu"), ("SENDER", "routine")], 100);
    post(&[("NAME", "network"), ("SENDER", "routine")], 100);
    for item in ["connection", "wifi", "bluetooth", "caffeine", "tailscale"] {
        post(&[("NAME", item), ("SENDER", "forced")], 800);
    }
    post(&[("NAME", "mic_cam.1"), ("SENDER", "forced")], 300);
    post(
        &[("NAME", "menu_watcher"), ("SENDER", "front_app_switched")],
        500,
    );
    post(&[("NAME", "space.1"), ("SENDER", "forced")], 500);
    post(
        &[
            ("NAME", "space.3"),
            ("SENDER", "aerospace_workspace_change"),
            ("FOCUSED_WORKSPACE", "3"),
        ],
        100,
    );
    post(
        &[
            ("NAME", "volume"),
            ("SENDER", "volume_change"),
            ("INFO", "42"),
        ],
        100,
    );
    // The popup: right click opens On / Off / Settings, leaving closes it.
    post(
        &[
            ("NAME", "wifi"),
            ("SENDER", "mouse.clicked"),
            ("BUTTON", "right"),
        ],
        600,
    );
    post(&[("NAME", "wifi"), ("SENDER", "mouse.exited")], 100);
    post(&[("NAME", "wifi.row.2"), ("SENDER", "mouse.entered")], 600);
    post(&[("NAME", "wifi.row.2"), ("SENDER", "mouse.exited")], 600);
    post(
        &[
            ("NAME", "caffeine"),
            ("SENDER", "mouse.clicked"),
            ("BUTTON", "left"),
        ],
        200,
    );

    // Stop the daemon.
    if let Ok(pid) = std::fs::read_to_string(mb_bar::pid_file(&bar).to_string_lossy().replace(
        &std::env::temp_dir().to_string_lossy().to_string(),
        &format!("{}/", work.join("tmp").display()),
    )) {
        let _ = pid;
    }
    let pidfile = work.join("tmp").join(format!("minbar.{bar}.daemon.pid"));
    if let Ok(pid) = std::fs::read_to_string(&pidfile) {
        let pid: i32 = pid.trim().parse().unwrap_or(0);
        if pid > 1 {
            // SAFETY: the daemon this test started.
            unsafe { libc::kill(pid, libc::SIGTERM) };
            println!("== stopped daemon {pid}");
        }
    }
    let _ = std::fs::remove_dir_all(&work);
}
