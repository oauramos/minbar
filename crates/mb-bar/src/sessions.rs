//! The Claude Code sessions clawd draws, and what its menu does to them.
//!
//! A session is clawd's store entry (its state, and its last activity: the
//! session file's mtime) and the CLI that owns it (owners/<id>, a pid checked
//! against its start time). From the CLI: the folder it runs in, and what it
//! and every process under it (its MCP servers, its shells) cost in memory.
//!
//! Closing one stops that CLI (SIGTERM, then SIGKILL), then whatever of its
//! tree is still there; its conversation stays on disk, for `claude --resume
//! <id>`. A pid is only ever signalled when its start time still matches the
//! owner stamp and it is Claude Code, so a recycled pid is never hit.
//! Unsticking puts a state no hook will clear (working or error left by an
//! interrupted turn) back to idle, its last activity kept.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use mb_clawd::store::{eff_state, file_name, mtime, now, read_state, Liveness, Store};
use mb_sys::procs;

/// A working or error state this long without a hook is stuck.
pub const STUCK_AFTER: i64 = 30 * 60;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Session {
    pub id: String,
    /// idle, working, waiting or error (running subagents count as working).
    pub state: String,
    /// Its last activity, Unix seconds.
    pub last: i64,
    /// The CLI, while it runs and its stamp matches.
    pub pid: Option<i32>,
    pub cwd: Option<PathBuf>,
    /// The CLI and every process under it, bytes (footprint).
    pub memory: u64,
    pub procs: usize,
    /// Its Herdr tab, when it runs in one.
    pub tab: Option<String>,
}

impl Session {
    pub fn idle_for(&self, now: i64) -> i64 {
        (now - self.last).max(0)
    }

    /// Working or error with no hook for STUCK_AFTER.
    pub fn stuck(&self, now: i64) -> bool {
        matches!(self.state.as_str(), "working" | "error") && self.idle_for(now) >= STUCK_AFTER
    }

    /// Idle (or stuck), with a CLI to stop: what the Close rows take. A
    /// session waiting on you is never one.
    pub fn closable(&self, now: i64) -> bool {
        self.pid.is_some() && (self.state == "idle" || self.stuck(now))
    }

    /// The folder's name, `~` for the home folder.
    pub fn project(&self) -> String {
        let Some(cwd) = &self.cwd else {
            return self.id.chars().take(8).collect();
        };
        if *cwd == mb_conf::home() {
            return "~".into();
        }
        cwd.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| cwd.to_string_lossy().into_owned())
    }

    /// `ah2-hermit · idle 4 d · 1.2 GB`
    pub fn line(&self, now: i64) -> String {
        let state = if self.stuck(now) {
            format!("stuck {}", self.state)
        } else {
            self.state.clone()
        };
        let mut s = format!("{} · {state}", self.project());
        if self.state != "working" || self.stuck(now) {
            s += &format!(" {}", mb_sys::vms::human_uptime(self.idle_for(now) as u64));
        }
        if self.memory > 0 {
            s += &format!(" · {}", mb_sys::vms::human_bytes(self.memory));
        }
        s
    }

    /// The command that opens it again.
    pub fn resume_command(&self) -> String {
        let cd = self
            .cwd
            .as_ref()
            .map(|c| format!("cd {} && ", sh_quote(&c.to_string_lossy())))
            .unwrap_or_default();
        format!("{cd}claude --resume {}", self.id)
    }
}

