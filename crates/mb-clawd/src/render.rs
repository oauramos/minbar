//! clawd.plugin.sh's two layouts, as commands for one message each:
//!   herd: one clawd per session, sorted by start time, capped then "+K";
//!   hero: one mascot for the most urgent session, plus a glyph strip.
//! Either way the box border turns orange while any session waits on you, and
//! a session running subagents wears their count over its head. Sessions idle
//! past CLAWD_HIBERNATE_AFTER fold into one hibernation clawd (hero: one
//! "z<N>" strip entry) wearing their count, outside the cap.
//!
//! The commands come out in the order the shell ran its `sketchybar` calls,
//! so one batch does what that run did.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use sbar::Batch;

use crate::config::{cap_override, Config, Style};
use crate::store::{eff_state, file_name, hibernating, read_state, Store};

/// What the hero's mascot should do after a render.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HeroAnim {
    /// A static pose, already set in the batch: no animation.
    Stop,
    /// Cycle `frames` every `ms` milliseconds.
    Run { ms: i64, frames: Vec<String> },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Output {
    /// The herd's commands, and its animation manifest: each animated slot and
    /// the frames it cycles through (empty: nothing animates).
    Herd {
        batch: Batch,
        manifest: Vec<(String, Vec<String>)>,
    },
    Hero {
        batch: Batch,
        anim: HeroAnim,
    },
}

pub struct Renderer {
    pub cfg: Config,
    pub store: Store,
    /// The image each item was last given, for the herd ticks to skip frames
    /// already on screen.
    pub shown: HashMap<String, String>,
}

impl Renderer {
    pub fn new(cfg: Config) -> Renderer {
        let store = Store::new(&cfg.state_dir);
        Renderer {
            cfg,
            store,
            shown: HashMap::new(),
        }
    }

    /// The caps in force: `sketchybar-clawd N` overrides both, and the herd
    /// can't outgrow the slots the widget built.
    fn caps(&self) -> (i64, i64) {
        let mut herd_max = self.cfg.n("herd_max");
        let mut strip_max = self.cfg.n("strip_max");
        if let Some(cap) = cap_override(&self.cfg.state_dir) {
            let cap = crate::config::parse_num(&cap, herd_max);
            herd_max = cap;
            strip_max = cap;
        }
        let pool = self.cfg.n("herd_pool");
        if herd_max > pool {
            herd_max = pool;
        }
        (herd_max, strip_max)
    }

    pub fn render(&mut self, now: i64) -> Output {
        if self.cfg.herd() {
            let (batch, manifest) = self.herd(now);
            Output::Herd { batch, manifest }
        } else {
            let (batch, anim) = self.hero(now);
            Output::Hero { batch, anim }
        }
    }

    /// Set an item's image, falling back to the open frame when a frame file
    /// is missing (a half-deleted recolour cache) so clawd never vanishes.
    /// Glyph styles put the frame in the icon.
    pub fn img_set(&mut self, b: &mut Batch, item: &str, frame: &str) {
        if self.cfg.style == Style::Image {
            let f = if Path::new(frame).is_file() {
                frame.to_string()
            } else {
                self.cfg.f_open()
            };
            b.set(item, [format!("background.image={f}")]);
            self.shown.insert(item.to_string(), f);
        } else {
            b.set(item, [format!("icon={frame}")]);
        }
    }

    fn set_border(&self, b: &mut Batch, state: &str) {
        let c = if state == "waiting" {
            &self.cfg.border_wait
        } else {
            &self.cfg.border
        };
        b.set("clawd_box", [format!("background.border_color={c}")]);
    }

    /// "" when off or none, "3", or "9+" past CLAWD_AGENT_MAX.
    fn agent_badge(&self, n: i64) -> String {
        if self.cfg.show_agents != "1" || n <= 0 {
            return String::new();
        }
        if n > self.cfg.n("agent_max") {
            format!("{}+", self.cfg.agent_max)
        } else {
            n.to_string()
        }
    }

