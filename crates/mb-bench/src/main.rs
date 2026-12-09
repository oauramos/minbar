//! minbar-bench: what MinBar costs the machine, measured the same way for the
//! shell bar and the Rust one.
//!
//! The kernel accounts every process to a coalition, and a process's children
//! join its own. MinBar.app's coalition therefore holds SketchyBar, every
//! plugin script it ever ran (bash, awk, vm_stat… long gone), and the daemon
//! (Rust) or clawd's animation loops (shell). Its counters (CPU time, tasks
//! started, energy, wakeups) are readable without root, so each measure is a
//! delta of those counters over a window. The helper launchd agents
//! (menubar-alpha, mic-cam --watch, workspaces.sh watch) have coalitions of
//! their own and are added in.
//!
//!   minbar-bench steady  [--seconds N] [--label L] [--out FILE]
//!   minbar-bench storm   --event E [--count N] [--gap-ms MS] [--var K=V]… [--label L] [--out FILE]
//!   minbar-bench hook    --runs N [--label L] [--out FILE] -- CMD ARG…
//!   minbar-bench reload  [--runs N] [--label L] [--out FILE]
//!   minbar-bench report  FILE
//!   minbar-bench show

use std::collections::BTreeMap;
use std::io::Write;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

// ---------------------------------------------------------------- kernel ---

#[repr(C)]
#[derive(Default)]
struct PidCoalitionInfo {
    coalition_id: [u64; 2],
    reserved: [u64; 3],
}

/// rusage_info_v4's leading fields (sys/resource.h).
#[repr(C)]
struct RusageInfoV4 {
    uuid: [u8; 16],
    user_time: u64,
    system_time: u64,
    pkg_idle_wkups: u64,
    interrupt_wkups: u64,
    pageins: u64,
    wired_size: u64,
    resident_size: u64,
    phys_footprint: u64,
    rest: [u64; 64],
}

const PROC_PIDCOALITIONINFO: i32 = 20;
const RUSAGE_INFO_V4: i32 = 4;

extern "C" {
    fn proc_pidinfo(pid: i32, flavor: i32, arg: u64, buffer: *mut libc::c_void, size: i32) -> i32;
    fn proc_listallpids(buffer: *mut libc::c_void, size: i32) -> i32;
    fn proc_pidpath(pid: i32, buffer: *mut libc::c_void, size: u32) -> i32;
    fn proc_pid_rusage(pid: i32, flavor: i32, buffer: *mut libc::c_void) -> i32;
    fn coalition_info_resource_usage(cid: u64, cru: *mut libc::c_void, sz: usize) -> i32;
    fn mach_timebase_info(info: *mut [u32; 2]) -> i32;
}

/// coalition_resource_usage's first fields, stable across macOS releases.
#[derive(Clone, Copy, Debug, Default)]
struct Usage {
    tasks_started: u64,
    cpu_ns: u64,
    interrupt_wakeups: u64,
    idle_wakeups: u64,
    energy_nj: u64,
}

impl std::ops::Sub for Usage {
    type Output = Usage;
    fn sub(self, o: Usage) -> Usage {
        Usage {
            tasks_started: self.tasks_started.saturating_sub(o.tasks_started),
            cpu_ns: self.cpu_ns.saturating_sub(o.cpu_ns),
            interrupt_wakeups: self.interrupt_wakeups.saturating_sub(o.interrupt_wakeups),
            idle_wakeups: self.idle_wakeups.saturating_sub(o.idle_wakeups),
            energy_nj: self.energy_nj.saturating_sub(o.energy_nj),
        }
    }
}

impl std::ops::Add for Usage {
    type Output = Usage;
    fn add(self, o: Usage) -> Usage {
        Usage {
            tasks_started: self.tasks_started + o.tasks_started,
            cpu_ns: self.cpu_ns + o.cpu_ns,
            interrupt_wakeups: self.interrupt_wakeups + o.interrupt_wakeups,
            idle_wakeups: self.idle_wakeups + o.idle_wakeups,
            energy_nj: self.energy_nj + o.energy_nj,
        }
    }
}