fn sh_quote(s: &str) -> String {
    if !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.:/@".contains(&b))
    {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
}

/// `CLAWD_CLOSE_AFTER`: hours of inactivity after which Close idle over a
/// day takes a session (24).
pub fn close_after(settings: &mb_conf::Settings) -> i64 {
    settings
        .raw_or("CLAWD_CLOSE_AFTER", "24")
        .trim()
        .parse::<i64>()
        .ok()
        .filter(|h| *h > 0)
        .unwrap_or(24)
        * 3600
}

/// The owner pid owners/<id> names, when its stamp still matches.
fn owner(store: &Store, sid: &str) -> Option<i32> {
    if store.liveness(sid, true) != Liveness::Alive {
        return None;
    }
    let text = std::fs::read_to_string(store.owners.join(sid)).ok()?;
    text.split_whitespace().next()?.parse().ok()
}

/// Each process's children, for the trees.
fn children() -> HashMap<i32, Vec<i32>> {
    let mut map: HashMap<i32, Vec<i32>> = HashMap::new();
    for p in procs::all_pids() {
        if let Some(pp) = procs::ppid(p) {
            map.entry(pp).or_default().push(p);
        }
    }
    map
}

fn tree_of(pid: i32, kids: &HashMap<i32, Vec<i32>>) -> Vec<i32> {
    let mut out = vec![pid];
    let mut i = 0;
    while i < out.len() {
        let parent = out[i];
        if let Some(k) = kids.get(&parent) {
            out.extend(k.iter().copied().filter(|&c| c != parent));
        }
        i += 1;
    }
    out
}

/// Every session whose CLI still runs (or that has no owner to ask), most
/// recently active first. Asks Herdr for its tabs when `herdr` is there.
pub fn list(dir: &Path) -> Vec<Session> {
    let store = Store::new(dir);
    let now = now();
    let kids = children();
    let tabs = herdr_tabs();
    let mut out: Vec<Session> = Vec::new();
    for f in store.session_files() {
        let sid = file_name(&f);
        if store.liveness(&sid, true) == Liveness::Gone {
            continue;
        }
        let agents = i64::from(store.has_agents(&sid));
        let state = eff_state(&read_state(&f), agents);
        let pid = owner(&store, &sid);
        let (memory, n) = match pid {
            Some(p) => {
                let t = tree_of(p, &kids);
                let mem = t.iter().filter_map(|&q| procs::footprint(q)).sum();
                (mem, t.len())
            }
            None => (0, 0),
        };
        out.push(Session {
            tab: tabs.get(&sid).cloned(),
            id: sid,
            state,
            last: mtime(&f).unwrap_or(now),
            pid,
            cwd: pid.and_then(procs::cwd),
            memory,
            procs: n,
        });
    }
    out.sort_by_key(|s| std::cmp::Reverse(s.last));
    out
}

/// Stop session `s`'s CLI and then what is left of its tree, and forget it.
pub fn close(dir: &Path, s: &Session) -> Result<(), String> {
    let store = Store::new(dir);
    let pid = s
        .pid
        .ok_or_else(|| format!("{}: no Claude Code to stop", s.project()))?;
    // The stamp again, now: the pid is the CLI the session was started by.
    if owner(&store, &s.id) != Some(pid) || !mb_clawd::procs::is_claude(pid) {
        return Err(format!(
            "{}: pid {pid} is no longer its Claude Code",
            s.project()
        ));
    }
    let tree = tree_of(pid, &children());
    procs::terminate(pid, Duration::from_secs(3));
    // Claude Code stops its MCP servers as it exits; whatever it left goes.
    std::thread::sleep(Duration::from_millis(300));
    for &p in &tree[1..] {
        if procs::alive(p) && procs::ppid(p).is_some() {
            procs::terminate(p, Duration::from_secs(2));
        }
    }
    store.drop_session(&s.id);
    Ok(())
}

/// Put the stuck ones of `sessions` back to idle, each keeping its last
/// activity (hibernation runs off it). Returns how many.
pub fn unstick(dir: &Path, sessions: &[Session]) -> usize {
    let now = now();
    let store = Store::new(dir);
    let mut n = 0;
    for s in sessions.iter().filter(|s| s.stuck(now)) {
        let f = store.sessions.join(&s.id);
        let Ok(meta) = std::fs::metadata(&f) else {
            continue;
        };
        let Ok(was) = meta.modified() else { continue };
        if std::fs::write(&f, "idle").is_err() {
            continue;
        }
        if let Ok(file) = std::fs::File::options().write(true).open(&f) {
            let _ = file.set_modified(was);
        }
        n += 1;
    }
    n
}

// ---------------------------------------------------------------- Herdr

fn herdr() -> Option<String> {
    procs::which("herdr").map(|p| p.to_string_lossy().into_owned())
}

/// Herdr's tabs by the Claude Code session in them (its agent_session is the
/// session id clawd's store has).
fn herdr_tabs() -> HashMap<String, String> {
    let Some(h) = herdr() else {
        return HashMap::new();
    };
    let Ok(out) = std::process::Command::new(h)
        .args(["pane", "list"])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
    else {
        return HashMap::new();
    };
    parse_tabs(&out.stdout)
}

fn parse_tabs(json: &[u8]) -> HashMap<String, String> {
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(json) else {
        return HashMap::new();
    };
    v["result"]["panes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| {
            let sid = p["agent_session"]["value"].as_str()?;
            let tab = p["tab_id"].as_str()?;
            Some((sid.to_string(), tab.to_string()))
        })
        .collect()
}

