//! clawd.ctl.sh, the `sketchybar-clawd` command (`minbar clawd`): how many
//! sessions the bar shows before folding the rest into "+K".
//!
//!   sketchybar-clawd            what the bar is showing right now
//!   sketchybar-clawd 12         up to 12, then "+K"   (also: max 12)
//!   sketchybar-clawd reset      back to the rc's CLAWD_HERD_MAX / CLAWD_STRIP_MAX
//!
//! The number goes to the state dir's `cap`, which the widget and the render
//! both read, so it outlives a reload. Herd slots are items only the rc can
//! add, so a number above the pool the bar built costs one reload, done here.
//! In hero mode there is no pool: the dot strip just changes length.

use std::path::Path;

use crate::config::{cap_override, parse_num, Config};
use crate::store::{file_name, files_in, hibernating, now, read_state, Store};

const USAGE: &str = "usage: sketchybar-clawd [N | reset | status]

  sketchybar-clawd          what the bar is showing right now
  sketchybar-clawd 12       show up to 12 sessions, then \"+K\"   (also: max 12)
  sketchybar-clawd reset    back to the rc's CLAWD_HERD_MAX / CLAWD_STRIP_MAX
";

/// Is `sketchybar` on the PATH clawd.ctl.sh searched (Homebrew, Nix and the
/// system dirs ahead of the caller's)? Without it the shell only said the cap
/// applies at the next reload; the message stays tied to the same test.
fn sketchybar_on_path() -> bool {
    let home = mb_conf::home();
    let mut dirs: Vec<std::path::PathBuf> = [
        "/opt/homebrew/bin",
        "/usr/local/bin",
        "/run/current-system/sw/bin",
    ]
    .iter()
    .map(std::path::PathBuf::from)
    .collect();
    dirs.push(home.join(".nix-profile/bin"));
    dirs.push("/usr/bin".into());
    dirs.push("/bin".into());
    if let Some(p) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&p));
    }
    dirs.iter().any(|d| is_executable(&d.join("sketchybar")))
}

fn is_executable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p)
        .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

struct Ctl {
    cfg: Config,
    has_sb: bool,
}

impl Ctl {
    /// Slots the running bar has: only the widget writes this line, so without
    /// it the bar needs a reload before a cap above the rc value can be drawn.
    fn bar_pool(&self) -> Option<String> {
        let text = std::fs::read_to_string(self.cfg.state_dir.join("clawd.env")).ok()?;
        text.lines()
            .find_map(|l| l.strip_prefix("CLAWD_HERD_POOL=").map(String::from))
    }

    fn sessions(&self) -> i64 {
        files_in(&self.cfg.state_dir.join("sessions")).len() as i64
    }

    /// Sessions folded into the hibernation clawd: idle, with no subagent
    /// still running, for CLAWD_HIBERNATE_AFTER. They hold no slot.
    fn hibernating(&self) -> i64 {
        let store = Store::new(&self.cfg.state_dir);
        let now = now();
        let after = self.cfg.n("hibernate_after");
        store
            .session_files()
            .iter()
            .filter(|f| {
                let mut st = read_state(f);
                if store.has_agents(&file_name(f)) {
                    st = "working".into();
                }
                hibernating(f, &st, now, after)
            })
            .count() as i64
    }

    fn redraw(&self) {
        if !self.has_sb {
            println!("  (sketchybar not on PATH — takes effect on the next reload)");
            return;
        }
        let _ = sbar::Bar::new().trigger("claude_state", &[]);
    }