    /// An item's two badges: the agent count over the head (icon, top-left)
    /// and "?" when the session wants you (label, top-right). SketchyBar only
    /// honours icon.align / label.align inside a fixed width, so each drawn
    /// badge gets an explicit slice of the item: alone the whole width,
    /// together half each. Glyph styles spend the icon on the mascot, so both
    /// share the label ("?", "2", "?2").
    fn set_badges(&self, b: &mut Batch, item: &str, state: &str, count: i64) {
        let mut ask = if state == "waiting" {
            self.cfg.ask_glyph.clone()
        } else {
            String::new()
        };
        let num = self.agent_badge(count);
        let mut lw = None;
        if self.cfg.style == Style::Image {
            let w = self.cfg.n("img_width");
            let (mut iw, mut lwn) = (self.cfg.img_width.clone(), self.cfg.img_width.clone());
            if !num.is_empty() && !ask.is_empty() {
                iw = (w / 2).to_string();
                lwn = (w - w / 2).to_string();
            }
            lw = Some(format!("label.width={lwn}"));
            if !num.is_empty() {
                b.set(
                    item,
                    [
                        format!("icon={num}"),
                        format!("icon.width={iw}"),
                        "icon.drawing=on".into(),
                    ],
                );
            } else {
                b.set(item, ["icon.drawing=off"]);
            }
        } else {
            ask.push_str(&num);
        }
        if !ask.is_empty() {
            let mut props = vec![format!("label={ask}")];
            props.extend(lw);
            props.push("label.drawing=on".into());
            b.set(item, props);
        } else {
            b.set(item, ["label.drawing=off"]);
        }
    }

    /// The live sessions in glob order, dropping the stale ones on the way.
    fn live_sessions(&self, now: i64) -> Vec<PathBuf> {
        let pid_check = self.cfg.pid_check == "1";
        let ttl = self.cfg.n("session_ttl");
        let mut out = Vec::new();
        for f in self.store.session_files() {
            if self.store.stale(&f, now, pid_check, ttl) {
                self.store.drop_session(&file_name(&f));
                continue;
            }
            out.push(f);
        }
        out
    }

    fn effective(&self, f: &Path, now: i64) -> (String, i64) {
        let ac = self
            .store
            .agent_count(&file_name(f), now, self.cfg.n("agent_ttl"));
        (eff_state(&read_state(f), ac), ac)
    }

    fn herd_frames(&self, state: &str) -> Vec<String> {
        if state == "working" {
            vec![self.cfg.f_hup(), self.cfg.f_hdown()]
        } else {
            Vec::new()
        }
    }

    fn herd_static(&self, state: &str) -> String {
        match state {
            "error" => self.cfg.f_dead(),
            "waiting" => self.cfg.f_wait(),
            _ => self.cfg.f_sleep(),
        }
    }

