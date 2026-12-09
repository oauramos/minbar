//! The workspaces (cli/workspaces.sh): how many pills the bar draws, and which
//! workspace each app's windows open on (the rules: mb_bar::workspaces, which
//! the bar's daemon applies).

use std::path::PathBuf;

use mb_bar::workspaces as ws;
use mb_conf::Settings;

use crate::common::{ctx, daemon_pid, die, gum, has, note, out, sb, R};
use crate::tui::{action_quiet, ovr_val, rewrite_ovr, Doctor};

// ---------------------------------------------------------------- how many pills

/// The count in force. Not the settings' raw value: the default follows the
/// variant, which has its own override.
pub fn ws_count() -> u32 {
    Settings::load().workspace_count
}

pub fn workspaces_row() -> String {
    if ovr_val("MINBAR_WORKSPACE_COUNT").is_empty() {
        format!("{:<10} {:<8} from settings\n", "workspaces", ws_count())
    } else {
        format!(
            "{:<10} {:<8} overridden (minbar workspaces count reset)\n",
            "workspaces",
            ws_count()
        )
    }
}

/// Kept even when it equals the default: the default moves with the variant.
fn set_count(v: &str) -> R {
    rewrite_ovr("MINBAR_WORKSPACE_COUNT", (v != "reset").then_some(v))?;
    if daemon_pid().is_some() {
        sb(&["--reload"])?;
    }
    note(format!("the bar shows workspaces 1-{}", ws_count()));
    Ok(())
}

// ---------------------------------------------------------------- apps

/// The bundle id of a running or installed app, by its name.
fn app_id(name: &str) -> Option<String> {
    let listed = out(
        "aerospace",
        &["list-apps", "--format", "%{app-bundle-id}%{tab}%{app-name}"],
    );
    let id = listed
        .lines()
        .filter_map(|l| l.split_once('\t'))
        .filter(|(id, n)| n.to_lowercase() == name.to_lowercase() && !id.is_empty())
        .map(|(id, _)| id.to_string())
        .next_back();
    if id.is_some() {
        return id;
    }
    let home = &ctx().home;
    let dirs = [
        PathBuf::from("/Applications"),
        home.join("Applications"),
        PathBuf::from("/System/Applications"),
        PathBuf::from("/System/Applications/Utilities"),
    ];
    let dir = dirs
        .iter()
        .find(|d| d.join(format!("{name}.app")).is_dir())?;
    let info = dir.join(format!("{name}.app/Contents/Info"));
    let id = out(
        "defaults",
        &[
            std::ffi::OsStr::new("read"),
            info.as_os_str(),
            "CFBundleIdentifier".as_ref(),
        ],
    );
    let id = id.trim_end_matches('\n');
    (!id.is_empty()).then(|| id.to_string())
}

fn word(s: &str, extra: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || extra.contains(c))
}

/// `^[A-Za-z0-9-]+(\.[A-Za-z0-9_-]+)+$`
fn is_bundle_id(s: &str) -> bool {
    let mut parts = s.split('.');
    let first = parts.next().unwrap_or("");
    let rest: Vec<&str> = parts.collect();
    word(first, "-") && !rest.is_empty() && rest.iter().all(|p| word(p, "_-"))
}

/// A bundle id as it is; anything else is an app's name.
fn app_or_id(s: &str) -> R<String> {
    if is_bundle_id(s) {
        return Ok(s.to_string());
    }
    match app_id(s) {
        Some(id) => Ok(id),
        None => die!("no app called '{s}' is running or installed (its bundle id works too)"),
    }
}

/// `set <app> <workspace|dynamic>`; <app>: a rule's name, an app's name, a
/// bundle id, or Name=app,app… to give several one name.
fn set_app(app: &str, workspace: &str) -> R {
    if app.is_empty() || !word(workspace, "_-") {
        die!("workspaces set <app> <workspace|dynamic>");
    }
    let (name, ids) = if let Some((name, list)) = app.split_once('=') {
        // `read -a` with IFS=,: empty fields stay, but the one after a final
        // comma (or the whole of an empty list) does not count.
        let mut parts: Vec<&str> = list.split(',').collect();
        if parts.last() == Some(&"") {
            parts.pop();
        }
        if name.is_empty() || parts.is_empty() {
            die!("workspaces set Name=app,app <workspace|dynamic>");
        }
        let mut ids = Vec::new();
        for p in parts {
            ids.push(app_or_id(p)?);
        }
        (name.to_string(), ids)
    } else {
        // A rule's own name first (Playwright), then an app or a bundle id.
        let rules = ws::rules();
        let hits: Vec<&ws::Rule> = rules
            .iter()
            .filter(|r| r.name.to_lowercase() == app.to_lowercase())
            .collect();
        match hits.last() {
            Some(last) => (
                last.name.clone(),
                hits.iter().map(|r| r.id.clone()).collect(),
            ),
            None => {
                let id = app_or_id(app)?;
                ws::family(&id, app)
            }
        }
    };
    if let Err(e) = ws::set(&name, workspace, &ids) {
        die!("{}: {e}", ws::override_path().display());
    }
    if workspace == "dynamic" {
        note(format!("{name} opens anywhere"));
    } else {
        note(format!(
            "{name} opens on workspace {workspace} (new windows)"
        ));
    }
    Ok(())
}

fn workspaces_apps() -> String {
    let count = ws_count();
    ws::apps()
        .into_iter()
        .map(|(name, mut wsp, ids)| {
            if wsp.bytes().all(|b| b.is_ascii_digit())
                && wsp.parse::<u32>().map(|n| n > count).unwrap_or(false)
            {
                wsp = format!("{wsp} (no pill)");
            }
            format!("{name:<22} {wsp:<12} {ids}\n")
        })
        .collect()
}

