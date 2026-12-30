//! `minbar clawd sessions | close | unstick`: what clawd's menu does to the
//! Claude Code sessions (mb_bar::sessions), from a terminal.

use mb_bar::sessions::{self, Session};

use crate::common::{die, note, Exit, R};

fn dir() -> std::path::PathBuf {
    mb_clawd::config::state_dir()
}

/// The bar draws the clawds again.
fn redraw() {
    let _ = sbar::Bar::new().trigger("claude_state", &[]);
}

pub fn list_text() -> String {
    let now = mb_clawd::store::now();
    let s = mb_conf::Settings::load();
    let after = sessions::close_after(&s);
    let all = sessions::list(&dir());
    let mut out = String::new();
    for x in &all {
        let short: String = x.id.chars().take(8).collect();
        let herdr = if x.tab.is_some() { "  (Herdr)" } else { "" };
        out += &format!("{short}  {}{herdr}\n", x.line(now));
    }
    let mem = |l: &[&Session]| mb_sys::vms::human_bytes(l.iter().map(|x| x.memory).sum());
    let every: Vec<&Session> = all.iter().collect();
    let old: Vec<&Session> = all
        .iter()
        .filter(|x| x.closable(now) && x.idle_for(now) >= after)
        .collect();
    let stuck = all.iter().filter(|x| x.stuck(now)).count();
    out += &format!(
        "{} sessions, {} in all; {} idle over {} h ({}); {stuck} stuck\n",
        all.len(),
        mem(&every),
        old.len(),
        after / 3600,
        mem(&old)
    );
    out
}

/// A session by the start of its id (8 characters at least) or its folder's
/// name, when only one has it.
fn find<'a>(q: &str, all: &'a [Session]) -> Option<&'a Session> {
    if q.len() >= 8 {
        let by_id: Vec<&Session> = all.iter().filter(|s| s.id.starts_with(q)).collect();
        if by_id.len() == 1 {
            return Some(by_id[0]);
        }
    }
    let by_name: Vec<&Session> = all.iter().filter(|s| s.project() == q).collect();
    (by_name.len() == 1).then(|| by_name[0])
}

fn close(list: Vec<Session>) -> R {
    if list.is_empty() {
        note("nothing to close");
        return Ok(());
    }
    let dir = dir();
    let mut failed = false;
    for s in &list {
        match sessions::close(&dir, s) {
            Ok(()) => note(format!("closed {} ({})", s.project(), s.resume_command())),
            Err(e) => {
                eprintln!("minbar: {e}");
                failed = true;
            }
        }
    }
    redraw();
    if failed {
        Err(Exit(1))
    } else {
        Ok(())
    }
}

/// `minbar clawd <args>` when the first is one of these verbs; None leaves
/// it to clawd's own control (the cap).
pub fn do_sessions(args: &[String]) -> Option<R> {
    let a1 = args.first().map(String::as_str).unwrap_or("");
    matches!(a1, "sessions" | "unstick" | "close").then(|| run(args))
}

fn run(args: &[String]) -> R {
    let a1 = args.first().map(String::as_str).unwrap_or("");
    let a2 = args.get(1).map(String::as_str).unwrap_or("");
    match a1 {
        "sessions" => {
            print!("{}", list_text());
            Ok(())
        }
        "unstick" => {
            let n = sessions::unstick(&dir(), &sessions::list(&dir()));
            redraw();
            note(format!(
                "{n} session{} unstuck",
                if n == 1 { "" } else { "s" }
            ));
            Ok(())
        }
        _ => {
            let now = mb_clawd::store::now();
            let after = sessions::close_after(&mb_conf::Settings::load());
            let all = sessions::list(&dir());
            match a2 {
                "old" => close(
                    all.into_iter()
                        .filter(|s| s.closable(now) && s.idle_for(now) >= after)
                        .collect(),
                ),
                "idle" => close(all.into_iter().filter(|s| s.closable(now)).collect()),
                "" => die!("clawd close old|idle|<session> (minbar clawd sessions lists them)"),
                q => match find(q, &all) {
                    Some(s) if s.pid.is_some() => close(vec![s.clone()]),
                    Some(s) => die!("{}: no Claude Code to stop", s.project()),
                    None => die!("clawd close: no single session '{q}' (minbar clawd sessions)"),
                },
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn s(id: &str, dir: &str) -> Session {
        Session {
            id: id.into(),
            state: "idle".into(),
            last: 0,
            pid: Some(1),
            cwd: Some(PathBuf::from(dir)),
            memory: 0,
            procs: 1,
            tab: None,
        }
    }

    #[test]
    fn finds_by_id_or_folder() {
        let all = [
            s(
                "05018748-c0de-4871-b6fc-9650e76fa140",
                "/home/me/Git/minbar",
            ),
            s(
                "05018749-aaaa-4871-b6fc-9650e76fa140",
                "/home/me/Git/website",
            ),
            s(
                "77777777-bbbb-4871-b6fc-9650e76fa140",
                "/home/me/Git/website",
            ),
        ];
        assert_eq!(find("05018748", &all), Some(&all[0]));
        assert_eq!(find("minbar", &all), Some(&all[0]));
        // Two sessions in website, and a prefix too short to tell.
        assert_eq!(find("website", &all), None);
        assert_eq!(find("0501", &all), None);
        assert_eq!(find("77777777-bbbb", &all), Some(&all[2]));
    }
}