    fn herd(&mut self, now: i64) -> (Batch, Vec<(String, Vec<String>)>) {
        let (herd_max, _) = self.caps();
        let pool = self.cfg.n("herd_pool");
        let after = self.cfg.n("hibernate_after");

        // Sorted by birth time for a stable left-to-right order (`sort -n`,
        // whose last resort on a tie is the whole line: the path).
        let mut all: Vec<(i64, PathBuf)> = self
            .live_sessions(now)
            .into_iter()
            .map(|f| (crate::store::birthtime(&f).unwrap_or(0), f))
            .collect();
        all.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));

        // Sessions asleep past CLAWD_HIBERNATE_AFTER leave the line for the one
        // hibernation clawd, so they never crowd the live ones into "+K".
        let mut list: Vec<(PathBuf, String, i64)> = Vec::new();
        let mut hib = 0;
        for (_, f) in &all {
            let (st, ac) = self.effective(f, now);
            if hibernating(f, &st, now, after) {
                hib += 1;
            } else {
                list.push((f.clone(), st, ac));
            }
        }
        let count = list.len() as i64;
        let shown = count.min(herd_max).max(0) as usize;
        // The blinking call to action means nobody at all, not even asleep.
        let nobody = count == 0 && hib == 0;
        // The border scans every session, the folded and hibernating ones too:
        // a waiting session in "+K" must still glow the box.
        let anywait = all.iter().any(|(_, f)| read_state(f) == "waiting");

        // The manifest the animation works from; slots not in it stay still.
        let mut manifest = Vec::new();
        for (i, (_, st, _)) in list.iter().take(shown).enumerate() {
            let hf = self.herd_frames(st);
            if !hf.is_empty() {
                manifest.push((format!("clawd.s{i}"), hf));
            }
        }
        if nobody {
            manifest.push(("clawd.s0".to_string(), self.cfg.blink_frames()));
        }

        let mut b = Batch::new();
        let mut i = 0usize;
        for (_, st, ac) in list.iter().take(shown) {
            let slot = format!("clawd.s{i}");
            let hf = self.herd_frames(st);
            let frame = hf.first().cloned().unwrap_or_else(|| self.herd_static(st));
            self.img_set(&mut b, &slot, &frame);
            self.set_badges(&mut b, &slot, st, *ac);
            b.set(&slot, ["drawing=on"]);
            i += 1;
        }
        if nobody {
            let open = self.cfg.blink_open();
            self.img_set(&mut b, "clawd.s0", &open);
            self.set_badges(&mut b, "clawd.s0", "ok", 0);
            b.set("clawd.s0", ["drawing=on"]);
            i = 1;
        }
        // The rest of the pool, hidden in one go (a couple of dozen slots).
        while (i as i64) < pool {
            b.set(&format!("clawd.s{i}"), ["drawing=off"]);
            i += 1;
        }

        let over = count - shown as i64;
        if over > 0 {
            b.set(
                "clawd.more",
                [
                    format!("label=+{over}"),
                    "label.drawing=on".into(),
                    "drawing=on".into(),
                ],
            );
        } else {
            b.set("clawd.more", ["drawing=off"]);
        }

        // The hibernation clawd: asleep, wearing how many it stands for. Shown
        // even for one, so it never passes for an ordinary nap.
        if hib > 0 {
            let sleep = self.cfg.f_sleep();
            self.img_set(&mut b, "clawd.hibernate", &sleep);
            b.set(
                "clawd.hibernate",
                [format!("icon={hib}"), "drawing=on".into()],
            );
        } else {
            b.set("clawd.hibernate", ["drawing=off"]);
        }

        self.set_border(&mut b, if anywait { "waiting" } else { "ok" });
        (b, manifest)
    }

    fn hero(&mut self, now: i64) -> (Batch, HeroAnim) {
        let (_, strip_max) = self.caps();
        let after = self.cfg.n("hibernate_after");
        let (mut n_wait, mut n_err, mut n_work, mut n_idle, mut total, mut n_agents, mut n_hib) =
            (0i64, 0i64, 0i64, 0i64, 0i64, 0i64, 0i64);
        for f in self.live_sessions(now) {
            let (st, ac) = self.effective(&f, now);
            // the hero's badge counts the agents of every session
            n_agents += ac;
            if hibernating(&f, &st, now, after) {
                n_hib += 1;
                continue;
            }
            match st.as_str() {
                "waiting" => n_wait += 1,
                "error" => n_err += 1,
                "working" => n_work += 1,
                _ => n_idle += 1,
            }
            total += 1;
        }

        let mut b = Batch::new();
        let dots = self.cfg.show_dots == "1";
        // Nobody at all (image style): one neutral white clawd blinks, a
        // "start me" call to action, no strip.
        if total == 0 && n_hib == 0 && self.cfg.style == Style::Image {
            if dots {
                b.set("clawd.sessions", ["label=", "label.drawing=off"]);
            }
            self.set_border(&mut b, "ok");
            self.set_badges(&mut b, "clawd", "ok", 0);
            let ms = self.cfg.n("blink_ms");
            return (
                b,
                HeroAnim::Run {
                    ms,
                    frames: self.cfg.blink_frames(),
                },
            );
        }

        let top = if n_wait > 0 {
            "waiting"
        } else if n_err > 0 {
            "error"
        } else if n_work > 0 {
            "working"
        } else {
            "idle"
        };

        // The strip: urgency-sorted glyphs, capped, then "+K", then "z<N>".
        let sep = self.cfg.dot_sep.clone();
        let mut strip = String::new();
        let mut shown = 0i64;
        let groups = [
            (self.cfg.dot_wait.clone(), n_wait),
            (self.cfg.dot_err.clone(), n_err),
            (self.cfg.dot_work.clone(), n_work),
            (self.cfg.dot_idle.clone(), n_idle),
        ];
        'groups: for (glyph, mut c) in groups {
            while c > 0 {
                if shown >= strip_max {
                    continue 'groups;
                }
                if !strip.is_empty() {
                    strip.push_str(&sep);
                }
                strip.push_str(&glyph);
                shown += 1;
                c -= 1;
            }
        }
        let hidden = total - shown;
        if hidden > 0 {
            strip.push_str(&format!("{sep}+{hidden}"));
        }
        if n_hib > 0 {
            if !strip.is_empty() {
                strip.push_str(&sep);
            }
            strip.push_str(&format!("{}{n_hib}", self.cfg.dot_hibernate));
        }
        if dots {
            b.set(
                "clawd.sessions",
                [format!("label={strip}"), "label.drawing=on".into()],
            );
        }

        self.set_border(&mut b, top);
        self.set_badges(&mut b, "clawd", top, n_agents);

        let (ms, frames) = self.cfg.hero_anim(top);
        if ms == 0 {
            // A static pose needs no animation.
            self.img_set(&mut b, "clawd", &frames.join(" "));
            (b, HeroAnim::Stop)
        } else {
            (b, HeroAnim::Run { ms, frames })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn settings(pairs: &[(&str, &str)]) -> mb_conf::Settings {
        let raw: BTreeMap<String, String> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        mb_conf::Settings::from_raw(raw)
    }

    fn renderer(name: &str, pairs: &[(&str, &str)]) -> (Renderer, PathBuf) {
        let dir =
            std::env::temp_dir().join(format!("mb-clawd-render-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for d in ["sessions", "agents", "owners"] {
            std::fs::create_dir_all(dir.join(d)).unwrap();
        }
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut cfg = Config::for_minbar_in(&settings(pairs), &root, dir.clone());
        cfg.grow_pool();
        (Renderer::new(cfg), dir)
    }

    /// `--set <item> … <prop> …` within one group.
    fn has(b: &Batch, item: &str, prop: &str) -> bool {
        let mut cur: Option<&str> = None;
        let mut i = 0;
        while i < b.args.len() {
            let a = b.args[i].as_str();
            if a == "--set" {
                cur = b.args.get(i + 1).map(String::as_str);
                i += 2;
                continue;
            }
            if a.starts_with("--") {
                cur = None;
            } else if cur == Some(item) && a == prop {
                return true;
            }
            i += 1;
        }
        false
    }

    #[test]
    fn minbar_defaults_and_overrides() {
        let (r, _) = renderer("defaults", &[]);
        assert_eq!(r.cfg.color_work, "ef7139");
        assert_eq!(r.cfg.img_width, "26");
        assert_eq!(r.cfg.img_pad_left, "12");
        assert_eq!(r.cfg.ask_font, mb_conf::theme::BADGE_FONT);
        assert_eq!(r.cfg.agent_font, mb_conf::theme::BADGE_FONT);
        assert_eq!(r.cfg.agent_yoff, "7");
        assert_eq!(r.cfg.frame_ms, "150");
        let (r, _) = renderer(
            "mini",
            &[
                ("MINBAR_VARIANT", "mini"),
                ("CLAWD_IMG_WIDTH", "30"),
                ("CLAWD_RADIUS", ""),
            ],
        );
        assert_eq!(
            (r.cfg.frame_ms.as_str(), r.cfg.herd_ms.as_str()),
            ("450", "450")
        );
        assert_eq!(r.cfg.img_pad_left, "10");
        assert_eq!(r.cfg.img_width, "30");
        assert_eq!(r.cfg.radius, "9", "empty counts as unset");
    }

    #[test]
    fn herd_working_and_waiting() {
        let (mut r, dir) = renderer("herd", &[]);
        std::fs::write(dir.join("sessions/a"), "working").unwrap();
        std::fs::write(dir.join("sessions/b"), "waiting").unwrap();
        let Output::Herd { batch, manifest } = r.render(crate::store::now()) else {
            panic!("herd")
        };
        assert_eq!(manifest.len(), 1);
        assert_eq!(manifest[0].0, "clawd.s0");
        assert!(has(&batch, "clawd.s1", "label=?"));
        assert!(has(&batch, "clawd.s2", "drawing=off"));
        assert!(has(&batch, "clawd.more", "drawing=off"));
        assert!(has(
            &batch,
            "clawd_box",
            "background.border_color=0xffd97757"
        ));
    }

    #[test]
    fn nobody_blinks_and_hibernation_counts() {
        let (mut r, dir) = renderer("blink", &[]);
        let Output::Herd { manifest, .. } = r.render(crate::store::now()) else {
            panic!("herd")
        };
        assert_eq!(
            manifest,
            vec![("clawd.s0".to_string(), r.cfg.blink_frames())]
        );
        let f = dir.join("sessions/z");
        std::fs::write(&f, "idle").unwrap();
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(7200);
        std::fs::File::options()
            .write(true)
            .open(&f)
            .unwrap()
            .set_modified(old)
            .unwrap();
        let Output::Herd { batch, manifest } = r.render(crate::store::now()) else {
            panic!("herd")
        };
        assert!(
            manifest.is_empty(),
            "a hibernating session is somebody: no blink"
        );
        assert!(has(&batch, "clawd.hibernate", "icon=1"));
    }

    #[test]
    fn hero_strip_and_badges() {
        let (mut r, dir) = renderer("hero", &[("CLAWD_MODE", "hero"), ("CLAWD_STRIP_MAX", "2")]);
        for (s, st) in [
            ("a", "working"),
            ("b", "idle"),
            ("c", "error"),
            ("d", "idle"),
        ] {
            std::fs::write(dir.join("sessions").join(s), st).unwrap();
        }
        std::fs::create_dir_all(dir.join("agents/b")).unwrap();
        for i in 0..12 {
            std::fs::write(dir.join(format!("agents/b/x{i}")), "").unwrap();
        }
        let Output::Hero { batch, anim } = r.render(crate::store::now()) else {
            panic!("hero")
        };
        assert_eq!(
            anim,
            HeroAnim::Stop,
            "error outranks working: a static pose"
        );
        // capped at two: the error, one working (b counts as working, it has
        // agents); the other working one and idle d fold into +2
        assert!(
            has(&batch, "clawd.sessions", "label=✗ ● +2"),
            "{:?}",
            batch.args
        );
        assert!(has(&batch, "clawd", "icon=9+"));
    }
}
