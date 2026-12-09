//! Every CLAWD_* setting, resolved the way the shell layered them.
//!
//! In MinBar the rc set its own defaults first (`: "${CLAWD_COLOR:=f5f5f7}"`,
//! minbarrc's clawd block), then clawd.lib.sh filled what was still empty
//! (`CLAWD_X="${CLAWD_X:-default}"`). A value comes from minbar.conf (sourced
//! into the rc's shell) or else the environment; empty counts as unset at both
//! steps. `minbar clawd` (clawd.ctl.sh) read neither minbar.conf nor the rc's
//! defaults: the environment, then the `clawd.env` the widget wrote at load.

use std::path::{Path, PathBuf};

use crate::frames;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    Image,
    Braille,
    Ascii,
    Blocks,
}

/// Where the state store lives: `${XDG_CACHE_HOME:-$HOME/.cache}/sketchybar-clawd`.
pub fn state_dir() -> PathBuf {
    let base = match std::env::var_os("XDG_CACHE_HOME") {
        Some(p) if !p.is_empty() => PathBuf::from(p),
        _ => mb_conf::home().join(".cache"),
    };
    base.join("sketchybar-clawd")
}

/// The runtime cap `sketchybar-clawd N` leaves behind, when it is a number of
/// at least 1 (garbage in the file must not blank the bar: the rc value stays).
pub fn cap_override(state_dir: &Path) -> Option<String> {
    let text = std::fs::read_to_string(state_dir.join("cap")).ok()?;
    let v: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    if v.is_empty() || !v.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    (parse_num(&v, 0) >= 1).then_some(v)
}

/// A shell number: digits with an optional sign, else `default` (where the
/// shell's `[ -gt ]` would have failed).
pub fn parse_num(s: &str, default: i64) -> i64 {
    s.trim().parse::<i64>().unwrap_or(default)
}

/// One layer of values: Some (even empty) when that layer sets the key.
type Layer<'a> = dyn Fn(&str) -> Option<String> + 'a;

#[derive(Clone, Debug)]
pub struct Config {
    pub style: Style,
    /// CLAWD_STYLE as clawd.env writes it ("image" for anything unknown).
    pub style_raw: String,
    pub position: String,
    pub mode_raw: String,
    pub herd_max: String,
    pub herd_pool: String,
    pub herd_ms: String,
    pub fg: String,
    pub img_scale: String,
    pub img_width: String,
    pub img_pad_left: String,
    pub color: String,
    pub dead_color: String,
    pub color_work: String,
    pub color_idle: String,
    pub color_wait: String,
    pub icon_font: String,
    pub frame_ms: String,
    pub blink_ms: String,
    pub ask_glyph: String,
    pub ask_color: String,
    pub ask_font: String,
    pub ask_yoff: String,
    pub show_agents: String,
    pub agent_color: String,
    pub agent_font: String,
    pub agent_yoff: String,
    pub agent_max: String,
    pub agent_ttl: String,
    pub hibernate_after: String,
    pub dot_hibernate: String,
    pub show_dots: String,
    pub dot_idle: String,
    pub dot_work: String,
    pub dot_wait: String,
    pub dot_err: String,
    pub dot_sep: String,
    pub dot_font: String,
    pub dot_color: String,
    pub strip_max: String,
    pub session_ttl: String,
    pub pid_check: String,
    pub bg: String,
    pub border: String,
    pub border_wait: String,
    pub border_width: String,
    pub radius: String,
    pub height: String,
    /// Image style: the frame dirs per state (one recoloured set per colour).
    pub frames_dir: String,
    pub dir_work: String,
    pub dir_idle: String,
    pub dir_wait: String,
    /// The frames clawd ships, never recoloured: the call-to-action blink.
    pub shipped_frames: PathBuf,
    pub state_dir: PathBuf,
}

/// How frame dirs are found: generated (the widget and the daemon, which
/// recolour the sprite per state) or only named (the ctl, which reads
/// clawd.env's paths and never draws).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Frames {
    Generate,
    FromLayer,
}

