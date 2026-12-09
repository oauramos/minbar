//! clawd.hook.sh: the bridge from Claude Code's hooks to the state store.
//!
//!   SessionStart     -> start           UserPromptSubmit -> working
//!   Stop             -> idle            StopFailure      -> error
//!   Notification     -> notification    (reads .type)
//!   SubagentStart    -> agent-start     SubagentStop     -> agent-stop
//!   SessionEnd       -> end
//!
//! Every event carries the session_id on stdin; both subagent events carry the
//! PARENT session's, so agents land on the clawd that spawned them. Each state
//! write also stamps owners/<session_id> with the Claude Code process the hook
//! runs under: SessionEnd is the only event that removes a session, and a CLI
//! that dies hard never fires it, so the daemon checks that pid instead of
//! drawing a ghost until CLAWD_SESSION_TTL.
//!
//! Writes nothing to stdout (a hook's stdout goes back to Claude) and always
//! exits 0. Claude Code runs it on every event, so it does no process spawns:
//! libproc for the owner, serde_json for the input, a Mach message for the
//! redraw (silently nothing when the bar isn't running).

use std::io::Read;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::procs;
use crate::store::safe_id;

/// `jq -r '.key // empty'`: strings as they are, numbers and true as text,
/// null, false and missing as nothing.
fn field(json: &Value, key: &str) -> String {
    match json.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(true)) => "true".into(),
        Some(Value::Array(_)) | Some(Value::Object(_)) => json[key].to_string(),
        _ => String::new(),
    }
}

/// The Claude Code CLI this hook serves: CLAUDE_PID when the CLI exported it;
/// else Claude Code's own registry (~/.claude/sessions/<pid>.json names the
/// session each CLI serves); else up the hook's ancestry, which the CLI spawned.
fn owner_pid(sid: &str) -> Option<i32> {
    if let Ok(p) = std::env::var("CLAUDE_PID") {
        if !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) {
            if let Ok(pid) = p.parse::<i32>() {
                if procs::is_claude(pid) {
                    return Some(pid);
                }
            }
        }
    }
    if let Some(pid) = registry_pid(sid) {
        return Some(pid);
    }
    // SAFETY: getppid has no preconditions.
    let mut p = unsafe { libc::getppid() };
    for _ in 0..12 {
        if p <= 1 {
            return None;
        }
        if procs::is_claude(p) {
            return Some(p);
        }
        p = procs::ppid(p)?;
    }
    None
}

fn registry_dir() -> PathBuf {
    match std::env::var_os("CLAUDE_CONFIG_DIR") {
        Some(d) if !d.is_empty() => PathBuf::from(d),
        _ => mb_conf::home().join(".claude"),
    }
    .join("sessions")
}

/// A registry file that mentions the session id (safe_id made it a fixed
/// string), whose name is a pid, whose sessionId field is the id, and whose pid
/// is still a Claude Code process.
fn registry_pid(sid: &str) -> Option<i32> {
    let dir = registry_dir();
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .ok()?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .filter(|p| !crate::store::file_name(p).starts_with('.'))
        .collect();
    files.sort();
    for f in files {
        let Ok(text) = std::fs::read_to_string(&f) else {
            continue;
        };
        if !text.contains(sid) {
            continue;
        }
        let stem = f
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        if stem.is_empty() || !stem.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let Ok(json) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        if field(&json, "sessionId") != sid {
            continue;
        }
        if let Ok(pid) = stem.parse::<i32>() {
            if procs::is_claude(pid) {
                return Some(pid);
            }
        }
    }
    None
}

struct Hook {
    sid: String,
    sessions: PathBuf,
    agents: PathBuf,
    owners: PathBuf,
}

impl Hook {
    /// Stamp owners/<sid> with "<pid> <start>". An owner that can't be told
    /// clears the stamp: a wrong pid is worse than none, since an unrelated
    /// process could keep a ghost alive.
    fn record_owner(&self) {
        let stamp = owner_pid(&self.sid).and_then(|p| procs::start_stamp(p).map(|s| (p, s)));
        match stamp {
            Some((pid, start)) if !start.is_empty() => {
                let _ = std::fs::create_dir_all(&self.owners);
                let _ = std::fs::write(self.owners.join(&self.sid), format!("{pid} {start}\n"));
            }
            _ => {
                let _ = std::fs::remove_file(self.owners.join(&self.sid));
            }
        }
    }

    /// Record a state and re-stamp the owner, so a resumed session follows its
    /// new CLI.
    fn set_state(&self, state: &str) {
        let _ = std::fs::write(self.sessions.join(&self.sid), state);
        self.record_owner();
    }
}

/// `touch -c`: now as mtime and atime, never creating the file.
fn touch_existing(p: &Path) {
    use std::os::unix::ffi::OsStrExt;
    let Ok(c) = std::ffi::CString::new(p.as_os_str().as_bytes()) else {
        return;
    };
    // SAFETY: a valid C path; a null times pointer means "now".
    unsafe { libc::utimes(c.as_ptr(), std::ptr::null()) };
}

pub fn main(args: &[String]) -> i32 {
    let cache = crate::config::state_dir();
    let sessions = cache.join("sessions");
    let _ = std::fs::create_dir_all(&sessions);

    let mut input = String::new();
    let _ = std::io::stdin().read_to_string(&mut input);
    let json: Value = serde_json::from_str(&input).unwrap_or(Value::Null);
    let sid = field(&json, "session_id");
    if !safe_id(&sid) {
        return 0;
    }
    let h = Hook {
        sid,
        sessions,
        agents: cache.join("agents"),
        owners: cache.join("owners"),
    };
    let agents_of = h.agents.join(&h.sid);

    match args.first().map(String::as_str).unwrap_or("") {
        "start" => {
            h.set_state("idle");
            // A fresh or resumed session has no live agents; a compacted one
            // may still have some running.
            if field(&json, "source") != "compact" {
                let _ = std::fs::remove_dir_all(&agents_of);
            }
        }
        s @ ("idle" | "working" | "waiting" | "error") => h.set_state(s),
        "notification" => match field(&json, "type").as_str() {
            "permission_prompt" | "elicitation_dialog" => h.set_state("waiting"),
            "idle_prompt" => {
                // A nudge about a session already asleep is not activity:
                // rewriting the file would restart its hibernation clock.
                if crate::store::read_state(&h.sessions.join(&h.sid)) == "idle" {
                    return 0;
                }
                h.set_state("idle");
            }
            _ => return 0,
        },
        "agent-start" => {
            let aid = field(&json, "agent_id");
            if !safe_id(&aid) {
                return 0;
            }
            let _ = std::fs::create_dir_all(&agents_of);
            let _ = std::fs::write(agents_of.join(&aid), b"");
            h.record_owner();
        }
        "agent-stop" => {
            let aid = field(&json, "agent_id");
            if !safe_id(&aid) {
                return 0;
            }
            let _ = std::fs::remove_file(agents_of.join(&aid));
            // tidy once the last agent is gone (fails while others remain)
            let _ = std::fs::remove_dir(&agents_of);
            // Stop fired before the agents finished, so the session only went
            // quiet now: restart its hibernation clock.
            touch_existing(&h.sessions.join(&h.sid));
        }
        "end" => {
            let _ = std::fs::remove_file(h.sessions.join(&h.sid));
            let _ = std::fs::remove_file(h.owners.join(&h.sid));
            let _ = std::fs::remove_dir_all(&agents_of);
        }
        _ => return 0,
    }

    let _ = sbar::Bar::new().trigger("claude_state", &[]);
    0
}
