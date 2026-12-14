//! MinBar's settings, theme and paths: bar/config.sh and bar/theme.sh.
//!
//! Settings are read in this order, later wins:
//!   1. the defaults;
//!   2. `~/.config/minbar/minbar.conf` (or `$MINBAR_CONF`), plain `KEY=value`
//!      lines, as bash would source them (quotes, `export`, `$HOME`, comments);
//!   3. `~/.local/state/minbar/layout.env`, the overrides `minbar layout`,
//!      `minbar tray` and `minbar items` write: only [`OVERRIDE_KEYS`], taken
//!      as text, skipped with `MINBAR_NO_OVERRIDES=1`.
//!
//! Fixed paths, not `$XDG_*`: the daemon's environment and the shell's differ,
//! and both must read the same files.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub mod theme;
pub use theme::Theme;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant {
    Classic,
    Mini,
}

impl Variant {
    pub fn as_str(self) -> &'static str {
        match self {
            Variant::Classic => "classic",
            Variant::Mini => "mini",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Settings {
    /// `MINBAR_VARIANT`: anything but `mini` behaves as classic, as in the rc.
    pub variant: Variant,
    /// The raw `MINBAR_VARIANT` text (the CLI shows and compares it).
    pub variant_raw: String,
    /// `MINBAR_FONT_SIZE`, 10 to 16 (anything else: 13).
    pub font_size: u32,
    pub show_stats: bool,
    pub show_network: bool,
    pub show_wifi_name: bool,
    /// `MINBAR_WORKSPACES`: `auto` or `off` (as written).
    pub workspaces: String,
    /// `MINBAR_WORKSPACE_COUNT`, resolved: empty means 5 on mini, 8 on classic.
    pub workspace_count: u32,
    /// `MINBAR_TRAY`: the tray icons shown, by item name (the bar keeps its
    /// own order; one not installed is skipped).
    pub tray: Vec<String>,
    pub clawd: bool,
    /// `MINBAR_HIDE`: the [`FEATURES`] left off the bar. `show_stats`,
    /// `clawd` and `workspaces` above already count it in.
    pub hidden: Vec<String>,
    /// `MINBAR_VMS`: `on` (always drawn), `auto` (while a VM runs) or `off`;
    /// `off` too when `MINBAR_HIDE` names `vms`.
    pub vms: String,
    /// `MINBAR_VMS_STALE`: hours after which a running VM is flagged as left
    /// on (0: never).
    pub vms_stale: u64,
    /// `MINBAR_TERMINAL`: where a VM's shell opens: `auto`, `herdr`,
    /// `ghostty` or `terminal`.
    pub terminal: String,
    pub nc_key: String,
    pub nc_mods: String,
    pub hide_native_bar: bool,
    /// `MINBAR_APP_DIR` as written (empty: see [`Settings::app_dir`]).
    pub app_dir_raw: String,
    pub signing_identity: String,
    /// Every key after all three layers, as text (`CLAWD_*` and the rest).
    pub raw: BTreeMap<String, String>,
}

const DEFAULTS: &[(&str, &str)] = &[
    ("MINBAR_VARIANT", "classic"),
    ("MINBAR_FONT_SIZE", "13"),
    ("MINBAR_SHOW_STATS", "1"),
    ("MINBAR_SHOW_NETWORK", "1"),
    ("MINBAR_SHOW_WIFI_NAME", "0"),
    ("MINBAR_WORKSPACES", "auto"),
    ("MINBAR_WORKSPACE_COUNT", ""),
    ("MINBAR_TRAY", DEFAULT_TRAY),
    ("MINBAR_CLAWD", "on"),
    ("MINBAR_HIDE", ""),
    ("MINBAR_VMS", "on"),
    ("MINBAR_VMS_STALE", "12"),
    ("MINBAR_TERMINAL", "auto"),
    ("MINBAR_NC_KEY", "45"),
    ("MINBAR_NC_MODS", "ctrl,alt,cmd"),
    ("MINBAR_HIDE_NATIVE_BAR", "1"),
    ("MINBAR_APP_DIR", ""),
    ("MINBAR_SIGNING_IDENTITY", "MinBar Code Signing"),
];

/// The tray icons shown when the settings name none.
pub const DEFAULT_TRAY: &str = "connection,wifi,bluetooth,tailscale,protonvpn,caffeine";

/// The keys `layout.env` may override.
pub const OVERRIDE_KEYS: &[&str] = &[
    "MINBAR_VARIANT",
    "MINBAR_SHOW_STATS",
    "MINBAR_SHOW_NETWORK",
    "MINBAR_SHOW_WIFI_NAME",
    "MINBAR_WORKSPACE_COUNT",
    "MINBAR_FONT_SIZE",
    "MINBAR_TRAY",
    "MINBAR_HIDE",
    "MINBAR_VMS",
];

/// What `MINBAR_HIDE` (and `minbar items`) can leave off the bar: its name
/// and what `minbar items` calls it, left to right on the bar.
pub const FEATURES: &[(&str, &str)] = &[
    ("menus", "App menus"),
    ("workspaces", "Workspaces (AeroSpace)"),
    ("clawd", "clawd"),
    ("stats", "System monitor"),
    ("mic-cam", "Mic / camera in use"),
    ("volume", "Volume"),
    ("vms", "Running VMs"),
    ("notifications", "Notification bell"),
    ("tray", "Tray icons (minbar tray)"),
    ("battery", "Battery"),
    ("clock", "Clock"),
];

/// `MINBAR_TRAY`'s names: a comma or space list, `none` for no icon at
/// all. Lower case, each once, anything but a plain name skipped.
pub fn parse_tray(text: &str) -> Vec<String> {
    parse_list(text)
}

/// A list of names as `MINBAR_TRAY` and `MINBAR_HIDE` write them (see
/// [`parse_tray`]).
pub fn parse_list(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for w in text.split([',', ' ', '\t']) {
        let w = w.trim().to_ascii_lowercase();
        if w.is_empty()
            || w == "none"
            || !w
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            || out.contains(&w)
        {
            continue;
        }
        out.push(w);
    }
    out
}

/// The list as `MINBAR_TRAY` writes it: names joined by commas, `none` when empty.
pub fn tray_text(names: &[String]) -> String {
    if names.is_empty() {
        "none".into()
    } else {
        names.join(",")
    }
}

impl Settings {
    /// Defaults, minbar.conf, then layout.env (unless `MINBAR_NO_OVERRIDES=1`).
    pub fn load() -> Settings {
        let no_ovr = std::env::var("MINBAR_NO_OVERRIDES")
            .map(|v| v == "1")
            .unwrap_or(false);
        Self::load_with(&conf_file(), (!no_ovr).then(layout_env).as_deref())
    }

    /// The settings without `minbar layout`'s overrides (the CLI compares).
    pub fn load_without_overrides() -> Settings {
        Self::load_with(&conf_file(), None)
    }

    pub fn load_with(conf: &Path, overrides: Option<&Path>) -> Settings {
        let mut raw: BTreeMap<String, String> = DEFAULTS
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        if let Ok(text) = std::fs::read_to_string(conf) {
            for (k, v) in parse_shell_assignments(&text) {
                raw.insert(k, v);
            }
        }
        if let Some(path) = overrides {
            if let Ok(text) = std::fs::read_to_string(path) {
                apply_overrides(&mut raw, &text);
            }
        }
        Self::from_raw(raw)
    }

    pub fn from_raw(raw: BTreeMap<String, String>) -> Settings {
        let get = |k: &str| raw.get(k).cloned().unwrap_or_default();
        let variant_raw = get("MINBAR_VARIANT");
        let variant = if variant_raw == "mini" {
            Variant::Mini
        } else {
            Variant::Classic
        };
        let font_size = match get("MINBAR_FONT_SIZE").as_str() {
            s @ ("10" | "11" | "12" | "13" | "14" | "15" | "16") => s.parse().unwrap(),
            _ => 13,
        };
        let workspace_count = match get("MINBAR_WORKSPACE_COUNT").parse::<u32>() {
            Ok(n) if !get("MINBAR_WORKSPACE_COUNT").is_empty() => n,
            _ => {
                if variant == Variant::Mini {
                    5
                } else {
                    8
                }
            }
        };
        let hidden = parse_list(&get("MINBAR_HIDE"));
        let shown = |f: &str| !hidden.iter().any(|h| h == f);
        let workspaces = if shown("workspaces") {
            get("MINBAR_WORKSPACES")
        } else {
            "off".to_string()
        };
        let vms = match get("MINBAR_VMS").as_str() {
            _ if !shown("vms") => "off",
            "auto" => "auto",
            "off" => "off",
            _ => "on",
        }
        .to_string();
        let terminal = match get("MINBAR_TERMINAL").as_str() {
            t @ ("herdr" | "ghostty" | "terminal") => t,
            _ => "auto",
        }
        .to_string();
        let mut s = Settings {
            variant,
            variant_raw,
            font_size,
            show_stats: get("MINBAR_SHOW_STATS") == "1" && shown("stats"),
            show_network: get("MINBAR_SHOW_NETWORK") == "1",
            show_wifi_name: get("MINBAR_SHOW_WIFI_NAME") != "0",
            workspaces,
            workspace_count,
            tray: parse_tray(&get("MINBAR_TRAY")),
            clawd: get("MINBAR_CLAWD") == "on" && shown("clawd"),
            hidden,
            vms,
            vms_stale: get("MINBAR_VMS_STALE").trim().parse().unwrap_or(12),
            terminal,
            nc_key: get("MINBAR_NC_KEY"),
            nc_mods: get("MINBAR_NC_MODS"),
            hide_native_bar: get("MINBAR_HIDE_NATIVE_BAR") == "1",
            app_dir_raw: get("MINBAR_APP_DIR"),
            signing_identity: get("MINBAR_SIGNING_IDENTITY"),
            raw,
        };
        // config.sh normalises these two in place; keep raw in step.
        s.raw
            .insert("MINBAR_FONT_SIZE".into(), s.font_size.to_string());
        s.raw.insert(
            "MINBAR_WORKSPACE_COUNT".into(),
            s.workspace_count.to_string(),
        );
        s
    }

    /// Any key as the rc's shell would see it after sourcing (CLAWD_* etc.).
    pub fn raw(&self, key: &str) -> Option<&str> {
        self.raw.get(key).map(String::as_str)
    }

    /// `raw(key)` or `default` when unset or empty (`${KEY:-default}`).
    pub fn raw_or<'a>(&'a self, key: &str, default: &'a str) -> &'a str {
        match self.raw(key) {
            Some(v) if !v.is_empty() => v,
            _ => default,
        }
    }

    /// Is `feature` (a [`FEATURES`] name) on the bar as far as
    /// `MINBAR_HIDE` goes? Its own key may still leave it off.
    pub fn shown(&self, feature: &str) -> bool {
        !self.hidden.iter().any(|h| h == feature)
    }

    pub fn mini(&self) -> bool {
        self.variant == Variant::Mini
    }

    /// Where MinBar.app goes: MINBAR_APP_DIR, else /Applications when
    /// writable, else ~/Applications.
    pub fn app_dir(&self) -> PathBuf {
        if !self.app_dir_raw.is_empty() {
            return PathBuf::from(self.app_dir_raw.trim_end_matches('/'));
        }
        if is_writable(Path::new("/Applications")) {
            PathBuf::from("/Applications")
        } else {
            home().join("Applications")
        }
    }

    pub fn app_path(&self) -> PathBuf {
        self.app_dir().join("MinBar.app")
    }
}

fn is_writable(p: &Path) -> bool {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let Ok(c) = CString::new(p.as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY: valid C string.
    unsafe { libc::access(c.as_ptr(), libc::W_OK) == 0 }
}

/// `layout.env`: only the override keys, as text, never executed. The font
/// size and the count are checked the way config.sh checks them.
pub fn apply_overrides(raw: &mut BTreeMap<String, String>, text: &str) {
    for line in text.lines() {
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        match k {
            "MINBAR_VARIANT"
            | "MINBAR_SHOW_STATS"
            | "MINBAR_SHOW_NETWORK"
            | "MINBAR_SHOW_WIFI_NAME"
            | "MINBAR_FONT_SIZE" => {
                raw.insert(k.to_string(), v.to_string());
            }
            "MINBAR_WORKSPACE_COUNT"
                if matches!(v.parse::<u32>(), Ok(1..=20)) && !v.starts_with('0') =>
            {
                raw.insert(k.to_string(), v.to_string());
            }
            "MINBAR_VMS" if matches!(v, "on" | "auto" | "off") => {
                raw.insert(k.to_string(), v.to_string());
            }
            "MINBAR_TRAY" | "MINBAR_HIDE" if !v.is_empty() => {
                raw.insert(k.to_string(), v.to_string());
            }
            _ => {}
        }
    }
}

/// Set `key` in layout.env to `value`, or drop it (`None`): what `minbar
/// layout`, `tray` and `items` do, for the bar's own menus. A file left empty
/// is removed.
pub fn write_override(key: &str, value: Option<&str>) -> std::io::Result<()> {
    let path = layout_env();
    let prefix = format!("{key}=");
    let mut text: String = std::fs::read_to_string(&path)
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.starts_with(&prefix))
        .map(|l| format!("{l}\n"))
        .collect();
    if let Some(v) = value {
        text.push_str(&format!("{key}={v}\n"));
    }
    if text.is_empty() {
        return match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    std::fs::create_dir_all(state_dir())?;
    let tmp = state_dir().join(format!(".layout.env.{}", std::process::id()));
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, &path)
}

/// `KEY=value` lines as bash would source them: `export`, single and double
/// quotes, backslashes, `$HOME`/`${HOME}`/`$USER` and other set env vars or
/// earlier keys, `~/` at the start, trailing comments. Anything that is not an
/// assignment (commands, functions) is skipped.
pub fn parse_shell_assignments(text: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for line in text.lines() {
        let line = line.trim_start();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line
            .strip_prefix("export ")
            .map(str::trim_start)
            .unwrap_or(line);
        let Some(eq) = line.find('=') else { continue };
        let key = &line[..eq];
        if key.is_empty()
            || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            || key.chars().next().unwrap().is_ascii_digit()
        {
            continue;
        }
        let value = parse_shell_word(&line[eq + 1..], &out);
        out.retain(|(k, _)| k != key);
        out.push((key.to_string(), value));
    }
    out
}

fn lookup_var(name: &str, earlier: &[(String, String)]) -> String {
    if let Some((_, v)) = earlier.iter().rev().find(|(k, _)| k == name) {
        return v.clone();
    }
    std::env::var(name).unwrap_or_default()
}

fn parse_shell_word(s: &str, earlier: &[(String, String)]) -> String {
    let mut out = String::new();
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    let mut at_start = true;
    while i < chars.len() {
        let c = chars[i];
        match c {
            ' ' | '\t' | ';' => break,
            '#' if at_start => break,
            '~' if at_start && (i + 1 == chars.len() || chars[i + 1] == '/') => {
                out.push_str(&home().to_string_lossy());
                i += 1;
            }
            '\'' => {
                i += 1;
                while i < chars.len() && chars[i] != '\'' {
                    out.push(chars[i]);
                    i += 1;
                }
                i += 1;
            }
            '"' => {
                i += 1;
                while i < chars.len() && chars[i] != '"' {
                    if chars[i] == '\\'
                        && i + 1 < chars.len()
                        && matches!(chars[i + 1], '"' | '\\' | '$' | '`')
                    {
                        out.push(chars[i + 1]);
                        i += 2;
                    } else if chars[i] == '$' {
                        let (v, n) = expand_var(&chars[i..], earlier);
                        out.push_str(&v);
                        i += n;
                    } else {
                        out.push(chars[i]);
                        i += 1;
                    }
                }
                i += 1;
            }
            '\\' if i + 1 < chars.len() => {
                out.push(chars[i + 1]);
                i += 2;
            }
            '$' => {
                let (v, n) = expand_var(&chars[i..], earlier);
                out.push_str(&v);
                i += n;
            }
            _ => {
                out.push(c);
                i += 1;
            }
        }
        at_start = false;
    }
    out
}

/// `$NAME` or `${NAME}` (also `${NAME:-default}`) at the start of `s`:
/// the value and how many chars were consumed.
fn expand_var(s: &[char], earlier: &[(String, String)]) -> (String, usize) {
    if s.len() > 1 && s[1] == '{' {
        if let Some(close) = s.iter().position(|&c| c == '}') {
            let inner: String = s[2..close].iter().collect();
            let (name, default) = match inner.split_once(":-") {
                Some((n, d)) => (n.to_string(), Some(d.to_string())),
                None => (inner.clone(), None),
            };
            let mut v = lookup_var(&name, earlier);
            if v.is_empty() {
                v = default.unwrap_or_default();
            }
            return (v, close + 1);
        }
        return ("$".into(), 1);
    }
    let name: String = s[1..]
        .iter()
        .take_while(|c| c.is_ascii_alphanumeric() || **c == '_')
        .collect();
    if name.is_empty() {
        return ("$".into(), 1);
    }
    (lookup_var(&name, earlier), 1 + name.chars().count())
}

pub fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

/// `$MINBAR_CONF`, else `~/.config/minbar/minbar.conf`.
pub fn conf_file() -> PathBuf {
    match std::env::var_os("MINBAR_CONF") {
        Some(p) if !p.is_empty() => PathBuf::from(p),
        _ => conf_dir().join("minbar.conf"),
    }
}

pub fn conf_dir() -> PathBuf {
    home().join(".config/minbar")
}

/// `~/.local/state/minbar`
pub fn state_dir() -> PathBuf {
    home().join(".local/state/minbar")
}

/// `~/.local/state/minbar/layout.env`
pub fn layout_env() -> PathBuf {
    state_dir().join("layout.env")
}

/// `~/Library/Logs/MinBar`
pub fn logs_dir() -> PathBuf {
    home().join("Library/Logs/MinBar")
}

/// `$TMPDIR` (no trailing slash), else /tmp: where the shell kept its
/// per-boot state (`${TMPDIR:-/tmp}`).
pub fn tmp_dir() -> PathBuf {
    match std::env::var_os("TMPDIR") {
        Some(p) if !p.is_empty() => PathBuf::from(p.to_string_lossy().trim_end_matches('/')),
        _ => PathBuf::from("/tmp"),
    }
}

/// The install root that holds `clawd/`, `fonts/` and `app/` (share/minbar
/// once installed, the checkout when run from one). `$MINBAR_ROOT` wins; then
/// the path `make install` baked in; then next to the executable.
pub fn minbar_root() -> PathBuf {
    if let Some(p) = std::env::var_os("MINBAR_ROOT").filter(|p| !p.is_empty()) {
        return PathBuf::from(p);
    }
    if let Some(p) = option_env!("MINBAR_ROOT_BAKED").filter(|p| !p.is_empty()) {
        return PathBuf::from(p);
    }
    let exe = std::env::current_exe()
        .ok()
        .and_then(|p| p.canonicalize().ok());
    if let Some(exe) = exe {
        for dir in exe.ancestors().skip(1) {
            let share = dir.join("share/minbar");
            if share.join("clawd").is_dir() {
                return share;
            }
            if dir.join("clawd").is_dir() && dir.join("fonts").is_dir() {
                return dir.to_path_buf();
            }
        }
    }
    PathBuf::from("/usr/local/share/minbar")
}

/// Brand glyph for a Simple Icons slug from `fonts/simple-icons.tsv`.
pub fn si_glyph(root: &Path, slug: &str) -> Option<String> {
    let text = std::fs::read_to_string(root.join("fonts/simple-icons.tsv")).ok()?;
    text.lines().find_map(|l| {
        let mut parts = l.split('\t');
        (parts.next()? == slug).then(|| parts.next().unwrap_or("").to_string())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_like_bash() {
        std::env::set_var("HOME", "/home/me");
        let text = r#"
# comment
MINBAR_VARIANT=mini
export MINBAR_FONT_SIZE="14"   # trailing
MINBAR_SIGNING_IDENTITY="MinBar Code Signing"
MINBAR_APP_DIR=$HOME/Applications
CLAWD_COLOR='ff00ff'
X=${MINBAR_VARIANT}-y
not an assignment
"#;
        let v: BTreeMap<_, _> = parse_shell_assignments(text).into_iter().collect();
        assert_eq!(v["MINBAR_VARIANT"], "mini");
        assert_eq!(v["MINBAR_FONT_SIZE"], "14");
        assert_eq!(v["MINBAR_SIGNING_IDENTITY"], "MinBar Code Signing");
        assert_eq!(v["MINBAR_APP_DIR"], "/home/me/Applications");
        assert_eq!(v["CLAWD_COLOR"], "ff00ff");
        assert_eq!(v["X"], "mini-y");
        assert_eq!(v.len(), 6);
    }

    #[test]
    fn overrides_are_checked() {
        let mut raw = BTreeMap::new();
        apply_overrides(
            &mut raw,
            "MINBAR_WORKSPACE_COUNT=21\nMINBAR_VARIANT=mini\nEVIL=1\n",
        );
        assert_eq!(raw.get("MINBAR_WORKSPACE_COUNT"), None);
        assert_eq!(raw["MINBAR_VARIANT"], "mini");
        apply_overrides(&mut raw, "MINBAR_WORKSPACE_COUNT=12\n");
        assert_eq!(raw["MINBAR_WORKSPACE_COUNT"], "12");
        apply_overrides(&mut raw, "MINBAR_TRAY=wifi,nextcloud\n");
        assert_eq!(raw["MINBAR_TRAY"], "wifi,nextcloud");
        apply_overrides(&mut raw, "MINBAR_HIDE=volume\nMINBAR_HIDE=\n");
        assert_eq!(raw["MINBAR_HIDE"], "volume");
    }

    #[test]
    fn hidden_features() {
        let mut raw: BTreeMap<String, String> = DEFAULTS
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        let s = Settings::from_raw(raw.clone());
        assert!(s.hidden.is_empty());
        assert!(s.shown("notifications") && s.show_stats && s.clawd);
        assert_eq!(s.workspaces, "auto");
        raw.insert(
            "MINBAR_HIDE".into(),
            "Notifications, stats clawd,workspaces".into(),
        );
        let s = Settings::from_raw(raw.clone());
        assert!(!s.shown("notifications") && s.shown("volume"));
        assert!(!s.show_stats && !s.clawd);
        assert_eq!(s.workspaces, "off");
        // The feature's own key still counts.
        raw.insert("MINBAR_HIDE".into(), "none".into());
        raw.insert("MINBAR_SHOW_STATS".into(), "0".into());
        let s = Settings::from_raw(raw);
        assert!(s.hidden.is_empty() && !s.show_stats);
        assert!(FEATURES.iter().all(|(n, _)| parse_list(n) == [*n]));
    }

    #[test]
    fn vms_settings() {
        let defaults: BTreeMap<String, String> = DEFAULTS
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        let s = Settings::from_raw(defaults.clone());
        assert_eq!((s.vms.as_str(), s.vms_stale), ("on", 12));
        assert_eq!(s.terminal, "auto");
        let mut raw = defaults.clone();
        raw.insert("MINBAR_VMS".into(), "auto".into());
        raw.insert("MINBAR_VMS_STALE".into(), "0".into());
        raw.insert("MINBAR_TERMINAL".into(), "kitty".into());
        let s = Settings::from_raw(raw.clone());
        assert_eq!((s.vms.as_str(), s.vms_stale), ("auto", 0));
        assert_eq!(s.terminal, "auto");
        raw.insert("MINBAR_HIDE".into(), "vms".into());
        assert_eq!(Settings::from_raw(raw.clone()).vms, "off");
        raw.insert("MINBAR_VMS_STALE".into(), "soon".into());
        assert_eq!(Settings::from_raw(raw).vms_stale, 12);
        let mut o = BTreeMap::new();
        apply_overrides(&mut o, "MINBAR_VMS=auto\nMINBAR_VMS=maybe\n");
        assert_eq!(o["MINBAR_VMS"], "auto");
    }

    #[test]
    fn tray_lists() {
        assert_eq!(
            parse_tray("wifi, Bluetooth wifi,,x/y"),
            ["wifi", "bluetooth"]
        );
        assert!(parse_tray("none").is_empty());
        assert!(parse_tray("").is_empty());
        assert_eq!(tray_text(&[]), "none");
        assert_eq!(tray_text(&parse_tray("a,b")), "a,b");
        let s = Settings::from_raw(BTreeMap::new());
        assert!(s.tray.is_empty());
        let mut raw: BTreeMap<String, String> = BTreeMap::new();
        raw.insert("MINBAR_TRAY".into(), DEFAULT_TRAY.into());
        assert_eq!(Settings::from_raw(raw).tray.len(), 6);
    }

    #[test]
    fn resolves_counts_and_fonts() {
        let mut raw = BTreeMap::new();
        raw.insert("MINBAR_VARIANT".into(), "mini".into());
        raw.insert("MINBAR_FONT_SIZE".into(), "9".into());
        let s = Settings::from_raw(raw);
        assert_eq!(s.workspace_count, 5);
        assert_eq!(s.font_size, 13);
    }
}