/// The app a Herdr client runs in (Ghostty, Terminal…): the first ancestor of
/// a `herdr` that is not its server, inside an .app bundle.
fn herdr_app() -> Option<PathBuf> {
    for pid in procs::all_pids() {
        let is_client = procs::exe_of(pid)
            .is_some_and(|e| e.file_name().is_some_and(|n| n == "herdr"))
            && procs::argv(pid).is_some_and(|a| !a.iter().any(|x| x == "server"));
        if !is_client {
            continue;
        }
        let mut p = pid;
        for _ in 0..16 {
            let Some(pp) = procs::ppid(p).filter(|&pp| pp > 1) else {
                break;
            };
            if let Some(exe) = procs::exe_of(pp) {
                let text = exe.to_string_lossy();
                if let Some(i) = text.find(".app/Contents/MacOS/") {
                    return Some(PathBuf::from(&text[..i + 4]));
                }
            }
            p = pp;
        }
    }
    None
}

/// Bring session `s`'s Herdr tab up, and the app Herdr runs in to the front.
pub fn go_to(s: &Session) -> Result<(), String> {
    let tab = s
        .tab
        .as_ref()
        .ok_or_else(|| format!("{} is not in a Herdr tab", s.project()))?;
    let h = herdr().ok_or("herdr not found on PATH")?;
    let ok = std::process::Command::new(&h)
        .args(["tab", "focus", tab])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|st| st.success());
    if !ok {
        return Err(format!("herdr could not focus tab {tab}"));
    }
    if let Some(app) = herdr_app() {
        let _ = std::process::Command::new("/usr/bin/open")
            .arg("-a")
            .arg(app)
            .status();
    }
    Ok(())
}