    fn status(&self) -> i32 {
        let ov = cap_override(&self.cfg.state_dir);
        let (rc_cap, what) = if self.cfg.herd() {
            (self.cfg.herd_max.clone(), "clawds")
        } else {
            (self.cfg.strip_max.clone(), "dots")
        };
        let (cap, src) = match ov {
            Some(v) => (v, format!("set by sketchybar-clawd; rc says {rc_cap}")),
            None => (rc_cap, "the rc default".to_string()),
        };
        let n = self.sessions();
        let h = self.hibernating();
        let over = n - h - parse_num(&cap, 0);
        println!("cap:      up to {cap} {what}, then +K   ({src})");
        let mut note = String::new();
        if over > 0 {
            note = format!("+{over} folded");
        }
        if h > 0 {
            if !note.is_empty() {
                note.push_str(", ");
            }
            note.push_str(&format!("{h} hibernating"));
        }
        if note.is_empty() {
            println!("sessions: {n}");
        } else {
            println!("sessions: {n}  ({note})");
        }
        if self.cfg.herd() {
            match self.bar_pool() {
                Some(p) if !p.is_empty() => {
                    println!("pool:     {p} slots — a cap above this reloads SketchyBar")
                }
                _ => println!(
                    "pool:     unknown — the bar hasn't loaded this version of the widget yet"
                ),
            }
        }
        0
    }

    fn set_cap(&self, n: &str) -> i32 {
        if n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) {
            return die(&format!(
                "expected a number, got '{n}' (try: sketchybar-clawd 12)"
            ));
        }
        let v = parse_num(n, 0);
        if v < 1 {
            return die(
                "the cap must be at least 1 — 'sketchybar-clawd reset' restores the rc default",
            );
        }
        let cap_file = self.cfg.state_dir.join("cap");
        let tmp = self.cfg.state_dir.join("cap.tmp");
        let _ = std::fs::create_dir_all(&self.cfg.state_dir);
        if std::fs::write(&tmp, format!("{n}\n"))
            .and_then(|_| std::fs::rename(&tmp, &cap_file))
            .is_err()
        {
            return die(&format!("cannot write {}", cap_file.display()));
        }
        if self.cfg.herd() {
            let pool = self.bar_pool().filter(|p| !p.is_empty());
            let grows = match &pool {
                None => true,
                Some(p) => v > parse_num(p, i64::MAX),
            };
            if grows {
                if !self.has_sb {
                    println!("up to {n} clawds, then +K  (sketchybar not on PATH — takes effect on the next reload)");
                    return 0;
                }
                let from = pool.map(|p| format!(" from {p}")).unwrap_or_default();
                println!(
                    "up to {n} clawds, then +K — growing the slot pool{from}, reloading SketchyBar"
                );
                // The widget re-reads the cap at load and sizes the pool to it.
                return match sbar::Bar::new().send(&["--reload"]) {
                    Ok(()) | Err(sbar::Error::NotRunning(_)) => 0,
                    Err(_) => 1,
                };
            }
            println!("up to {n} clawds, then +K");
        } else {
            println!("up to {n} dots, then +K");
        }
        self.redraw();
        0
    }

    fn reset_cap(&self) -> i32 {
        let _ = std::fs::remove_file(self.cfg.state_dir.join("cap"));
        let _ = std::fs::remove_file(self.cfg.state_dir.join("cap.tmp"));
        if self.cfg.herd() {
            println!(
                "back to the rc default: up to {} clawds, then +K",
                self.cfg.herd_max
            );
        } else {
            println!(
                "back to the rc default: up to {} dots, then +K",
                self.cfg.strip_max
            );
        }
        self.redraw();
        0
    }
}

fn die(msg: &str) -> i32 {
    eprintln!("sketchybar-clawd: {msg}");
    1
}

pub fn main(args: &[String]) -> i32 {
    let ctl = Ctl {
        cfg: Config::for_ctl(&mb_conf::minbar_root()),
        has_sb: sketchybar_on_path(),
    };
    let a0 = args.first().map(String::as_str).unwrap_or("");
    match a0 {
        "" | "status" => ctl.status(),
        "reset" | "default" => ctl.reset_cap(),
        "max" => ctl.set_cap(args.get(1).map(String::as_str).unwrap_or("")),
        "-h" | "--help" | "help" => {
            print!("{USAGE}");
            0
        }
        s => match s.strip_prefix("max=") {
            Some(n) => ctl.set_cap(n),
            None => ctl.set_cap(s),
        },
    }
}
