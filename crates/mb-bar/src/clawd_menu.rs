//! clawd's menu: a right click on any clawd. It counts the Claude Code
//! sessions and what they take in memory, and offers:
//!
//!   Close idle over a day   the idle (or stuck) ones quiet that long
//!                           (CLAWD_CLOSE_AFTER hours)
//!   Close all idle          every idle or stuck one
//!   Unstick N sessions      a working or error state no hook will clear,
//!                           back to idle (no process touched)
//!   Sessions…               each session: Go to (its Herdr tab), Copy resume
//!                           command, Close
//!
//! The Close rows ask first, as the VM menu does: the row turns into the
//! question, a second click within three seconds does it. A session waiting
//! on you is never closed by them. The work is sessions.rs's, on a thread.

use mb_conf::theme::{FG, MUTED, RED, WARN};
use sbar::Event;

use crate::daemon::Daemon;
use crate::popup::{Glyph, MenuRow, RowAction};
use crate::sessions::{self, Session};

const ICON_CLOSE: &str = "\u{f0156}"; // md-close
const ICON_COPY: &str = "\u{f018f}"; // md-content_copy
const ICON_LIST: &str = "\u{f0279}"; // md-format_list_bulleted
const ICON_UNSTICK: &str = "\u{f0453}"; // md-reload
const ICON_GO: &str = "\u{f03cc}"; // md-open_in_new
const ICON_BACK: &str = "\u{f004d}"; // md-arrow_left
/// The rows a session list shows before "N more".
const LIST_MAX: usize = 24;

/// What a row of clawd's menu does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ClawdVerb {
    CloseOld,
    CloseIdle,
    Unstick,
    List,
    /// Back to the menu (from the list) or to the list (from a session).
    Back,
    /// A session's row: its actions.
    Open,
    GoTo,
    Copy,
    Close,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum View {
    Menu,
    List,
    Session(String),
}

#[derive(Default)]
pub(crate) struct ClawdMenu {
    /// The clawd the menu hangs from.
    pub anchor: String,
    pub view: Option<View>,
    pub sessions: Vec<Session>,
}

fn now() -> i64 {
    mb_clawd::store::now()
}

/// `20 sessions`, `1 session`
fn sessions_n(n: usize) -> String {
    format!("{n} session{}", if n == 1 { "" } else { "s" })
}

/// `a day`, `12 h`, `3 days`
fn age(secs: i64) -> String {
    match secs / 3600 {
        24 => "a day".into(),
        h if h % 24 == 0 => format!("{} days", h / 24),
        h => format!("{h} h"),
    }
}

/// The dot before a session: grey idle, white working, orange waiting, red
/// error or stuck.
fn dot_color(s: &Session, now: i64) -> &'static str {
    if s.stuck(now) || s.state == "error" {
        RED
    } else {
        match s.state.as_str() {
            "working" => FG,
            "waiting" => WARN,
            _ => MUTED,
        }
    }
}

fn row(icon: &str, label: impl Into<String>, id: &str, verb: ClawdVerb) -> MenuRow {
    MenuRow::new(
        icon,
        label,
        RowAction::Clawd {
            id: id.to_string(),
            verb,
        },
    )
}

/// The sessions each Close row takes: (quiet over `after`, every idle one).
fn close_sets(sessions: &[Session], now: i64, after: i64) -> (Vec<Session>, Vec<Session>) {
    let idle: Vec<Session> = sessions
        .iter()
        .filter(|s| s.closable(now))
        .cloned()
        .collect();
    let old = idle
        .iter()
        .filter(|s| s.idle_for(now) >= after)
        .cloned()
        .collect();
    (old, idle)
}

fn mem(list: &[Session]) -> String {
    mb_sys::vms::human_bytes(list.iter().map(|s| s.memory).sum())
}

/// The menu's rows (the right click's first view).
fn menu_rows(sessions: &[Session], now: i64, after: i64) -> Vec<MenuRow> {
    if sessions.is_empty() {
        return vec![MenuRow::inert("No Claude Code sessions", MUTED)];
    }
    let mut rows = vec![MenuRow::inert(
        format!("{} · {}", sessions_n(sessions.len()), mem(sessions)),
        FG,
    )];
    let (old, idle) = close_sets(sessions, now, after);
    if !old.is_empty() {
        rows.push(row(
            ICON_CLOSE,
            format!(
                "Close idle over {} ({} · {})",
                age(after),
                old.len(),
                mem(&old)
            ),
            "",
            ClawdVerb::CloseOld,
        ));
    }
    if idle.len() > old.len() {
        rows.push(row(
            ICON_CLOSE,
            format!("Close all idle ({} · {})", idle.len(), mem(&idle)),
            "",
            ClawdVerb::CloseIdle,
        ));
    }
    let stuck = sessions.iter().filter(|s| s.stuck(now)).count();
    if stuck > 0 {
        rows.push(row(
            ICON_UNSTICK,
            format!("Unstick {}", sessions_n(stuck)),
            "",
            ClawdVerb::Unstick,
        ));
    }
    rows.push(row(ICON_LIST, "Sessions…", "", ClawdVerb::List));
    rows
}

