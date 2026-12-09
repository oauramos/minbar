//! plugins/workspaces.sh: which workspace each app opens on.
//!
//! The settings file (~/.config/minbar/workspaces.conf, home-manager or by
//! hand) holds one rule per line, `[Name =] id[, id…] -> workspace`; the
//! override file (~/.local/state/minbar/workspaces.conf) holds what `minbar
//! workspaces set` and the pills' right-click menu wrote. A rule for an id in
//! the overrides wins; ids keep the order they were first seen in.
//!
//! The watcher (the shell's launchd agent, now a thread of the bar daemon)
//! follows `aerospace subscribe window-detected` and moves each new window of
//! a pinned app to its workspace.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rule {
    /// The app's name (the id when the line names none).
    pub name: String,
    pub workspace: String,
    /// A bundle id.
    pub id: String,
}

/// `$WS_CONF`, else ~/.config/minbar/workspaces.conf.
pub fn conf_path() -> PathBuf {
    match std::env::var_os("WS_CONF") {
        Some(p) if !p.is_empty() => PathBuf::from(p),
        _ => mb_conf::conf_dir().join("workspaces.conf"),
    }
}

/// `$WS_OVR`, else ~/.local/state/minbar/workspaces.conf.
pub fn override_path() -> PathBuf {
    match std::env::var_os("WS_OVR") {
        Some(p) if !p.is_empty() => PathBuf::from(p),
        _ => mb_conf::state_dir().join("workspaces.conf"),
    }
}

fn trim(s: &str) -> &str {
    s.trim_start_matches([' ', '\t'])
        .trim_end_matches([' ', '\t', '\r'])
}

fn is_ws(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn is_id(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// ws_parse: one file's rules, in file order. A line without `->`, a
/// workspace that is not a plain word, or an id with odd characters is
/// skipped rather than trusted.
pub fn parse(path: &Path) -> Vec<Rule> {
    std::fs::read_to_string(path)
        .map(|t| parse_text(&t))
        .unwrap_or_default()
}

pub fn parse_text(text: &str) -> Vec<Rule> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("");
        let Some(arrow) = line.find("->") else {
            continue;
        };
        let ws = trim(&line[arrow + 2..]);
        if !is_ws(ws) {
            continue;
        }
        let mut left = trim(&line[..arrow]);
        let mut name = "";
        if let Some(eq) = left.find('=') {
            name = trim(&left[..eq]);
            left = &left[eq + 1..];
        }
        for id in left.split(',').map(trim) {
            if !is_id(id) {
                continue;
            }
            out.push(Rule {
                name: if name.is_empty() {
                    id.to_string()
                } else {
                    name.to_string()
                },
                workspace: ws.to_string(),
                id: id.to_string(),
            });
        }
    }
    out
}

/// The last rule per id (exact text), in the order ids were first seen.
fn merge(rows: impl IntoIterator<Item = Rule>) -> Vec<Rule> {
    let mut out: Vec<Rule> = Vec::new();
    for r in rows {
        match out.iter_mut().find(|o| o.id == r.id) {
            Some(o) => *o = r,
            None => out.push(r),
        }
    }
    out
}

/// ws_rules: settings, then overrides.
pub fn rules() -> Vec<Rule> {
    merge(
        parse(&conf_path())
            .into_iter()
            .chain(parse(&override_path())),
    )
}

/// ws_rules with `WS_OVR=/dev/null`: the settings' rules only.
pub fn rules_without_overrides() -> Vec<Rule> {
    merge(parse(&conf_path()))
}

fn lookup_in(rules: &[Rule], id: &str) -> String {
    let id = id.to_lowercase();
    rules
        .iter()
        .rfind(|r| r.id.to_lowercase() == id)
        .map(|r| r.workspace.clone())
        .unwrap_or_else(|| "dynamic".into())
}