/// Mach absolute time units to nanoseconds (125/3 on Apple Silicon, 1/1 on Intel).
fn ticks_to_ns(t: u64) -> u64 {
    let mut tb = [0u32; 2];
    // SAFETY: out-pointer to two u32s, the struct's layout.
    unsafe { mach_timebase_info(&mut tb) };
    if tb[1] == 0 {
        return t;
    }
    (t as u128 * tb[0] as u128 / tb[1] as u128) as u64
}

fn coalition_of(pid: i32) -> Option<u64> {
    let mut ci = PidCoalitionInfo::default();
    // SAFETY: buffer of the size passed.
    let n = unsafe {
        proc_pidinfo(
            pid,
            PROC_PIDCOALITIONINFO,
            0,
            (&mut ci as *mut PidCoalitionInfo).cast(),
            std::mem::size_of::<PidCoalitionInfo>() as i32,
        )
    };
    (n > 0 && ci.coalition_id[0] != 0).then_some(ci.coalition_id[0])
}

fn coalition_usage(cid: u64) -> Option<Usage> {
    let mut buf = [0u64; 128];
    // SAFETY: the kernel copies at most `sz` bytes into buf.
    let r = unsafe {
        coalition_info_resource_usage(cid, buf.as_mut_ptr().cast(), std::mem::size_of_val(&buf))
    };
    if r != 0 {
        return None;
    }
    // tasks_started, tasks_exited, time_nonempty, cpu_time (mach units),
    // interrupt_wakeups, platform_idle_wakeups, bytesread, byteswritten,
    // gpu_time, cpu_time_billed_to_me, cpu_time_billed_to_others, energy (nJ)
    Some(Usage {
        tasks_started: buf[0],
        cpu_ns: ticks_to_ns(buf[3]),
        interrupt_wakeups: buf[4],
        idle_wakeups: buf[5],
        energy_nj: buf[11],
    })
}

fn all_pids() -> Vec<i32> {
    let mut pids = vec![0i32; 16384];
    // SAFETY: buffer of the size passed (bytes).
    let n = unsafe { proc_listallpids(pids.as_mut_ptr().cast(), (pids.len() * 4) as i32) };
    pids.truncate(n.max(0) as usize);
    pids.retain(|&p| p > 0);
    pids
}

fn path_of(pid: i32) -> String {
    let mut buf = vec![0u8; 4096];
    // SAFETY: buffer of the size passed.
    let n = unsafe { proc_pidpath(pid, buf.as_mut_ptr().cast(), buf.len() as u32) };
    buf.truncate(n.max(0) as usize);
    String::from_utf8_lossy(&buf).into_owned()
}

/// A process's argv, from KERN_PROCARGS2 (own user's processes).
fn args_of(pid: i32) -> Vec<String> {
    let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
    let mut size: libc::size_t = 0;
    // SAFETY: size query, then a buffer of that size.
    unsafe {
        if libc::sysctl(
            mib.as_mut_ptr(),
            3,
            std::ptr::null_mut(),
            &mut size,
            std::ptr::null_mut(),
            0,
        ) != 0
        {
            return vec![];
        }
    }
    let mut buf = vec![0u8; size];
    // SAFETY: as above.
    unsafe {
        if libc::sysctl(
            mib.as_mut_ptr(),
            3,
            buf.as_mut_ptr().cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        ) != 0
        {
            return vec![];
        }
    }
    buf.truncate(size);
    if buf.len() < 4 {
        return vec![];
    }
    let argc = i32::from_ne_bytes(buf[..4].try_into().unwrap()) as usize;
    let mut parts = buf[4..].split(|&b| b == 0).filter(|s| !s.is_empty());
    parts.next(); // the executable path
    parts
        .take(argc)
        .map(|s| String::from_utf8_lossy(s).into_owned())
        .collect()
}

/// Physical footprint, as Activity Monitor's Memory column shows it.
fn footprint(pid: i32) -> u64 {
    // SAFETY: zeroed POD struct filled by the kernel.
    let mut ri: RusageInfoV4 = unsafe { std::mem::zeroed() };
    // SAFETY: buffer large enough for rusage_info_v4.
    let r = unsafe { proc_pid_rusage(pid, RUSAGE_INFO_V4, (&mut ri as *mut RusageInfoV4).cast()) };
    if r == 0 {
        ri.phys_footprint
    } else {
        0
    }
}

