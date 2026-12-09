//! The per-session state store, shared with a shell install file for file:
//!
//!   sessions/<session_id>          the state, no newline: idle working waiting error
//!   agents/<session_id>/<agent_id> one empty file per running subagent
//!   owners/<session_id>            "<pid> <start stamp>" of the CLI that owns it
//!   cap                            `sketchybar-clawd N`'s runtime cap
//!
//! A session file's mtime is when the session last did anything (every state
//! change rewrites it), which hibernation runs off; its birth time orders the
//! herd.

use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use crate::procs;

pub struct Store {
    pub sessions: PathBuf,
    pub agents: PathBuf,
    pub owners: PathBuf,
}

/// Unix seconds now (`date +%s`).
pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// `stat -f %m`.
pub fn mtime(p: &Path) -> Option<i64> {
    let m = std::fs::metadata(p).ok()?.modified().ok()?;
    Some(m.duration_since(UNIX_EPOCH).ok()?.as_secs() as i64)
}

/// `stat -f %B`.
pub fn birthtime(p: &Path) -> Option<i64> {
    let m = std::fs::metadata(p).ok()?.created().ok()?;
    Some(m.duration_since(UNIX_EPOCH).ok()?.as_secs() as i64)
}

/// `"$dir"/*` filtered by `[ -f ]`: regular files (symlinks followed), no
/// dotfiles, in the glob's byte order.
pub fn files_in(dir: &Path) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<PathBuf> = rd
        .filter_map(|e| e.ok())
        .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .collect();
    out.sort_by(|a, b| a.file_name().cmp(&b.file_name()));
    out
}

/// `$(cat "$f")`: the content without trailing newlines.
pub fn read_state(p: &Path) -> String {
    std::fs::read_to_string(p)
        .map(|s| s.trim_end_matches('\n').to_string())
        .unwrap_or_default()
}

pub fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Claude Code's Stop fires while subagents still run, so a session can read
/// "idle" with agents mid-flight: agents at work means the clawd is at work.
/// Waiting and error are more urgent than either.
pub fn eff_state(raw: &str, agents: i64) -> String {
    match raw {
        "waiting" | "error" => raw.to_string(),
        _ if agents > 0 => "working".to_string(),
        _ => raw.to_string(),
    }
}

/// Has session file `f` slept long enough to hibernate? Only an idle session
/// (its state already corrected for live agents), by the file's mtime.
pub fn hibernating(f: &Path, eff: &str, now: i64, after: i64) -> bool {
    if eff != "idle" || after <= 0 {
        return false;
    }
    match mtime(f) {
        Some(m) => now - m >= after,
        None => false,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Liveness {
    /// The CLI that owned the session is gone (or its pid now belongs to
    /// another process): a ghost.
    Gone,
    Alive,
    /// No usable owner stamp: fall back to the TTL.
    Unknown,
}

impl Store {
    pub fn new(state_dir: &Path) -> Store {
        Store {
            sessions: state_dir.join("sessions"),
            agents: state_dir.join("agents"),
            owners: state_dir.join("owners"),
        }
    }

    pub fn session_files(&self) -> Vec<PathBuf> {
        files_in(&self.sessions)
    }

    /// Live subagents for `sid`, pruning registrations whose SubagentStop
    /// never landed (killed session, crashed CLI) after `ttl` seconds, so a
    /// leak can't pin the badge on forever.
    pub fn agent_count(&self, sid: &str, now: i64, ttl: i64) -> i64 {
        let mut n = 0;
        for f in files_in(&self.agents.join(sid)) {
            let mt = mtime(&f).unwrap_or(now);
            if now - mt > ttl {
                let _ = std::fs::remove_file(&f);
                continue;
            }
            n += 1;
        }
        n
    }

    /// Any agent file at all (the ctl's hibernation count, which never prunes).
    pub fn has_agents(&self, sid: &str) -> bool {
        !files_in(&self.agents.join(sid)).is_empty()
    }

    /// Is the CLI that owns `sid` still running? The stamp pairs the pid with
    /// its start time, so a recycled pid reads as dead, not as the session.
    pub fn liveness(&self, sid: &str, pid_check: bool) -> Liveness {
        if !pid_check {
            return Liveness::Unknown;
        }
        let f = self.owners.join(sid);
        if !f.is_file() {
            return Liveness::Unknown;
        }
        let text = std::fs::read_to_string(&f).unwrap_or_default();
        let line = text.lines().next().unwrap_or("");
        let line = line.trim_start_matches([' ', '\t']);
        let (pid, start) = match line.find([' ', '\t']) {
            Some(i) => (&line[..i], line[i..].trim_matches([' ', '\t'])),
            None => (line, ""),
        };
        if pid.is_empty() || !pid.bytes().all(|b| b.is_ascii_digit()) {
            return Liveness::Unknown;
        }
        match pid.parse::<i32>().ok().and_then(procs::start_stamp) {
            None => Liveness::Gone,
            Some(cur) if cur != start => Liveness::Gone,
            Some(_) => Liveness::Alive,
        }
    }

    /// Should session file `f` stop being drawn? With an owner stamp the
    /// process decides: a CLI still running is a session still open, however
    /// long it idles. The TTL only ages out sessions with no process to ask.
    pub fn stale(&self, f: &Path, now: i64, pid_check: bool, ttl: i64) -> bool {
        match self.liveness(&file_name(f), pid_check) {
            Liveness::Gone => true,
            Liveness::Alive => false,
            Liveness::Unknown => now - mtime(f).unwrap_or(now) > ttl,
        }
    }

    /// Forget a session: its state, its owner stamp, its subagents.
    pub fn drop_session(&self, sid: &str) {
        if sid.is_empty() {
            return;
        }
        let _ = std::fs::remove_file(self.sessions.join(sid));
        let _ = std::fs::remove_file(self.owners.join(sid));
        let _ = std::fs::remove_dir_all(self.agents.join(sid));
    }
}

/// An id has to be one safe path component: letters, digits, `.`, `_`, `-`,
/// never `.` or `..` (which would aim the agent-dir cleanup at its parent).
pub fn safe_id(id: &str) -> bool {
    !id.is_empty()
        && id != "."
        && id != ".."
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn effective_state() {
        assert_eq!(eff_state("idle", 2), "working");
        assert_eq!(eff_state("waiting", 2), "waiting");
        assert_eq!(eff_state("error", 1), "error");
        assert_eq!(eff_state("idle", 0), "idle");
    }

    #[test]
    fn ids() {
        assert!(safe_id("05018748-c0de-4871-b6fc-9650e76fa140"));
        assert!(!safe_id(".."));
        assert!(!safe_id("a/b"));
        assert!(!safe_id(""));
        assert!(!safe_id("a b"));
    }
}