/// ws_lookup: the workspace for a bundle id (case-insensitive), or `dynamic`.
pub fn lookup(id: &str) -> String {
    lookup_in(&rules(), id)
}

/// ws_apps: (name, workspace, ids joined with ", ") per app and workspace, in
/// first-seen order.
pub fn apps() -> Vec<(String, String, String)> {
    apps_of(&rules())
}

fn apps_of(rules: &[Rule]) -> Vec<(String, String, String)> {
    let mut out: Vec<(String, String, String)> = Vec::new();
    for r in rules {
        match out
            .iter_mut()
            .find(|(n, w, _)| *n == r.name && *w == r.workspace)
        {
            Some((_, _, ids)) => {
                ids.push_str(", ");
                ids.push_str(&r.id);
            }
            None => out.push((r.name.clone(), r.workspace.clone(), r.id.clone())),
        }
    }
    out
}

/// ws_family: the rule name owning `id` (case-insensitive) and every id under
/// that name, so pinning Chrome moves its helper ids along; else (`name`, [`id`]).
pub fn family(id: &str, name: &str) -> (String, Vec<String>) {
    family_in(&rules(), id, name)
}

fn family_in(rules: &[Rule], id: &str, name: &str) -> (String, Vec<String>) {
    let lid = id.to_lowercase();
    let hit = rules
        .iter()
        .rfind(|r| r.id.to_lowercase() == lid)
        .map(|r| r.name.clone());
    match hit {
        None => (name.to_string(), vec![id.to_string()]),
        Some(hit) => {
            let ids = rules
                .iter()
                .filter(|r| r.name == hit)
                .map(|r| r.id.clone())
                .collect();
            (hit, ids)
        }
    }
}

/// ws_set: pin `ids` (one app, named `name`) to `workspace` (`dynamic`:
/// anywhere) in the override file. Overrides for those ids are dropped first;
/// a new one is written only where it differs from the settings, so the file
/// holds real overrides only, and an empty file is removed.
pub fn set(name: &str, workspace: &str, ids: &[String]) -> std::io::Result<()> {
    let ovr = override_path();
    let base = rules_without_overrides();
    let differs = ids.iter().any(|id| {
        let lid = id.to_lowercase();
        let in_conf: Vec<&str> = base
            .iter()
            .filter(|r| r.id.to_lowercase() == lid)
            .map(|r| r.workspace.as_str())
            .collect();
        let in_conf = if in_conf.is_empty() && ids.len() == 1 {
            "dynamic".to_string()
        } else {
            in_conf.join("\n")
        };
        in_conf != workspace
    });
    let gone: Vec<String> = ids.iter().map(|i| i.to_lowercase()).collect();
    let mut text = String::new();
    for r in parse(&ovr) {
        if !gone.contains(&r.id.to_lowercase()) {
            text.push_str(&format!("{} = {} -> {}\n", r.name, r.id, r.workspace));
        }
    }
    if differs {
        for id in ids {
            text.push_str(&format!("{name} = {id} -> {workspace}\n"));
        }
    }
    let dir = ovr.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    if text.is_empty() {
        match std::fs::remove_file(&ovr) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        return Ok(());
    }
    // Written beside it and renamed: the watcher reads it at any moment.
    let tmp = dir.join(format!(".workspaces.{}", std::process::id()));
    std::fs::File::create(&tmp)?.write_all(text.as_bytes())?;
    std::fs::rename(&tmp, &ovr)
}