// -------------------------------------------------------------- MinBar -----

#[derive(Clone, Debug)]
struct Proc {
    pid: i32,
    role: String,
    coalition: Option<u64>,
}

/// MinBar's long-lived processes, by role.
fn minbar_processes() -> Vec<Proc> {
    let mut out = Vec::new();
    for pid in all_pids() {
        let path = path_of(pid);
        let args = args_of(pid);
        let joined = args.join(" ");
        let role = if path.ends_with("MinBar.app/Contents/MacOS/sketchybar") {
            "sketchybar (MinBar.app)"
        } else if path.ends_with("MinBar.app/Contents/MacOS/MinBar") {
            "native bar (MinBar.app)"
        } else if path.ends_with("/minbarrc")
            || args.first().is_some_and(|a| a.ends_with("/minbarrc"))
        {
            "minbarrc daemon"
        } else if joined.contains("clawd.plugin.sh __clawd_") {
            "clawd animation loop (sh)"
        } else if path.ends_with("/menubar-alpha") {
            "menubar-alpha agent"
        } else if path.ends_with("/mic-cam") && joined.contains("--watch") {
            "mic-cam --watch agent"
        } else if joined.contains("workspaces.sh watch") {
            "workspaces.sh watch agent"
        } else {
            continue;
        };
        out.push(Proc {
            pid,
            role: role.into(),
            coalition: coalition_of(pid),
        });
    }
    out
}

/// The usage of every coalition MinBar's processes are in, summed.
fn snapshot(procs: &[Proc]) -> Usage {
    let mut seen = Vec::new();
    let mut total = Usage::default();
    for p in procs {
        if let Some(c) = p.coalition {
            if !seen.contains(&c) {
                seen.push(c);
                total = total + coalition_usage(c).unwrap_or_default();
            }
        }
    }
    total
}

fn which_bar(procs: &[Proc]) -> &'static str {
    if procs.iter().any(|p| p.role == "native bar (MinBar.app)") {
        "native"
    } else if procs.iter().any(|p| p.role == "minbarrc daemon") {
        "rust"
    } else {
        "shell"
    }
}

/// Claude Code sessions clawd shows, by state: what the animation costs
/// depends on it (a working session hammers non-stop).
fn clawd_states() -> BTreeMap<String, u32> {
    let mut m = BTreeMap::new();
    let cache = std::env::var("XDG_CACHE_HOME")
        .unwrap_or_else(|_| format!("{}/.cache", std::env::var("HOME").unwrap_or_default()));
    let dir = format!("{cache}/sketchybar-clawd/sessions");
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            if let Ok(t) = std::fs::read_to_string(e.path()) {
                let state = t.split_whitespace().next().unwrap_or("?").to_string();
                *m.entry(state).or_insert(0) += 1;
            }
        }
    }
    m
}

// ------------------------------------------------------------- commands ----

struct Opts {
    seconds: u64,
    label: Option<String>,
    out: Option<String>,
    runs: u32,
    count: u32,
    gap_ms: u64,
    event: Option<String>,
    vars: Vec<String>,
    cmd: Vec<String>,
}

fn parse(args: &[String]) -> Opts {
    let mut o = Opts {
        seconds: 300,
        label: None,
        out: None,
        runs: 5,
        count: 50,
        gap_ms: 200,
        event: None,
        vars: vec![],
        cmd: vec![],
    };
    let mut i = 0;
    while i < args.len() {
        let v = || args.get(i + 1).cloned().unwrap_or_default();
        match args[i].as_str() {
            "--seconds" => o.seconds = v().parse().unwrap_or(300),
            "--label" => o.label = Some(v()),
            "--out" => o.out = Some(v()),
            "--runs" => o.runs = v().parse().unwrap_or(5),
            "--count" => o.count = v().parse().unwrap_or(50),
            "--gap-ms" => o.gap_ms = v().parse().unwrap_or(200),
            "--event" => o.event = Some(v()),
            "--var" => o.vars.push(v()),
            "--" => {
                o.cmd = args[i + 1..].to_vec();
                break;
            }
            other => {
                eprintln!("minbar-bench: unknown option {other}");
                std::process::exit(64);
            }
        }
        i += 2;
    }
    o
}