/// Put `text` on the clipboard.
pub fn copy(text: &str) -> bool {
    use std::io::Write;
    let Ok(mut child) = std::process::Command::new("/usr/bin/pbcopy")
        .stdin(std::process::Stdio::piped())
        .spawn()
    else {
        return false;
    };
    let wrote = child
        .stdin
        .take()
        .is_some_and(|mut i| i.write_all(text.as_bytes()).is_ok());
    child.wait().is_ok_and(|s| s.success()) && wrote
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(state: &str, idle: i64, now: i64) -> Session {
        Session {
            id: "05018748-c0de-4871-b6fc-9650e76fa140".into(),
            state: state.into(),
            last: now - idle,
            pid: Some(42),
            cwd: Some(PathBuf::from("/home/me/Git/minbar")),
            memory: 1288490188,
            procs: 6,
            tab: None,
        }
    }

    #[test]
    fn what_close_and_unstick_take() {
        let now = 10_000_000;
        assert!(session("idle", 10, now).closable(now));
        assert!(!session("waiting", 99_999, now).closable(now));
        assert!(!session("working", 60, now).closable(now));
        assert!(session("working", STUCK_AFTER, now).stuck(now));
        assert!(session("working", STUCK_AFTER, now).closable(now));
        assert!(session("error", 3 * 86_400, now).stuck(now));
        assert!(!session("idle", 3 * 86_400, now).stuck(now));
        let mut gone = session("idle", 10, now);
        gone.pid = None;
        assert!(!gone.closable(now));
    }

    #[test]
    fn lines_and_resume() {
        let now = 10_000_000;
        let s = session("idle", 4 * 86_400, now);
        assert_eq!(s.line(now), "minbar · idle 4 d · 1.2 GB");
        assert_eq!(
            session("working", 5, now).line(now),
            "minbar · working · 1.2 GB"
        );
        assert_eq!(
            session("working", 6 * 86_400, now).line(now),
            "minbar · stuck working 6 d · 1.2 GB"
        );
        assert_eq!(
            s.resume_command(),
            "cd /home/me/Git/minbar && claude --resume 05018748-c0de-4871-b6fc-9650e76fa140"
        );
        let mut odd = s.clone();
        odd.cwd = Some(PathBuf::from("/home/me/My Project"));
        assert!(odd
            .resume_command()
            .starts_with("cd '/home/me/My Project' && "));
    }

    #[test]
    fn herdr_tabs_by_session() {
        let json = br#"{"result":{"panes":[
            {"pane_id":"w1:p1","tab_id":"w1:t1","agent_session":{"value":"aaa"}},
            {"pane_id":"w2:p1","tab_id":"w2:t1","agent_session":null},
            {"pane_id":"w3:p1","tab_id":"w3:t2","agent_session":{"value":"bbb"}}]}}"#;
        let t = parse_tabs(json);
        assert_eq!(t.len(), 2);
        assert_eq!(t["aaa"], "w1:t1");
        assert_eq!(t["bbb"], "w3:t2");
        assert!(parse_tabs(b"not json").is_empty());
    }

    /// Not a test: the fake Claude Code the next test runs (this test
    /// binary, copied as `claude`), with one child, as Claude Code has its
    /// MCP servers. A copied system binary would not do: macOS kills those.
    #[test]
    #[ignore]
    fn fake_claude_cli() {
        let mut c = std::process::Command::new("/bin/sleep")
            .arg("60")
            .spawn()
            .unwrap();
        std::thread::sleep(Duration::from_secs(60));
        let _ = c.kill();
        let _ = c.wait();
    }

    /// A store with a live owner (the fake Claude Code above, its `sleep`
    /// under it), a stuck session and a ghost: listed, unstuck and closed
    /// for real.
    #[test]
    fn a_store_listed_unstuck_and_closed() {
        let dir = std::env::temp_dir().join(format!("mb-sessions-{}", std::process::id()));
        let store = Store::new(&dir);
        for d in [&store.sessions, &store.owners, &store.agents] {
            std::fs::create_dir_all(d).unwrap();
        }
        let fake = dir.join("claude");
        std::fs::copy(std::env::current_exe().unwrap(), &fake).unwrap();
        let mut cli = std::process::Command::new(&fake)
            .args([
                "--ignored",
                "--exact",
                "sessions::tests::fake_claude_cli",
                "--test-threads=1",
            ])
            .current_dir(&dir)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let pid = cli.id() as i32;
        // Its child up.
        for _ in 0..50 {
            if procs::tree(pid).len() > 1 {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let stamp = mb_clawd::procs::start_stamp(pid).unwrap();
        std::fs::write(store.sessions.join("live"), "idle").unwrap();
        std::fs::write(store.owners.join("live"), format!("{pid} {stamp}\n")).unwrap();
        // Stuck: working, untouched for an hour, no owner to ask.
        let stuck = store.sessions.join("stuck");
        std::fs::write(&stuck, "working").unwrap();
        let hour_ago = std::time::SystemTime::now() - Duration::from_secs(3600);
        std::fs::File::options()
            .write(true)
            .open(&stuck)
            .unwrap()
            .set_modified(hour_ago)
            .unwrap();
        // A ghost: its owner's pid has another start time.
        std::fs::write(store.sessions.join("ghost"), "idle").unwrap();
        std::fs::write(store.owners.join("ghost"), "1 Thu_Jan_1_00:00:00_1970_\n").unwrap();

        let all = list(&dir);
        let ids: Vec<&str> = all.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["live", "stuck"], "the ghost left out, recent first");
        let live = all[0].clone();
        assert_eq!(live.pid, Some(pid));
        assert_eq!(
            live.cwd.as_deref(),
            Some(dir.canonicalize().unwrap().as_path())
        );
        assert!(live.procs >= 2 && live.memory > 0, "{live:?}");
        assert!(all[1].stuck(now()) && all[1].pid.is_none());

        assert_eq!(unstick(&dir, &all), 1);
        assert_eq!(read_state(&stuck), "idle");
        let kept = mtime(&stuck).unwrap();
        assert!((now() - kept - 3600).abs() <= 2, "its last activity kept");

        let sleep = procs::tree(pid)[1];
        // Reap the CLI as it goes, so it is not left a zombie of this test.
        let reaper = std::thread::spawn(move || cli.wait());
        close(&dir, &live).unwrap();
        let _ = reaper.join();
        assert!(!procs::alive(pid), "the CLI stopped");
        assert!(!procs::alive(sleep), "its child too");
        assert!(!store.sessions.join("live").exists() && !store.owners.join("live").exists());

        // An owner that is not Claude Code is refused, nothing signalled.
        let mut other = std::process::Command::new("/bin/sleep")
            .arg("60")
            .spawn()
            .unwrap();
        let opid = other.id() as i32;
        std::thread::sleep(Duration::from_millis(100));
        let ostamp = mb_clawd::procs::start_stamp(opid).unwrap();
        std::fs::write(store.sessions.join("other"), "idle").unwrap();
        std::fs::write(store.owners.join("other"), format!("{opid} {ostamp}\n")).unwrap();
        let s = list(&dir).into_iter().find(|s| s.id == "other").unwrap();
        assert!(close(&dir, &s).is_err());
        assert!(procs::alive(opid));
        let _ = other.kill();
        let _ = other.wait();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