fn dot_row(s: &Session, now: i64, verb: ClawdVerb) -> MenuRow {
    let mut r = row("●", s.line(now), &s.id, verb);
    r.glyph = Glyph::Text;
    r.icon_color = dot_color(s, now);
    r
}

fn list_rows(sessions: &[Session], now: i64) -> Vec<MenuRow> {
    let mut rows = vec![row(ICON_BACK, "Back", "", ClawdVerb::Back).color(MUTED)];
    for s in sessions.iter().take(LIST_MAX) {
        rows.push(dot_row(s, now, ClawdVerb::Open));
    }
    if sessions.len() > LIST_MAX {
        rows.push(MenuRow::inert(
            format!("{} more (minbar clawd sessions)", sessions.len() - LIST_MAX),
            MUTED,
        ));
    }
    rows
}

fn session_rows(sessions: &[Session], id: &str, now: i64) -> Vec<MenuRow> {
    let back = row(ICON_BACK, "Back", id, ClawdVerb::Back).color(MUTED);
    let Some(s) = sessions.iter().find(|s| s.id == id) else {
        return vec![back, MenuRow::inert("gone", MUTED)];
    };
    let mut rows = vec![dot_row(s, now, ClawdVerb::Open), back];
    if s.tab.is_some() {
        rows.push(row(ICON_GO, "Go to (Herdr)", id, ClawdVerb::GoTo));
    }
    rows.push(row(ICON_COPY, "Copy resume command", id, ClawdVerb::Copy));
    if s.pid.is_some() && s.state != "waiting" {
        rows.push(row(ICON_CLOSE, "Close", id, ClawdVerb::Close));
    }
    rows
}

impl Daemon {
    /// A mouse event on a clawd: hovers keep its menu open or close it, a
    /// right click opens it (or closes it).
    pub(crate) fn on_clawd_mouse(&mut self, ev: &Event) {
        if self.on_popup_event(ev) || ev.sender() != "mouse.clicked" || ev.button() != "right" {
            return;
        }
        let item = ev.name().to_string();
        if self.cm.view.is_some() && self.popup_is_open(&self.cm.anchor.clone()) {
            self.popup_close("clawd");
            return;
        }
        self.cm.anchor = item.clone();
        self.cm.view = Some(View::Menu);
        self.popup_start("clawd", &item);
        self.refresh_clawd_menu();
    }

    /// Read the sessions again (a thread: Herdr and every process are
    /// asked), then draw the menu.
    fn refresh_clawd_menu(&mut self) {
        let dir = mb_clawd::config::state_dir();
        self.spawn(
            move || sessions::list(&dir),
            |d, list| {
                d.cm.sessions = list;
                d.draw_clawd_menu();
            },
        );
    }

    pub(crate) fn draw_clawd_menu(&mut self) {
        let Some(view) = self.cm.view.clone() else {
            return;
        };
        let now = now();
        let after = sessions::close_after(&self.settings);
        let rows = match &view {
            View::Menu => menu_rows(&self.cm.sessions, now, after),
            View::List => list_rows(&self.cm.sessions, now),
            View::Session(id) => session_rows(&self.cm.sessions, id, now),
        };
        let anchor = self.cm.anchor.clone();
        self.fill_menu(&anchor, "cmenu", rows);
    }

    /// The menu closed (popup_close).
    pub(crate) fn clawd_menu_closed(&mut self) {
        self.cm.view = None;
    }

    /// Redraw the clawds (a session closed or unstuck).
    fn redraw_clawd(&mut self) {
        if let Some(c) = &self.clawd {
            c.on_event(&Event::default());
        }
    }