fn record(o: &Opts, mut v: Value) {
    v["label"] = json!(o.label.clone().unwrap_or_default());
    v["at"] = json!(std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs());
    let line = serde_json::to_string(&v).unwrap();
    if let Some(path) = &o.out {
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .expect("--out");
        writeln!(f, "{line}").unwrap();
    }
    println!("{line}");
}

fn usage_json(u: &Usage, secs: f64) -> Value {
    json!({
        "cpu_s": u.cpu_ns as f64 / 1e9,
        "cpu_pct_core": u.cpu_ns as f64 / 1e9 / secs * 100.0,
        "tasks": u.tasks_started,
        "tasks_per_min": u.tasks_started as f64 / secs * 60.0,
        "energy_j": u.energy_nj as f64 / 1e9,
        "power_mw": u.energy_nj as f64 / 1e9 / secs * 1000.0,
        "wakeups_per_s": (u.interrupt_wakeups + u.idle_wakeups) as f64 / secs,
    })
}

fn show() {
    let procs = minbar_processes();
    println!("bar: {}", which_bar(&procs));
    for p in &procs {
        println!(
            "  {:>6}  {:<28} coalition {:<8} {:>7.1} MB",
            p.pid,
            p.role,
            p.coalition.map(|c| c.to_string()).unwrap_or_default(),
            footprint(p.pid) as f64 / 1048576.0
        );
    }
    println!("clawd sessions: {:?}", clawd_states());
}

/// Usage per coalition, named by the roles of the processes in it.
fn per_coalition(procs: &[Proc]) -> BTreeMap<u64, (String, Usage)> {
    let mut m: BTreeMap<u64, (String, Usage)> = BTreeMap::new();
    for p in procs {
        let Some(c) = p.coalition else { continue };
        let e = m
            .entry(c)
            .or_insert_with(|| (String::new(), coalition_usage(c).unwrap_or_default()));
        if !e.0.contains(&p.role) {
            if !e.0.is_empty() {
                e.0.push_str(" + ");
            }
            e.0.push_str(&p.role);
        }
    }
    m
}

/// The bar left alone for a while: everything it spends on its own.
fn steady(o: &Opts) {
    let procs = minbar_processes();
    let by_before = per_coalition(&procs);
    let a = snapshot(&procs);
    let t = Instant::now();
    let states_before = clawd_states();
    std::thread::sleep(Duration::from_secs(o.seconds));
    let secs = t.elapsed().as_secs_f64();
    let procs_after = minbar_processes();
    let d = snapshot(&procs) - a;
    let mem: u64 = procs_after.iter().map(|p| footprint(p.pid)).sum();
    let mut v = usage_json(&d, secs);
    let by_after = per_coalition(&procs);
    let mut parts = serde_json::Map::new();
    for (c, (roles, before)) in &by_before {
        if let Some((_, after)) = by_after.get(c) {
            parts.insert(roles.clone(), usage_json(&(*after - *before), secs));
        }
    }
    v["by_coalition"] = Value::Object(parts);
    v["kind"] = json!("steady");
    v["bar"] = json!(which_bar(&procs));
    v["seconds"] = json!(secs);
    v["memory_mb"] = json!(mem as f64 / 1048576.0);
    v["processes"] = json!(procs_after
        .iter()
        .map(|p| p.role.clone())
        .collect::<Vec<_>>());
    v["clawd_before"] = json!(states_before);
    v["clawd_after"] = json!(clawd_states());
    record(o, v);
}