impl Config {
    /// MinBar's clawd: minbar.conf, else the environment, else minbarrc's
    /// defaults, else clawd.lib.sh's. The frames are recoloured on demand.
    pub fn for_minbar(settings: &mb_conf::Settings, root: &Path) -> Config {
        Self::for_minbar_in(settings, root, state_dir())
    }

    /// [`Config::for_minbar`] with the store somewhere else (tests).
    pub fn for_minbar_in(settings: &mb_conf::Settings, root: &Path, state_dir: PathBuf) -> Config {
        let theme = mb_conf::Theme::new(settings.font_size);
        let raw = &settings.raw;
        let layer = |k: &str| match raw.get(k) {
            Some(v) => Some(v.clone()),
            None => std::env::var(k).ok(),
        };
        let mini = settings.mini();
        let box_pad = if mini {
            mb_conf::theme::BOX_PAD_MINI
        } else {
            mb_conf::theme::BOX_PAD_CLASSIC
        };
        let rc = move |k: &str| -> Option<String> {
            Some(
                match k {
                    "CLAWD_COLOR" => "f5f5f7",
                    "CLAWD_COLOR_WORK" => "ef7139",
                    "CLAWD_COLOR_IDLE" => "888888",
                    "CLAWD_COLOR_WAIT" => "f5f5f7",
                    "CLAWD_BG" => mb_conf::theme::BOX_BG,
                    "CLAWD_BORDER" => mb_conf::theme::BOX_BORDER,
                    "CLAWD_RADIUS" => "9",
                    "CLAWD_IMG_SCALE" => "0.3",
                    "CLAWD_IMG_WIDTH" => "26",
                    "CLAWD_IMG_PAD_LEFT" => return Some(box_pad.to_string()),
                    "CLAWD_ASK_FONT" => mb_conf::theme::BADGE_FONT,
                    "CLAWD_DOT_FONT" => return Some(theme.font_text.clone()),
                    "CLAWD_AGENT_YOFF" => "7",
                    // mini is the laptop bar: every frame is a redraw, so a
                    // third to under half the work.
                    "CLAWD_FRAME_MS" | "CLAWD_HERD_MS" | "CLAWD_BLINK_MS" if mini => "450",
                    _ => return None,
                }
                .to_string(),
            )
        };
        Self::resolve(&layer, Some(&rc), root, state_dir, Frames::Generate)
    }

    /// clawd.ctl.sh's view: the environment, then clawd.env over it.
    pub fn for_ctl(root: &Path) -> Config {
        let dir = state_dir();
        let env_file: Vec<(String, String)> = std::fs::read_to_string(dir.join("clawd.env"))
            .map(|t| mb_conf::parse_shell_assignments(&t))
            .unwrap_or_default();
        let layer = |k: &str| match env_file.iter().rev().find(|(key, _)| key == k) {
            Some((_, v)) => Some(v.clone()),
            None => std::env::var(k).ok(),
        };
        Self::resolve(&layer, None, root, dir, Frames::FromLayer)
    }