    /// A row of clawd's menu was clicked.
    pub(crate) fn clawd_row(&mut self, row: &str, id: String, verb: ClawdVerb) {
        let now = now();
        let after = sessions::close_after(&self.settings);
        let find = |d: &Daemon| d.cm.sessions.iter().find(|s| s.id == id).cloned();
        match verb {
            ClawdVerb::List => {
                self.cm.view = Some(View::List);
                self.draw_clawd_menu();
            }
            ClawdVerb::Open => {
                self.cm.view = Some(View::Session(id));
                self.draw_clawd_menu();
            }
            ClawdVerb::Back => {
                self.cm.view = Some(if id.is_empty() {
                    View::Menu
                } else {
                    View::List
                });
                self.draw_clawd_menu();
            }
            ClawdVerb::CloseOld | ClawdVerb::CloseIdle => {
                let (old, idle) = close_sets(&self.cm.sessions, now, after);
                let list = if verb == ClawdVerb::CloseOld {
                    old
                } else {
                    idle
                };
                let q = format!("Close {}?", sessions_n(list.len()));
                self.arm_row(row, q, WARN, Daemon::draw_clawd_menu, move |d| {
                    d.close_sessions(list)
                });
            }
            ClawdVerb::Close => {
                let Some(s) = find(self) else { return };
                let q = format!("Close {}?", s.project());
                self.arm_row(row, q, WARN, Daemon::draw_clawd_menu, move |d| {
                    d.close_sessions(vec![s])
                });
            }
            ClawdVerb::Unstick => {
                self.popup_close("clawd");
                let dir = mb_clawd::config::state_dir();
                let list = self.cm.sessions.clone();
                self.spawn(
                    move || sessions::unstick(&dir, &list),
                    |d, _| d.redraw_clawd(),
                );
            }
            ClawdVerb::GoTo => {
                self.popup_close("clawd");
                if let Some(s) = find(self) {
                    self.spawn(
                        move || sessions::go_to(&s),
                        |_, r| {
                            if let Err(e) = r {
                                eprintln!("minbar: clawd: {e}");
                            }
                        },
                    );
                }
            }
            ClawdVerb::Copy => {
                self.popup_close("clawd");
                if let Some(s) = find(self) {
                    let cmd = s.resume_command();
                    self.spawn(move || sessions::copy(&cmd), |_, _| {});
                }
            }
        }
    }

    /// Close `list`, side by side (each waits up to a few seconds for its
    /// CLI), then redraw the clawds.
    fn close_sessions(&mut self, list: Vec<Session>) {
        self.popup_close("clawd");
        let dir = mb_clawd::config::state_dir();
        self.spawn(
            move || {
                let workers: Vec<_> = list
                    .into_iter()
                    .map(|s| {
                        let dir = dir.clone();
                        std::thread::spawn(move || sessions::close(&dir, &s))
                    })
                    .collect();
                workers
                    .into_iter()
                    .filter_map(|w| w.join().ok())
                    .filter_map(Result::err)
                    .collect::<Vec<String>>()
            },
            |d, errors| {
                for e in errors {
                    eprintln!("minbar: clawd: {e}");
                }
                d.redraw_clawd();
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn session(id: &str, state: &str, idle: i64, now: i64) -> Session {
        Session {
            id: id.into(),
            state: state.into(),
            last: now - idle,
            pid: Some(7),
            cwd: Some(PathBuf::from(format!("/home/me/{id}"))),
            memory: 1 << 30,
            procs: 5,
            tab: None,
        }
    }

    fn labels(rows: &[MenuRow]) -> Vec<String> {
        rows.iter().map(|r| r.label.clone()).collect()
    }

    #[test]
    fn the_menu_counts_what_each_row_takes() {
        let now = 10_000_000;
        let day = 24 * 3600;
        let list = [
            session("a", "working", 5, now),
            session("b", "idle", 60, now),
            session("c", "idle", 2 * day, now),
            session("d", "waiting", 9 * day, now),
            session("e", "working", 6 * day, now),
        ];
        assert_eq!(
            labels(&menu_rows(&list, now, day)),
            [
                "5 sessions · 5.0 GB",
                "Close idle over a day (2 · 2.0 GB)",
                "Close all idle (3 · 3.0 GB)",
                "Unstick 1 session",
                "Sessions…",
            ]
        );
        // Only the old ones idle: no second Close row.
        let quiet = [session("c", "idle", 2 * day, now)];
        assert_eq!(
            labels(&menu_rows(&quiet, now, 12 * 3600)),
            [
                "1 session · 1.0 GB",
                "Close idle over 12 h (1 · 1.0 GB)",
                "Sessions…"
            ]
        );
        assert_eq!(
            labels(&menu_rows(&[], now, day)),
            ["No Claude Code sessions"]
        );
    }

    #[test]
    fn a_session_and_the_list() {
        let now = 10_000_000;
        let mut s = session("minbar", "idle", 3600, now);
        s.tab = Some("w1:t1".into());
        assert_eq!(
            labels(&session_rows(std::slice::from_ref(&s), "minbar", now)),
            [
                "minbar · idle 1 h · 1.0 GB",
                "Back",
                "Go to (Herdr)",
                "Copy resume command",
                "Close"
            ]
        );
        // Waiting on you: no Close; not in Herdr: no Go to.
        let w = session("w", "waiting", 60, now);
        assert_eq!(
            labels(&session_rows(&[w], "w", now)),
            ["w · waiting 1 min · 1.0 GB", "Back", "Copy resume command"]
        );
        let many: Vec<Session> = (0..30)
            .map(|i| session(&format!("s{i}"), "idle", i, now))
            .collect();
        let rows = list_rows(&many, now);
        assert_eq!(rows.len(), 1 + LIST_MAX + 1);
        assert_eq!(rows.last().unwrap().label, "6 more (minbar clawd sessions)");
        assert_eq!(dot_color(&many[0], now), MUTED);
    }
}