/// One event sent `count` times: what the bar spends per event.
fn storm(o: &Opts) {
    let Some(ev) = &o.event else {
        eprintln!("storm: --event required");
        std::process::exit(64)
    };
    let bar = sbar::Bar::new();
    let vars: Vec<(String, String)> = o
        .vars
        .iter()
        .filter_map(|kv| {
            kv.split_once('=')
                .map(|(k, v)| (k.to_string(), v.to_string()))
        })
        .collect();
    let vars_ref: Vec<(&str, &str)> = vars.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let procs = minbar_processes();
    // Let what the previous event started finish before counting.
    std::thread::sleep(Duration::from_secs(2));
    let a = snapshot(&procs);
    let t = Instant::now();
    for _ in 0..o.count {
        bar.trigger(ev, &vars_ref).expect("trigger");
        std::thread::sleep(Duration::from_millis(o.gap_ms));
    }
    // The last handlers may still run (a plugin takes up to a second).
    std::thread::sleep(Duration::from_secs(3));
    let secs = t.elapsed().as_secs_f64();
    let d = snapshot(&procs) - a;
    // Subtract the steady cost of the same window, measured right after.
    let b = snapshot(&procs);
    let t2 = Instant::now();
    std::thread::sleep(Duration::from_secs_f64(secs));
    let base = snapshot(&procs) - b;
    let base_scaled = |x: u64| (x as f64 * secs / t2.elapsed().as_secs_f64()) as u64;
    let net_cpu = d.cpu_ns.saturating_sub(base_scaled(base.cpu_ns));
    let net_tasks = d
        .tasks_started
        .saturating_sub(base_scaled(base.tasks_started));
    record(
        o,
        json!({
            "kind": "storm",
            "bar": which_bar(&procs),
            "event": ev,
            "count": o.count,
            "cpu_ms_per_event": net_cpu as f64 / 1e6 / o.count as f64,
            "tasks_per_event": net_tasks as f64 / o.count as f64,
            "window_s": secs,
        }),
    );
}

/// A Claude Code hook command, as Claude Code runs it: JSON on stdin, waited for.
fn hook(o: &Opts) {
    if o.cmd.is_empty() {
        eprintln!("hook: -- CMD ARG… required");
        std::process::exit(64)
    }
    let input = r#"{"session_id":"minbar-bench-0000","transcript_path":"/dev/null","cwd":"/tmp","hook_event_name":"UserPromptSubmit"}"#;
    let mut wall = Vec::new();
    let mut cpu = Vec::new();
    for _ in 0..o.runs {
        let before = children_cpu_ns();
        let t = Instant::now();
        let mut child = Command::new(&o.cmd[0])
            .args(&o.cmd[1..])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn hook");
        child.stdin.take().unwrap().write_all(input.as_bytes()).ok();
        child.wait().ok();
        wall.push(t.elapsed().as_secs_f64() * 1000.0);
        cpu.push((children_cpu_ns() - before) as f64 / 1e6);
    }
    wall.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let pct = |p: f64| wall[((wall.len() - 1) as f64 * p).round() as usize];
    record(
        o,
        json!({
            "kind": "hook",
            "cmd": o.cmd.join(" "),
            "runs": o.runs,
            "wall_ms_p50": pct(0.5),
            "wall_ms_p95": pct(0.95),
            "wall_ms_mean": wall.iter().sum::<f64>() / wall.len() as f64,
            "cpu_ms_mean": cpu.iter().sum::<f64>() / cpu.len() as f64,
        }),
    );
}

/// CPU of every child this process has waited for, the hook and its children.
fn children_cpu_ns() -> u64 {
    // SAFETY: zeroed rusage filled by getrusage.
    let mut ru: libc::rusage = unsafe { std::mem::zeroed() };
    // SAFETY: valid out-pointer.
    unsafe { libc::getrusage(libc::RUSAGE_CHILDREN, &mut ru) };
    let tv = |t: libc::timeval| t.tv_sec as u64 * 1_000_000_000 + t.tv_usec as u64 * 1000;
    tv(ru.ru_utime) + tv(ru.ru_stime)
}

