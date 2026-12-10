//! clawd's Claude Code hooks in ~/.claude/settings.json (`minbar hooks`, the
//! jq filters in cli/install.sh, after hooks/install-hooks.sh).
//!
//! The file is edited in place: other keys and hooks are kept, in their order;
//! clawd's own entries are replaced; the file is rewritten through the same
//! inode, keeping its owner. A clawd entry is a matcher group any of whose
//! commands runs the hook: the shell's clawd/src/clawd.hook.sh, or this one
//! (`<minbar> clawd-hook <state>`, or libexec's own `…/clawd-hook <state>`),
//! so an upgrade replaces the old entries instead of adding a second set.

use std::io::{Error, ErrorKind, Write};
use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};

/// The events, in the order the shell wrote them, and the hook's argument.
const EVENTS: [(&str, &str); 8] = [
    ("SessionStart", "start"),
    ("UserPromptSubmit", "working"),
    ("Stop", "idle"),
    ("StopFailure", "error"),
    ("Notification", "notification"),
    ("SubagentStart", "agent-start"),
    ("SubagentStop", "agent-stop"),
    ("SessionEnd", "end"),
];

/// `~/.claude/settings.json`.
pub fn settings_path() -> PathBuf {
    mb_conf::home().join(".claude/settings.json")
}

/// Install clawd's hooks, each running `command` + " <state>"; idempotent.
/// Entries a shell install wrote (…/clawd.hook.sh) are replaced.
pub fn install(command: &str) -> std::io::Result<()> {
    install_at(&settings_path(), command)
}

/// Remove every hook entry clawd installed (shell or Rust); idempotent.
pub fn remove() -> std::io::Result<()> {
    remove_at(&settings_path())
}

/// Is any clawd hook wired (as `minbar hooks status` checked: any event)?
pub fn installed() -> bool {
    installed_at(&settings_path())
}

/// Is `command` clawd's hook, shell or Rust?
/// The verb (`<minbar> clawd-hook`) or the executable (`…/libexec/minbar/clawd-hook`,
/// shell-quoted or not).
pub fn is_clawd_command(command: &str) -> bool {
    command.contains("clawd.hook.sh")
        || command.split_whitespace().any(|w| {
            let w = w.trim_matches(|c| c == '\'' || c == '"');
            w == "clawd-hook" || w.ends_with("/clawd-hook")
        })
}

/// jq's `[.hooks[]? | (.command // "")] | any(test(…))` for one matcher group.
fn group_is_clawd(group: &Value) -> bool {
    let hooks: Vec<&Value> = match group.get("hooks") {
        Some(Value::Array(a)) => a.iter().collect(),
        Some(Value::Object(o)) => o.values().collect(),
        _ => Vec::new(),
    };
    hooks.iter().any(|h| {
        h.get("command")
            .and_then(Value::as_str)
            .is_some_and(is_clawd_command)
    })
}

/// jq's `map(select(… | not))` over one event's groups.
fn strip(groups: Option<&Value>) -> Result<Vec<Value>, Error> {
    match groups {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(a)) => Ok(a.iter().filter(|g| !group_is_clawd(g)).cloned().collect()),
        Some(Value::Object(o)) => Ok(o.values().filter(|g| !group_is_clawd(g)).cloned().collect()),
        Some(_) => Err(Error::new(
            ErrorKind::InvalidData,
            "a hooks entry is not a list",
        )),
    }
}

fn read(path: &Path) -> Result<Value, Error> {
    let text = std::fs::read_to_string(path)?;
    match serde_json::from_str::<Value>(&text) {
        // `jq -e .` fails on null and false too.
        Ok(v) if !matches!(v, Value::Null | Value::Bool(false)) => Ok(v),
        _ => Err(Error::new(
            ErrorKind::InvalidData,
            format!("{} is not valid JSON; fix it first", path.display()),
        )),
    }
}

/// Rewrite in place (`cat "$tmp" > file`): same inode, same owner.
fn write(path: &Path, v: &Value) -> Result<(), Error> {
    let mut text =
        serde_json::to_string_pretty(v).map_err(|e| Error::new(ErrorKind::InvalidData, e))?;
    text.push('\n');
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .truncate(true)
        .open(path)?;
    f.write_all(text.as_bytes())
}

fn hooks_obj(root: &mut Value) -> Result<&mut Map<String, Value>, Error> {
    let obj = root
        .as_object_mut()
        .ok_or_else(|| Error::new(ErrorKind::InvalidData, "settings is not an object"))?;
    // `.hooks // {}`: null and false count as missing.
    if matches!(
        obj.get("hooks"),
        None | Some(Value::Null) | Some(Value::Bool(false))
    ) {
        obj.insert("hooks".into(), json!({}));
    }
    obj.get_mut("hooks")
        .and_then(Value::as_object_mut)
        .ok_or_else(|| Error::new(ErrorKind::InvalidData, ".hooks is not an object"))
}