    fn resolve(
        layer: &Layer,
        rc: Option<&Layer>,
        root: &Path,
        state_dir: PathBuf,
        frames: Frames,
    ) -> Config {
        // The value a script would see for `key` before clawd.lib.sh's own
        // default: the layer, else (MinBar only) the rc's `:=` default.
        let pre = |k: &str| -> String {
            let v = layer(k).unwrap_or_default();
            if !v.is_empty() {
                return v;
            }
            rc.and_then(|f| f(k)).unwrap_or_default()
        };
        let or = |k: &str, d: &str| -> String {
            let v = pre(k);
            if v.is_empty() {
                d.to_string()
            } else {
                v
            }
        };

        let style_in = pre("CLAWD_STYLE");
        let (style, style_raw) = match style_in.as_str() {
            "braille" => (Style::Braille, "braille"),
            "ascii" => (Style::Ascii, "ascii"),
            "blocks" => (Style::Blocks, "blocks"),
            _ => (Style::Image, "image"),
        };
        let fg = or("CLAWD_FG", "0xfff5f5f7");
        let color = or("CLAWD_COLOR", "ffffff");
        let ask_color = or("CLAWD_ASK_COLOR", &fg);
        let ask_font = or("CLAWD_ASK_FONT", "Hack Nerd Font:Bold:9.0");
        let ask_yoff = or("CLAWD_ASK_YOFF", "5");
        let dead_color = or("CLAWD_DEAD_COLOR", "7b7d7b");
        let color_work = or("CLAWD_COLOR_WORK", &color);
        let color_idle = or("CLAWD_COLOR_IDLE", &color);
        let color_wait = or("CLAWD_COLOR_WAIT", &color);

        let shipped_frames = frames::shipped_dir(root);
        let shipped = shipped_frames.to_string_lossy().into_owned();
        let (frames_dir, dir_work, dir_idle, dir_wait) = match frames {
            Frames::Generate if style == Style::Image => {
                let _ = std::fs::create_dir_all(&state_dir);
                let dir = |c: &str| {
                    frames::frames_for(c, &dead_color, &state_dir, &shipped_frames)
                        .to_string_lossy()
                        .into_owned()
                };
                let (w, i, t) = (dir(&color_work), dir(&color_idle), dir(&color_wait));
                (t.clone(), w, i, t)
            }
            Frames::Generate => (
                shipped.clone(),
                shipped.clone(),
                shipped.clone(),
                shipped.clone(),
            ),
            Frames::FromLayer => {
                let f = or("CLAWD_FRAMES_DIR", &shipped);
                (
                    f.clone(),
                    or("CLAWD_DIR_WORK", &f),
                    or("CLAWD_DIR_IDLE", &f),
                    or("CLAWD_DIR_WAIT", &f),
                )
            }
        };

        Config {
            style,
            style_raw: style_raw.to_string(),
            position: or("CLAWD_POSITION", "right"),
            mode_raw: or("CLAWD_MODE", "herd"),
            herd_max: or("CLAWD_HERD_MAX", "6"),
            herd_pool: or("CLAWD_HERD_POOL", "24"),
            herd_ms: or("CLAWD_HERD_MS", "180"),
            img_scale: or("CLAWD_IMG_SCALE", "0.4"),
            img_width: or("CLAWD_IMG_WIDTH", "34"),
            img_pad_left: or("CLAWD_IMG_PAD_LEFT", "0"),
            icon_font: or("CLAWD_ICON_FONT", "Hack Nerd Font:Bold:12.0"),
            frame_ms: or("CLAWD_FRAME_MS", "150"),
            blink_ms: or("CLAWD_BLINK_MS", "200"),
            ask_glyph: or("CLAWD_ASK_GLYPH", "?"),
            show_agents: or("CLAWD_SHOW_AGENTS", "1"),
            agent_color: or("CLAWD_AGENT_COLOR", &ask_color),
            agent_font: or("CLAWD_AGENT_FONT", &ask_font),
            agent_yoff: or("CLAWD_AGENT_YOFF", &ask_yoff),
            agent_max: or("CLAWD_AGENT_MAX", "9"),
            agent_ttl: or("CLAWD_AGENT_TTL", "3600"),
            hibernate_after: or("CLAWD_HIBERNATE_AFTER", "3600"),
            dot_hibernate: or("CLAWD_DOT_HIBERNATE", "z"),
            show_dots: or("CLAWD_SHOW_DOTS", "1"),
            dot_idle: or("CLAWD_DOT_IDLE", "○"),
            dot_work: or("CLAWD_DOT_WORK", "●"),
            dot_wait: or("CLAWD_DOT_WAIT", "◐"),
            dot_err: or("CLAWD_DOT_ERR", "✗"),
            dot_sep: or("CLAWD_DOT_SEP", " "),
            dot_font: or("CLAWD_DOT_FONT", "Hack Nerd Font:Bold:14.0"),
            dot_color: or("CLAWD_DOT_COLOR", &fg),
            strip_max: or("CLAWD_STRIP_MAX", "8"),
            session_ttl: or("CLAWD_SESSION_TTL", "28800"),
            pid_check: or("CLAWD_PID_CHECK", "1"),
            bg: or("CLAWD_BG", "0x22ffffff"),
            border: or("CLAWD_BORDER", "0x33ffffff"),
            border_wait: or("CLAWD_BORDER_WAIT", "0xffd97757"),
            border_width: or("CLAWD_BORDER_WIDTH", "1"),
            radius: or("CLAWD_RADIUS", "8"),
            height: or("CLAWD_HEIGHT", "26"),
            fg,
            color,
            dead_color,
            color_work,
            color_idle,
            color_wait,
            ask_color,
            ask_font,
            ask_yoff,
            frames_dir,
            dir_work,
            dir_idle,
            dir_wait,
            shipped_frames,
            state_dir,
        }
    }