/// `sketchybar --reload`: how long until the bar is whole again, and what
/// the load costs.
fn reload(o: &Opts) {
    let bar = sbar::Bar::new();
    let mut walls = Vec::new();
    let mut cpus = Vec::new();
    let mut tasks = Vec::new();
    for _ in 0..o.runs {
        let expected = bar
            .query("bar")
            .ok()
            .and_then(|v| v["items"].as_array().map(|a| a.len()))
            .unwrap_or(0);
        std::thread::sleep(Duration::from_secs(3));
        let procs = minbar_processes();
        let a = snapshot(&procs);
        let t = Instant::now();
        bar.send(&["--reload"]).expect("reload");
        // Whole again: the item count is back to what it was and stays there
        // for half a second (clawd, the last block, adds its items last).
        let mut stable_since: Option<Instant> = None;
        while t.elapsed() < Duration::from_secs(60) {
            let n = bar
                .query("bar")
                .ok()
                .and_then(|v| v["items"].as_array().map(|a| a.len()))
                .unwrap_or(0);
            if n >= expected && expected > 0 {
                let s = *stable_since.get_or_insert_with(Instant::now);
                if s.elapsed() >= Duration::from_millis(500) {
                    break;
                }
            } else {
                stable_since = None;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let wall = stable_since
            .map(|s| s.duration_since(t))
            .unwrap_or(t.elapsed());
        // The load's own work, without the half-second check.
        std::thread::sleep(Duration::from_secs(2));
        let procs = minbar_processes();
        let d = snapshot(&procs) - a;
        walls.push(wall.as_secs_f64() * 1000.0);
        cpus.push(d.cpu_ns as f64 / 1e6);
        tasks.push(d.tasks_started as f64);
    }
    let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
    record(
        o,
        json!({
            "kind": "reload",
            "bar": which_bar(&minbar_processes()),
            "runs": o.runs,
            "wall_ms_mean": mean(&walls),
            "wall_ms": walls,
            "cpu_ms_mean": mean(&cpus),
            "tasks_mean": mean(&tasks),
        }),
    );
}

/// Results by kind, label against label.
fn report(path: &str) {
    let text = std::fs::read_to_string(path).expect("results file");
    let rows: Vec<Value> = text
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    let mut by: BTreeMap<(String, String, String), Vec<&Value>> = BTreeMap::new();
    for r in &rows {
        let kind = r["kind"].as_str().unwrap_or("").to_string();
        let what = match kind.as_str() {
            "storm" => r["event"].as_str().unwrap_or("").to_string(),
            "hook" => String::new(),
            _ => String::new(),
        };
        by.entry((kind, what, r["label"].as_str().unwrap_or("").to_string()))
            .or_default()
            .push(r);
    }
    let mean = |v: &[&Value], k: &str| {
        v.iter().filter_map(|r| r[k].as_f64()).sum::<f64>() / v.len().max(1) as f64
    };
    for ((kind, what, label), v) in &by {
        let line = match kind.as_str() {
            "steady" => format!(
                "cpu {:6.2}% core  tasks/min {:7.0}  power {:7.1} mW  wakeups/s {:6.1}  mem {:6.1} MB",
                mean(v, "cpu_pct_core"),
                mean(v, "tasks_per_min"),
                mean(v, "power_mw"),
                mean(v, "wakeups_per_s"),
                mean(v, "memory_mb")
            ),
            "storm" => format!("cpu/event {:8.3} ms  tasks/event {:6.1}", mean(v, "cpu_ms_per_event"), mean(v, "tasks_per_event")),
            "hook" => format!(
                "wall p50 {:7.2} ms  p95 {:7.2} ms  cpu {:7.2} ms",
                mean(v, "wall_ms_p50"),
                mean(v, "wall_ms_p95"),
                mean(v, "cpu_ms_mean")
            ),
            "reload" => format!(
                "wall {:8.0} ms  cpu {:8.0} ms  tasks {:6.0}",
                mean(v, "wall_ms_mean"),
                mean(v, "cpu_ms_mean"),
                mean(v, "tasks_mean")
            ),
            _ => continue,
        };
        println!("{kind:<7} {what:<28} {label:<10} n={:<2} {line}", v.len());
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let rest = args.get(1..).unwrap_or(&[]);
    match args.first().map(String::as_str) {
        Some("show") | None => show(),
        Some("steady") => steady(&parse(rest)),
        Some("storm") => storm(&parse(rest)),
        Some("hook") => hook(&parse(rest)),
        Some("reload") => reload(&parse(rest)),
        Some("report") => report(
            rest.first()
                .map(String::as_str)
                .unwrap_or("bench/results.jsonl"),
        ),
        Some(other) => {
            eprintln!("minbar-bench: unknown command {other} (show | steady | storm | hook | reload | report)");
            std::process::exit(64);
        }
    }
}