fn workspaces_show() {
    print!("{}", workspaces_row());
    if ws::apps().is_empty() {
        println!("every app opens where you are (minbar workspaces set <app> <workspace>)");
    } else {
        print!("{}", workspaces_apps());
    }
}

pub fn do_workspaces(args: &[&str]) -> R {
    if !has("aerospace") {
        die!("workspaces need AeroSpace (brew install --cask nikitabobko/tap/aerospace)");
    }
    let a = |i: usize| args.get(i).copied().unwrap_or("");
    match a(0) {
        "" => {
            workspaces_show();
            Ok(())
        }
        "count" => {
            let n = a(1);
            let valid = n == "reset"
                || (n.bytes().all(|b| b.is_ascii_digit())
                    && !n.starts_with('0')
                    && matches!(n.parse::<u32>(), Ok(1..=20)));
            if !valid {
                die!("workspaces count <1-20|reset>");
            }
            set_count(n)
        }
        "set" => set_app(a(1), a(2)),
        "reset" => {
            let _ = std::fs::remove_file(ws::override_path());
            set_count("reset")?;
            workspaces_show();
            Ok(())
        }
        _ => die!("workspaces [count <1-20|reset> | set <app> <workspace|dynamic> | reset]"),
    }
}

/// The rules are applied by the bar's daemon (it watches AeroSpace for new
/// windows), so they work while it runs.
pub fn doctor_workspaces(d: &mut Doctor, s: &Settings, daemon_running: bool) {
    if s.workspaces == "off" || !has("aerospace") {
        return;
    }
    let apps = ws::apps();
    if daemon_running {
        let pinned = apps.iter().filter(|(_, w, _)| w != "dynamic").count();
        d.ok(format!("app workspaces watching ({pinned} pinned)"));
    } else if apps.is_empty() {
        d.info("app workspaces not watched: the bar's daemon is not running (no rules yet)");
    } else {
        d.bad(
            "the bar's daemon is not running, the app workspace rules do nothing (minbar reload)",
        );
    }
}

// ---------------------------------------------------------------- menu

/// A workspace or `dynamic`.
fn menu_workspace_pick(header: &str, current: &str) -> R<String> {
    let mut list = String::from("dynamic\n");
    for i in 1..=ws_count() {
        list += &format!("{i}\n");
    }
    let header = format!("{header} — dynamic: where you are  (esc: back)");
    gum(
        &[
            "choose",
            "--height",
            "14",
            "--selected",
            current,
            "--header",
            &header,
        ],
        Some(&list),
    )
}

pub fn menu_workspaces() -> R {
    if !has("aerospace") {
        crate::tui::action(&["workspaces"]);
        return Ok(());
    }
    loop {
        let mut list = format!("{:<22} {}\n", "Workspaces on the bar", ws_count());
        for (name, wsp, _) in ws::apps() {
            list += &format!("{:<22} {wsp}\n", format!("App: {name}"));
        }
        list += "Pin another app…\nBack to the settings\n";
        let header = "workspaces — the pills, and where each app opens  (esc: back)";
        let Ok(choice) = gum(
            &["choose", "--height", "20", "--header", header],
            Some(&list),
        ) else {
            return Ok(());
        };
        if choice.starts_with("Workspaces on the bar") {
            let nums: String = (1..=10).map(|n| format!("{n}\n")).collect();
            let cur = ws_count().to_string();
            let picked = gum(
                &[
                    "choose",
                    "--height",
                    "12",
                    "--selected",
                    &cur,
                    "--header",
                    "workspaces on the bar  (esc: back)",
                ],
                Some(&nums),
            );
            if let Ok(n) = picked {
                action_quiet(&["workspaces", "count", &n]);
            }
        } else if let Some(rest) = choice.strip_prefix("App: ") {
            let wsp = rest.rsplit(' ').next().unwrap_or("");
            let name = rest[..rest.len() - wsp.len()].trim_end_matches(' ');
            if let Ok(n) = menu_workspace_pick(&format!("{name} opens on"), wsp) {
                if !n.is_empty() {
                    action_quiet(&["workspaces", "set", name, &n]);
                }
            }
        } else if choice.starts_with("Pin another app") {
            let names = out("aerospace", &["list-apps", "--format", "%{app-name}"]);
            let mut names: Vec<&str> = names.lines().collect();
            names.sort_by_key(|n| n.to_lowercase());
            names.dedup_by_key(|n| n.to_lowercase());
            let list: String = names.iter().map(|n| format!("{n}\n")).collect();
            let Ok(name) = gum(
                &[
                    "filter",
                    "--height",
                    "16",
                    "--header",
                    "which app?  (esc: back)",
                ],
                Some(&list),
            ) else {
                continue;
            };
            if let Ok(n) = menu_workspace_pick(&format!("{name} opens on"), "1") {
                if !n.is_empty() {
                    action_quiet(&["workspaces", "set", &name, &n]);
                }
            }
        } else if choice == "Back to the settings" {
            action_quiet(&["workspaces", "reset"]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundle_ids() {
        assert!(is_bundle_id("com.apple.Safari"));
        assert!(is_bundle_id("org.mozilla.fire_fox"));
        assert!(!is_bundle_id("Safari"));
        assert!(!is_bundle_id("com_x.apple"));
        assert!(!is_bundle_id("com."));
        assert!(!is_bundle_id("Google Chrome"));
    }
}