    /// One clawd per session (herd), else the hero and its dot strip. The herd
    /// needs the image style.
    pub fn herd(&self) -> bool {
        self.mode_raw == "herd" && self.style == Style::Image
    }

    /// The slots the widget builds: CLAWD_HERD_POOL, never fewer than the rc
    /// cap or a runtime cap already asks for.
    pub fn grow_pool(&mut self) {
        // `[ "$POOL" -ge "$MAX" ] || POOL="$MAX"`: a test that can't compare
        // (not numbers) takes the other side too.
        let ge = |a: &str, b: &str| matches!((a.trim().parse::<i64>(), b.trim().parse::<i64>()), (Ok(x), Ok(y)) if x >= y);
        if !ge(&self.herd_pool, &self.herd_max) {
            self.herd_pool = self.herd_max.clone();
        }
        if let Some(cap) = cap_override(&self.state_dir) {
            if !ge(&self.herd_pool, &cap) {
                self.herd_pool = cap;
            }
        }
    }

    pub fn n(&self, field: &str) -> i64 {
        let (v, d) = match field {
            "herd_max" => (&self.herd_max, 6),
            "herd_pool" => (&self.herd_pool, 24),
            "herd_ms" => (&self.herd_ms, 180),
            "img_width" => (&self.img_width, 34),
            "frame_ms" => (&self.frame_ms, 150),
            "blink_ms" => (&self.blink_ms, 200),
            "agent_max" => (&self.agent_max, 9),
            "agent_ttl" => (&self.agent_ttl, 3600),
            "hibernate_after" => (&self.hibernate_after, 0),
            "strip_max" => (&self.strip_max, 8),
            "session_ttl" => (&self.session_ttl, 28800),
            _ => return 0,
        };
        parse_num(v, d)
    }

    // The image-style frames, per pose (clawd.lib.sh CLAWD_F_*).
    pub fn f_open(&self) -> String {
        format!("{}/clawd-open.png", self.dir_wait)
    }
    pub fn f_dead(&self) -> String {
        format!("{}/clawd-dead.png", self.dir_idle)
    }
    pub fn f_sleep(&self) -> String {
        format!("{}/clawd-sleep.png", self.dir_idle)
    }
    pub fn f_hup(&self) -> String {
        format!("{}/clawd-hammer-up.png", self.dir_work)
    }
    pub fn f_hdown(&self) -> String {
        format!("{}/clawd-hammer-down.png", self.dir_work)
    }
    pub fn f_wait(&self) -> String {
        format!("{}/clawd-wait.png", self.dir_wait)
    }

    /// The mascot's idle pose (CLAWD_IDLE): the sleep frame, or a glyph.
    pub fn idle_pose(&self) -> String {
        match self.style {
            Style::Image => self.f_sleep(),
            Style::Braille => "⡏⣿⣹".into(),
            Style::Ascii => "(-.-)".into(),
            Style::Blocks => "▖▟██▙▗".into(),
        }
    }