/// Install clawd's hooks at `path`, each running `command <state>`; creates
/// the file (and its dir) when missing.
pub fn install_at(path: &Path, command: &str) -> Result<(), Error> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    if !path.exists() {
        std::fs::write(path, "{}\n")?;
    }
    let mut root = read(path)?;
    let hooks = hooks_obj(&mut root)?;
    for (event, arg) in EVENTS {
        let mut groups = strip(hooks.get(event))?;
        let entry = json!({"type": "command", "command": format!("{command} {arg}")});
        groups.push(if event == "Notification" {
            json!({"matcher": "", "hooks": [entry]})
        } else {
            json!({"hooks": [entry]})
        });
        hooks.insert(event.to_string(), Value::Array(groups));
    }
    write(path, &root)
}

/// Remove every clawd entry, from every event, dropping events left empty.
/// Nothing to do without the file.
pub fn remove_at(path: &Path) -> Result<(), Error> {
    if !path.is_file() {
        return Ok(());
    }
    let mut root = read(path)?;
    let hooks = hooks_obj(&mut root)?;
    let keys: Vec<String> = hooks.keys().cloned().collect();
    for k in keys {
        let groups = strip(hooks.get(&k))?;
        if groups.is_empty() {
            hooks.shift_remove(&k);
        } else {
            hooks.insert(k, Value::Array(groups));
        }
    }
    write(path, &root)
}

/// Is any clawd hook wired at `path`?
pub fn installed_at(path: &Path) -> bool {
    let Ok(root) = read(path) else { return false };
    let Some(hooks) = root.get("hooks").and_then(Value::as_object) else {
        return false;
    };
    hooks.values().any(|groups| match groups {
        Value::Array(a) => a.iter().any(group_is_clawd),
        Value::Object(o) => o.values().any(group_is_clawd),
        _ => false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mb-clawd-hooks-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d.join("settings.json")
    }

    #[test]
    fn install_replaces_shell_entries_and_keeps_the_rest() {
        let p = tmp("replace");
        std::fs::write(
            &p,
            r#"{"model": "x", "hooks": {"Stop": [{"hooks": [{"type": "command", "command": "/old/clawd/src/clawd.hook.sh idle"}]}, {"hooks": [{"type": "command", "command": "say done"}]}], "PreToolUse": [{"matcher": "Bash", "hooks": [{"type": "command", "command": "x"}]}]}, "z": 1}"#,
        )
        .unwrap();
        install_at(&p, "/bin/minbar clawd-hook").unwrap();
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        let keys: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
        assert_eq!(keys, ["model", "hooks", "z"]);
        let stop = v["hooks"]["Stop"].as_array().unwrap();
        assert_eq!(stop.len(), 2);
        assert_eq!(stop[0]["hooks"][0]["command"], "say done");
        assert_eq!(
            stop[1]["hooks"][0]["command"],
            "/bin/minbar clawd-hook idle"
        );
        let hk: Vec<&str> = v["hooks"]
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(hk[0], "Stop");
        assert_eq!(hk[1], "PreToolUse");
        assert_eq!(v["hooks"]["Notification"][0]["matcher"], "");
        assert!(installed_at(&p));
        // idempotent
        let before = std::fs::read_to_string(&p).unwrap();
        install_at(&p, "/bin/minbar clawd-hook").unwrap();
        assert_eq!(before, std::fs::read_to_string(&p).unwrap());
        remove_at(&p).unwrap();
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        assert!(!installed_at(&p));
        assert_eq!(v["hooks"]["Stop"].as_array().unwrap().len(), 1);
        assert!(v["hooks"].get("SessionStart").is_none());
        assert!(v["hooks"].get("PreToolUse").is_some());
    }

    #[test]
    fn libexec_hook_is_recognised_across_upgrades() {
        let p = tmp("libexec");
        install_at(&p, "/nix/store/a-minbar/libexec/minbar/clawd-hook").unwrap();
        assert!(installed_at(&p));
        // An upgrade (a new store path) replaces the set instead of adding one.
        install_at(&p, "'/nix/store/b minbar/libexec/minbar/clawd-hook'").unwrap();
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        let stop = v["hooks"]["Stop"].as_array().unwrap();
        assert_eq!(stop.len(), 1);
        assert_eq!(
            stop[0]["hooks"][0]["command"],
            "'/nix/store/b minbar/libexec/minbar/clawd-hook' idle"
        );
        remove_at(&p).unwrap();
        assert!(!installed_at(&p));
        assert!(!is_clawd_command("/usr/bin/my-clawd-hooker idle"));
    }

    #[test]
    fn creates_and_refuses_bad_json() {
        let p = tmp("create");
        install_at(&p, "m clawd-hook").unwrap();
        assert!(installed_at(&p));
        std::fs::write(&p, "{not json").unwrap();
        assert!(install_at(&p, "m clawd-hook").is_err());
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "{not json");
    }
}