/// ws_watch: follow AeroSpace's window-detected stream and move each new
/// window of a pinned app to its workspace. Rules are read per window, so a
/// new pin applies at once. When the stream ends (AeroSpace quit or
/// restarted), wait 10 s and subscribe again. Runs forever on its own thread.
pub fn watch() {
    loop {
        if let Ok(mut child) = Command::new("aerospace")
            .args(["subscribe", "--no-send-initial", "window-detected"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
        {
            if let Some(out) = child.stdout.take() {
                for line in BufReader::new(out).lines() {
                    let Ok(line) = line else { break };
                    let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) else {
                        continue;
                    };
                    let id = v["appBundleId"].as_str().unwrap_or("");
                    let win = match &v["windowId"] {
                        serde_json::Value::Number(n) => n.to_string(),
                        serde_json::Value::String(s) => s.clone(),
                        _ => continue,
                    };
                    if id.is_empty() {
                        continue;
                    }
                    let ws = lookup(id);
                    if ws == "dynamic" {
                        continue;
                    }
                    let _ = Command::new("aerospace")
                        .args(["move-node-to-workspace", "--window-id", &win, "--", &ws])
                        .stdin(Stdio::null())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .status();
                }
            }
            let _ = child.kill();
            let _ = child.wait();
        }
        std::thread::sleep(Duration::from_secs(10));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONF: &str = "\
# apps
Chrome = com.google.Chrome, com.google.Chrome.helper -> 2  # web
com.apple.Safari->3
Bad = com.x.y -> two words
Odd = com/x -> 4
Slack = com.tinyspeck.slackmacgap -> 5\r
";

    #[test]
    fn parses_like_awk() {
        let r = parse_text(CONF);
        assert_eq!(
            r,
            vec![
                Rule {
                    name: "Chrome".into(),
                    workspace: "2".into(),
                    id: "com.google.Chrome".into()
                },
                Rule {
                    name: "Chrome".into(),
                    workspace: "2".into(),
                    id: "com.google.Chrome.helper".into()
                },
                Rule {
                    name: "com.apple.Safari".into(),
                    workspace: "3".into(),
                    id: "com.apple.Safari".into()
                },
                Rule {
                    name: "Slack".into(),
                    workspace: "5".into(),
                    id: "com.tinyspeck.slackmacgap".into()
                },
            ]
        );
    }

    #[test]
    fn overrides_win_and_keep_order() {
        let ovr = parse_text("Chrome = com.google.Chrome -> 7\nNew = a.b -> 1\n");
        let m = merge(parse_text(CONF).into_iter().chain(ovr));
        assert_eq!(m[0].workspace, "7");
        assert_eq!(m.last().unwrap().id, "a.b");
        assert_eq!(lookup_in(&m, "COM.GOOGLE.CHROME"), "7");
        assert_eq!(lookup_in(&m, "nope"), "dynamic");
        let apps = apps_of(&m);
        assert_eq!(
            apps[0],
            ("Chrome".into(), "7".into(), "com.google.Chrome".into())
        );
        assert_eq!(
            apps[1],
            (
                "Chrome".into(),
                "2".into(),
                "com.google.Chrome.helper".into()
            )
        );
        assert_eq!(
            family_in(&m, "com.google.chrome", "x").1,
            vec!["com.google.Chrome", "com.google.Chrome.helper"]
        );
        assert_eq!(
            family_in(&m, "z.z", "Zed"),
            ("Zed".into(), vec!["z.z".into()])
        );
    }

    #[test]
    fn set_writes_only_real_overrides() {
        let dir = std::env::temp_dir().join(format!("mb-ws-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let conf = dir.join("conf");
        let ovr = dir.join("ovr");
        std::fs::write(&conf, CONF).unwrap();
        std::env::set_var("WS_CONF", &conf);
        std::env::set_var("WS_OVR", &ovr);
        set("Safari", "4", &["com.apple.Safari".into()]).unwrap();
        assert_eq!(
            std::fs::read_to_string(&ovr).unwrap(),
            "Safari = com.apple.Safari -> 4\n"
        );
        // Back to what the settings say: the override goes, and the empty file with it.
        set("Safari", "3", &["com.apple.Safari".into()]).unwrap();
        assert!(!ovr.exists());
        // An app the settings don't know, made dynamic: nothing to write.
        set("Zed", "dynamic", &["dev.zed".into()]).unwrap();
        assert!(!ovr.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