    /// clawd_anim: the hero's (interval ms, frames) for a state; 0 = static.
    pub fn hero_anim(&self, state: &str) -> (i64, Vec<String>) {
        let work_ms = self.n("frame_ms");
        match self.style {
            Style::Image => match state {
                "working" => (work_ms, vec![self.f_hup(), self.f_hdown()]),
                "waiting" => (0, vec![self.f_wait()]),
                "error" => (0, vec![self.f_dead()]),
                _ => (0, vec![self.f_sleep()]),
            },
            s => {
                let (idle, wait, dead, work): (&str, &str, &str, &str) = match s {
                    Style::Braille => ("⡏⣿⣹", "⢇⣿⡸", "⡏⣿⣹", "⡏⣿⣹ ⢏⣿⡹ ⣾⣿⣷ ⢏⣿⡹"),
                    Style::Ascii => ("(-.-)", "(o.?)", "(x.x)", "(o.o) (-.o) (o.o) (o.-)"),
                    _ => ("▖▟██▙▗", "▘▟██▙▝", "▖▟⊗⊗▙▗", "▖▟██▙▗ ▌▟██▙▐ ▘▟██▙▝ ▌▟██▙▐"),
                };
                match state {
                    "working" => (work_ms, work.split_whitespace().map(String::from).collect()),
                    "waiting" => (0, vec![wait.to_string()]),
                    "error" => (0, vec![dead.to_string()]),
                    _ => (0, vec![idle.to_string()]),
                }
            }
        }
    }

    /// The call-to-action blink: the shipped white frames, mostly open.
    pub fn blink_open(&self) -> String {
        self.shipped_frames
            .join("clawd-open.png")
            .to_string_lossy()
            .into_owned()
    }
    pub fn blink_frames(&self) -> Vec<String> {
        let open = self.blink_open();
        let closed = self
            .shipped_frames
            .join("clawd-closed.png")
            .to_string_lossy()
            .into_owned();
        vec![open.clone(), open.clone(), open.clone(), open, closed]
    }

    /// The resolved settings the shell widget persisted for its plugin, kept
    /// for `minbar clawd` and for a shell plugin still reading it.
    pub fn env_file(&self) -> String {
        let lines: [(&str, &str); 29] = [
            ("CLAWD_STYLE", &self.style_raw),
            ("CLAWD_MODE", &self.mode_raw),
            ("CLAWD_HERD_MAX", &self.herd_max),
            ("CLAWD_HERD_POOL", &self.herd_pool),
            ("CLAWD_HERD_MS", &self.herd_ms),
            ("CLAWD_FG", &self.fg),
            ("CLAWD_FRAME_MS", &self.frame_ms),
            ("CLAWD_BLINK_MS", &self.blink_ms),
            ("CLAWD_ASK_GLYPH", &self.ask_glyph),
            ("CLAWD_IMG_WIDTH", &self.img_width),
            ("CLAWD_SHOW_AGENTS", &self.show_agents),
            ("CLAWD_AGENT_MAX", &self.agent_max),
            ("CLAWD_AGENT_TTL", &self.agent_ttl),
            ("CLAWD_HIBERNATE_AFTER", &self.hibernate_after),
            ("CLAWD_DOT_HIBERNATE", &self.dot_hibernate),
            ("CLAWD_FRAMES_DIR", &self.frames_dir),
            ("CLAWD_DIR_WORK", &self.dir_work),
            ("CLAWD_DIR_IDLE", &self.dir_idle),
            ("CLAWD_DIR_WAIT", &self.dir_wait),
            ("CLAWD_SHOW_DOTS", &self.show_dots),
            ("CLAWD_DOT_IDLE", &self.dot_idle),
            ("CLAWD_DOT_WORK", &self.dot_work),
            ("CLAWD_DOT_WAIT", &self.dot_wait),
            ("CLAWD_DOT_ERR", &self.dot_err),
            ("CLAWD_DOT_SEP", &self.dot_sep),
            ("CLAWD_STRIP_MAX", &self.strip_max),
            ("CLAWD_BORDER", &self.border),
            ("CLAWD_BORDER_WAIT", &self.border_wait),
            ("CLAWD_SESSION_TTL", &self.session_ttl),
        ];
        let mut s = String::new();
        for (k, v) in lines {
            s.push_str(k);
            s.push('=');
            s.push_str(v);
            s.push('\n');
        }
        s
    }
}
