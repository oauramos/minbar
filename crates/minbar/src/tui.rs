//! The running bar (cli/tui.sh): status, doctor, the toggles its own clicks
//! drive, runtime layout overrides, the clawd cap, the native menu bar, a live
//! preview of a checkout, and the gum menu over all of it. Every menu item is
//! also a verb, so it scripts and tests; the menu runs each one as a child
//! `minbar <verb>`, as the shell ran each in a subshell: a failing action ends
//! only itself.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime};

use mb_conf::Settings;

use crate::common::{
    ctx, daemon_pid, die, gum, has, heading, interactive, need_bar, note, ok, onoff, out, run, sb,
    sb_query, Exit, ALPHA, LABEL, R, VERSION,
};
use crate::install::{
    self, agent_plist, app_current, app_signature, fonts_missing, has_identity, hooks_installed,
};
use crate::workspaces;

// ---------------------------------------------------------------- the daemon

/// A preview is live while the bar that loaded it is: a restart or a login
/// comes back on the agent's --config, and the pid tells.
pub fn preview_live() -> bool {
    let Ok(pid) = std::fs::read_to_string(ctx().preview.join(".pid")) else {
        return false;
    };
    daemon_pid().map(|p| p.to_string()) == Some(pid.trim().to_string())
}

fn preview_src() -> String {
    std::fs::read_to_string(ctx().preview.join(".src"))
        .unwrap_or_default()
        .trim_end()
        .to_string()
}

/// The config the bar runs: a preview while one is live, else the installed one.
fn config_dir() -> PathBuf {
    if preview_live() {
        ctx().preview.clone()
    } else {
        ctx().bar.clone()
    }
}

pub fn do_reload() -> R {
    need_bar()?;
    // A preview runs a copy of the checkout's rc: take the latest build.
    if preview_live() {
        let src = PathBuf::from(preview_src());
        if let Some(bin) = checkout_binary(&src) {
            copy_rc(&bin)?;
        }
    }
    sb(&["--reload"])?;
    note(format!("reloaded ({})", config_dir().display()));
    Ok(())
}

pub fn do_restart() -> R {
    let plist = agent_plist(LABEL);
    if !plist.is_file() {
        die!("MinBar's agent is not installed (minbar setup)");
    }
    install::do_app(&["--quiet"])?; // an upgraded sketchybar needs a fresh copy in MinBar.app
                                    // The app moved (MINBAR_APP_DIR): an agent the CLI wrote gets the new path.
    let want = ctx().app.join("Contents/MacOS/sketchybar");
    let text = std::fs::read_to_string(&plist).unwrap_or_default();
    if install::writable(&plist) && !text.contains(&*want.to_string_lossy()) {
        install::do_agents("install")?;
    }
    if run(
        "launchctl",
        &["kickstart", "-k", &format!("{}/{LABEL}", ctx().gui)],
    )
    .is_err()
    {
        die!("launchctl kickstart failed");
    }
    let _ = std::fs::remove_dir_all(&ctx().preview);
    note("restarted");
    Ok(())
}

pub fn bar_hidden() -> bool {
    sb_query("bar")
        .and_then(|v| v["hidden"].as_str().map(|s| s == "on"))
        .unwrap_or(false)
}

pub fn do_hide(on: bool) -> R {
    need_bar()?;
    sb(&["--bar", if on { "hidden=on" } else { "hidden=off" }])?;
    Ok(())
}

// ---------------------------------------------------------------- controls
//
// The same code the bar's clicks run, in this process (the shell ran the
// plugin script with $NAME set to the item it redraws).

pub fn state_of(what: &str) -> String {
    mb_bar::controls::state(what)
}

pub fn do_toggle(what: &str) -> R {
    let bar = sbar::Bar::new();
    let what = match what {
        "caffeine" | "wifi" => {
            mb_bar::controls::toggle(&bar, what);
            what
        }
        "bt" | "bluetooth" => {
            mb_bar::controls::toggle(&bar, "bluetooth");
            "bluetooth"
        }
        "ts" | "tailscale" => {
            if !has("tailscale") {
                die!("tailscale is not installed");
            }
            mb_bar::controls::toggle(&bar, "tailscale");
            "tailscale"
        }
        "mute" => {
            mb_bar::volume::toggle_mute(&bar);
            "mute"
        }
        _ => die!("toggle what? caffeine | wifi | bluetooth | tailscale | mute"),
    };
    note(format!("{what}: {}", state_of(what)));
    Ok(())
}

pub fn do_volume(n: &str) -> R {
    let level = match n.parse::<u32>() {
        Ok(v) if v <= 100 && !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => v,
        _ => die!("volume: a number from 0 to 100"),
    };
    mb_bar::volume::set(&sbar::Bar::new(), level);
    note(format!("volume: {}", state_of("volume")));
    Ok(())
}

/// What the privacy indicator shows: "off", or "mic: App, App · camera on".
pub fn mic_cam_now() -> String {
    let st = mb_native::miccam::state();
    let mut out = String::new();
    if !st.apps.is_empty() {
        out = format!("mic: {}", st.apps.join(", "));
    }
    if st.cam {
        if !out.is_empty() {
            out.push_str(" · ");
        }
        out.push_str("camera on");
    }
    if out.is_empty() {
        "off".into()
    } else {
        out
    }
}

// ---------------------------------------------------------------- layout: runtime overrides of minbar.conf
//
// KEY=value lines in layout.env, read after minbar.conf (only these keys and
// the workspace count). A value equal to the settings' one is dropped, so the
// file only holds real overrides and `layout reset` is deleting it.

fn layout_key(k: &str) -> Option<&'static str> {
    Some(match k {
        "variant" => "MINBAR_VARIANT",
        "font-size" => "MINBAR_FONT_SIZE",
        "stats" => "MINBAR_SHOW_STATS",
        "net" | "network" => "MINBAR_SHOW_NETWORK",
        "wifi-name" | "wifi" | "ssid" => "MINBAR_SHOW_WIFI_NAME",
        _ => return None,
    })
}

/// The settings' value, without the overrides.
pub fn base_val(key: &str) -> String {
    Settings::load_without_overrides()
        .raw(key)
        .unwrap_or("")
        .to_string()
}

/// The override's value as written, empty when there is none.
pub fn ovr_val(key: &str) -> String {
    let prefix = format!("{key}=");
    std::fs::read_to_string(&ctx().ovr)
        .unwrap_or_default()
        .lines()
        .rev()
        .find_map(|l| l.strip_prefix(&prefix))
        .unwrap_or("")
        .to_string()
}

pub fn cur_val(key: &str) -> String {
    let v = ovr_val(key);
    if v.is_empty() {
        base_val(key)
    } else {
        v
    }
}

/// layout.env without `key`'s lines, plus `key=value` unless `keep` is None;
/// an empty file is removed.
pub fn rewrite_ovr(key: &str, keep: Option<&str>) -> R {
    let prefix = format!("{key}=");
    let mut text: String = std::fs::read_to_string(&ctx().ovr)
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.starts_with(&prefix))
        .map(|l| format!("{l}\n"))
        .collect();
    if let Some(v) = keep {
        text.push_str(&format!("{key}={v}\n"));
    }
    let r = if text.is_empty() {
        match std::fs::remove_file(&ctx().ovr) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    } else {
        crate::common::write_atomic(&ctx().ovr, &text)
    };
    r.map_err(|e| {
        eprintln!("minbar: {}: {e}", ctx().ovr.display());
        Exit(1)
    })
}

fn set_ovr(key: &str, value: &str) -> R {
    let keep = (value != base_val(key)).then_some(value);
    rewrite_ovr(key, keep)
}

/// `<label> KEY: value`, plus where it comes from.
fn layout_row(label: &str, key: &str) -> String {
    let (mut v, mut n) = (cur_val(key), base_val(key));
    if !matches!(key, "MINBAR_VARIANT" | "MINBAR_FONT_SIZE") {
        v = onoff(&v).into();
        n = onoff(&n).into();
    }
    if ovr_val(key).is_empty() {
        format!("{label:<10} {v:<8} from settings\n")
    } else {
        format!("{label:<10} {v:<8} overridden (settings: {n})\n")
    }
}

pub fn layout_show() -> String {
    let mut s = String::new();
    s += &layout_row("variant", "MINBAR_VARIANT");
    s += &layout_row("font-size", "MINBAR_FONT_SIZE");
    s += &layout_row("stats", "MINBAR_SHOW_STATS");
    s += &layout_row("net", "MINBAR_SHOW_NETWORK");
    s += &layout_row("wifi-name", "MINBAR_SHOW_WIFI_NAME");
    if has("aerospace") {
        s += &workspaces::workspaces_row();
    } else {
        s += &format!(
            "{:<10} {:<8} AeroSpace not installed\n",
            "workspaces", "none"
        );
    }
    s
}

fn apply_layout() -> R {
    if daemon_pid().is_some() {
        sb(&["--reload"])?;
    }
    print!("{}", layout_show());
    Ok(())
}

pub fn do_layout(args: &[&str]) -> R {
    let a1 = args.first().copied().unwrap_or("");
    let a2 = args.get(1).copied().unwrap_or("");
    match a1 {
        "" => {
            print!("{}", layout_show());
            Ok(())
        }
        "reset" => {
            let _ = std::fs::remove_file(&ctx().ovr);
            note(format!(
                "layout back to the settings ({})",
                ctx().conf_file.display()
            ));
            apply_layout()
        }
        "variant" => {
            match a2 {
                "classic" | "mini" => set_ovr("MINBAR_VARIANT", a2)?,
                "toggle" => {
                    let next = if cur_val("MINBAR_VARIANT") == "mini" {
                        "classic"
                    } else {
                        "mini"
                    };
                    set_ovr("MINBAR_VARIANT", next)?
                }
                _ => die!("layout variant classic|mini|toggle"),
            }
            apply_layout()
        }
        "font-size" => {
            let cur = cur_val("MINBAR_FONT_SIZE");
            let num = cur.trim().parse::<i64>().unwrap_or(0);
            let v = match a2 {
                "" => {
                    print!("{}", layout_row("font-size", "MINBAR_FONT_SIZE"));
                    return Ok(());
                }
                "reset" => base_val("MINBAR_FONT_SIZE"),
                "+" | "up" => (num + 1).to_string(),
                "-" | "down" => (num - 1).to_string(),
                other => other.to_string(),
            };
            let valid =
                v.len() == 2 && v.starts_with('1') && matches!(v.as_bytes()[1], b'0'..=b'6');
            if !valid {
                die!("font-size <10-16 | + | - | reset> (points; 13 is the default)");
            }
            set_ovr("MINBAR_FONT_SIZE", &v)?;
            apply_layout()
        }
        other => {
            let Some(key) = layout_key(other) else {
                die!("layout: unknown setting '{other}' (variant, font-size, stats, net, wifi-name, reset)")
            };
            let v = match a2 {
                "on" | "1" => "1",
                "off" | "0" => "0",
                "toggle" => {
                    if cur_val(key) == "1" {
                        "0"
                    } else {
                        "1"
                    }
                }
                _ => die!("layout {other} on|off|toggle"),
            };
            set_ovr(key, v)?;
            apply_layout()
        }
    }
}

// ---------------------------------------------------------------- clawd

/// The cap is clawd's own state: it survives reloads and applies at once.
pub fn do_clawd(args: &[String]) -> R {
    match mb_clawd::ctl_main(args) {
        0 => Ok(()),
        code => Err(Exit(code)),
    }
}

/// `minbar clawd`'s output, from a child (the control prints as it goes).
fn clawd_text() -> String {
    self_output(&["clawd"])
}

fn menu_clawd() -> R {
    let now = clawd_text()
        .lines()
        .find_map(|l| l.strip_prefix("cap:").map(|s| s.trim_start().to_string()))
        .unwrap_or_default();
    let now = if now.is_empty() {
        "unknown".into()
    } else {
        now
    };
    let Ok(n) = crate::common::ask(
        &format!("clawds shown before +K — now: {now}. A number, or reset"),
        "10",
    ) else {
        return Ok(());
    };
    if n.is_empty() {
        return Ok(());
    }
    if !(n == "reset" || n.bytes().all(|b| b.is_ascii_digit())) {
        die!("not a number: '{n}'");
    }
    do_clawd(&[n])
}

// ---------------------------------------------------------------- the native macOS menu bar (menubar-alpha)

fn alpha_loaded() -> bool {
    ok("launchctl", &["print", &format!("{}/{ALPHA}", ctx().gui)])
}

fn native_bar_text() -> &'static str {
    if alpha_loaded() {
        "hidden (menubar-alpha running)"
    } else {
        "shown (menubar-alpha stopped)"
    }
}

pub fn do_native_bar(verb: &str) -> R {
    if !agent_plist(ALPHA).is_file() {
        die!("menubar-alpha is not installed (MINBAR_HIDE_NATIVE_BAR=1, then minbar setup)");
    }
    match verb {
        "" => println!("{}", native_bar_text()),
        "show" => {
            if alpha_loaded() {
                run("launchctl", &["bootout", &format!("{}/{ALPHA}", ctx().gui)])?;
            }
            note("native menu bar back: it slides in at the top edge until `minbar native-bar hide` or the next login");
        }
        "hide" => {
            if !alpha_loaded() {
                let plist = agent_plist(ALPHA);
                run(
                    "launchctl",
                    &[
                        std::ffi::OsStr::new("bootstrap"),
                        ctx().gui.as_ref(),
                        plist.as_os_str(),
                    ],
                )?;
            }
            note("native menu bar hidden for good again");
        }
        _ => die!("native-bar show|hide"),
    }
    Ok(())
}

// ---------------------------------------------------------------- live preview of a checkout
//
// The bar is compiled now, so a preview runs the checkout's build: a dir
// standing in for the install root, whose clawd/, fonts/ and app/ are links
// into the checkout and whose bar/minbarrc is a copy of its built `minbarrc`.
// A copy, not a link: SketchyBar resolves a linked rc and runs the target in
// the checkout's target/, where no install root sits beside it. Next to it
// the copy finds its install root (mb_conf looks beside the executable).
// `minbar reload` copies a newer build in first; `preview off` restarts the
// bar, which comes back on its agent's --config.

/// The checkout's newest `minbarrc` build, release or debug.
fn checkout_binary(src: &std::path::Path) -> Option<PathBuf> {
    let mtime = |p: &PathBuf| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    ["target/release/minbarrc", "target/debug/minbarrc"]
        .iter()
        .map(|p| src.join(p))
        .filter(|p| p.is_file())
        .max_by_key(|p| mtime(p).unwrap_or(SystemTime::UNIX_EPOCH))
}

fn copy_rc(bin: &std::path::Path) -> R {
    use std::os::unix::fs::PermissionsExt;
    let rc = ctx().preview.join("bar/minbarrc");
    let tmp = ctx().preview.join("bar/.minbarrc.tmp");
    let r = std::fs::copy(bin, &tmp)
        .and_then(|_| std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755)))
        .and_then(|_| std::fs::rename(&tmp, &rc));
    r.map_err(|e| {
        eprintln!("minbar: {}: {e}", rc.display());
        Exit(1)
    })
}

pub fn do_preview(args: &[&str]) -> R {
    let verb = args.first().copied().unwrap_or("on");
    match verb {
        "on" => {
            need_bar()?;
            let dev = std::env::var("MINBAR_DEV").ok().filter(|s| !s.is_empty());
            let cwd = std::env::current_dir().unwrap_or_default();
            let src = match args.get(1) {
                Some(d) if !d.is_empty() => PathBuf::from(d),
                _ => dev.map(PathBuf::from).unwrap_or(cwd),
            };
            let Ok(src) = src.canonicalize() else {
                die!("preview: no such directory")
            };
            if !src.join("crates/minbar/Cargo.toml").is_file() {
                die!(
                    "{} is not a MinBar checkout (no crates/minbar); pass its path or set MINBAR_DEV",
                    src.display()
                );
            }
            let Some(bin) = checkout_binary(&src) else {
                die!(
                    "{} has no minbarrc build to preview (cargo build --release there first)",
                    src.display()
                )
            };
            let p = &ctx().preview;
            let _ = std::fs::remove_dir_all(p);
            let made = std::fs::create_dir_all(p.join("bar")).and_then(|_| {
                for d in ["clawd", "fonts", "app"] {
                    std::os::unix::fs::symlink(src.join(d), p.join(d))?;
                }
                std::fs::write(p.join(".src"), format!("{}\n", src.display()))?;
                std::fs::write(
                    p.join(".pid"),
                    format!(
                        "{}\n",
                        daemon_pid().map(|p| p.to_string()).unwrap_or_default()
                    ),
                )
            });
            if let Err(e) = made {
                die!("{}: {e}", p.display());
            }
            copy_rc(&bin)?;
            if !src.join("fonts/simple-icons.tsv").is_file() {
                note(format!(
                    "{}/fonts has no glyph table (make fonts): brand icons stay blank",
                    src.display()
                ));
            }
            sb(&["--reload", &p.join("bar/minbarrc").to_string_lossy()])?;
            note(format!(
                "previewing {} — edit, rebuild, then `minbar reload`; `minbar preview off` goes back",
                src.display()
            ));
            Ok(())
        }
        "off" => {
            if !preview_live() {
                let _ = std::fs::remove_dir_all(&ctx().preview);
                note("no preview running");
                return Ok(());
            }
            do_restart()
        }
        _ => die!("preview on [dir] | off"),
    }
}

// ---------------------------------------------------------------- status / doctor / inspect

fn indent(text: &str) -> String {
    text.lines().map(|l| format!("  {l}\n")).collect()
}

pub fn do_status() -> R {
    let s = Settings::load();
    let pid = daemon_pid();
    heading(&format!("MinBar {VERSION}"));
    println!(
        "  app        {} ({})",
        ctx().app.display(),
        app_signature(&s)
    );
    let conf = &ctx().conf_file;
    println!(
        "  settings   {}{}",
        conf.display(),
        if conf.is_file() {
            ""
        } else {
            " (none: defaults)"
        }
    );
    let Some(pid) = pid else {
        println!("  daemon     not running (minbar restart)");
        return Ok(());
    };
    println!("  daemon     running, pid {pid}");
    match crate::common::bar_daemon_pid() {
        Some(p) => println!("  events     handled in-process, pid {p}"),
        None => {
            println!("  events     NOT handled: the bar's daemon is not running (minbar reload)")
        }
    }
    if preview_live() {
        println!("  config     PREVIEW of {}", preview_src());
    } else {
        println!("  config     {}", ctx().bar.display());
    }
    if bar_hidden() {
        println!("  bar        hidden (minbar show)");
    } else {
        let n = sb_query("bar")
            .and_then(|v| v["items"].as_array().map(|a| a.len()))
            .unwrap_or(0);
        println!("  bar        shown, {n} items");
    }
    if agent_plist(ALPHA).is_file() {
        println!("  macOS bar  {}", native_bar_text());
    }
    println!();
    heading("Layout");
    print!("{}", indent(&layout_show()));
    println!();
    heading("Controls");
    for (k, v) in [
        ("caffeine", state_of("caffeine")),
        ("wifi", state_of("wifi")),
        ("bluetooth", state_of("bluetooth")),
        ("tailscale", state_of("tailscale")),
        ("volume", state_of("volume")),
        ("mic/cam", mic_cam_now()),
    ] {
        println!("  {k:<10} {v}");
    }
    if s.raw("MINBAR_CLAWD") == Some("on") {
        println!();
        heading("clawd");
        print!("{}", indent(&clawd_text()));
    }
    Ok(())
}

pub struct Doctor {
    pub rc: i32,
}

impl Doctor {
    pub fn ok(&self, msg: impl AsRef<str>) {
        println!("  ✓ {}", msg.as_ref());
    }
    pub fn bad(&mut self, msg: impl AsRef<str>) {
        println!("  ✗ {}", msg.as_ref());
        self.rc = 1;
    }
    pub fn info(&self, msg: impl AsRef<str>) {
        println!("  · {}", msg.as_ref());
    }
}

/// Ask the daemon itself: the grants are its, not this process's.
fn probe() -> Option<String> {
    let f = ctx().state.join("probe");
    let mtime = || std::fs::metadata(&f).and_then(|m| m.modified()).ok();
    let before = mtime();
    sbar::Bar::new().trigger("minbar_probe", &[]).ok()?;
    // Up to 10 s: a bar that just started is still drawing every item.
    for _ in 0..50 {
        if mtime() != before {
            break;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    std::fs::read_to_string(&f).ok()
}

pub fn do_doctor() -> R {
    let mut d = Doctor { rc: 0 };
    let s = Settings::load();
    let Some(pid) = daemon_pid() else {
        d.bad("MinBar not running: minbar restart (or minbar setup)");
        return Err(Exit(1));
    };
    d.ok(format!("daemon running (pid {pid}, launchd {LABEL})"));
    let helper = crate::common::bar_daemon_pid();
    match helper {
        Some(p) => d.ok(format!(
            "events handled in-process (pid {p}: items, mic/camera, app workspaces)"
        )),
        None => d.bad("the bar's daemon is not running: items stop updating (minbar reload)"),
    }
    let others = install::other_bars();
    if !others.is_empty() {
        d.bad(format!(
            "another sketchybar is running too (pid {}): two bars draw (brew services stop sketchybar)",
            install::pids_text(&others)
        ));
    }
    if app_current(&s).unwrap_or(false) {
        d.ok(format!("MinBar.app current ({})", app_signature(&s)));
    } else {
        d.bad("MinBar.app is stale or unsigned for this sketchybar: minbar restart rebuilds it");
    }
    if !has_identity(&s.signing_identity) {
        d.info(format!(
            "no '{}' certificate: grants reset on every sketchybar upgrade (minbar identity create)",
            s.signing_identity
        ));
    }
    if preview_live() {
        d.ok(format!(
            "config: PREVIEW of {} (minbar preview off)",
            preview_src()
        ));
    }
    if let Ok(ovr) = std::fs::read_to_string(&ctx().ovr) {
        d.ok(format!(
            "layout overrides in force: {}(minbar layout reset)",
            ovr.replace('\n', " ")
        ));
    }

    let p = probe().unwrap_or_default();
    if p.contains("accessibility=yes") {
        d.ok("Accessibility granted (app menus, the bell's click)");
    } else if p.contains("accessibility=no") {
        d.bad("no Accessibility: app menus and the bell's click are off (minbar permissions)");
    } else {
        d.bad("the bar did not answer the probe (minbar reload)");
    }
    if p.contains("full_disk_access=yes") {
        d.ok("Full Disk Access granted (the bell's count)");
    } else if p.contains("full_disk_access=no") {
        d.bad("no Full Disk Access: the bell shows no count (minbar permissions)");
    }
    if p.contains("bluetooth=yes") {
        d.ok("Bluetooth granted (the Bluetooth menu)");
    } else if p.contains("bluetooth=no") {
        d.bad("no Bluetooth permission: the Bluetooth menu cannot switch it (minbar permissions)");
    }

    let missing = fonts_missing();
    if missing.is_empty() {
        d.ok("fonts installed");
    } else {
        d.bad(format!(
            "fonts missing: brew install --cask {}",
            missing.join(" ")
        ));
    }

    if s.workspaces == "off" {
        d.info("workspaces off (MINBAR_WORKSPACES=off)");
    } else if !has("aerospace") {
        d.info("AeroSpace not installed: no workspaces (optional)");
    } else {
        let focused = out("aerospace", &["list-workspaces", "--focused"])
            .trim()
            .to_string();
        let count = s.workspace_count;
        if focused.is_empty() {
            d.bad("aerospace not answering: workspace pills cannot follow focus");
        } else if !focused
            .parse::<u32>()
            .map(|n| n <= count && focused.bytes().all(|b| b.is_ascii_digit()))
            .unwrap_or(false)
        {
            d.info(format!(
                "workspace {focused} is focused and has no pill (the bar shows 1-{count})"
            ));
        } else if sb_query(&format!("space.{focused}"))
            .and_then(|v| {
                v["geometry"]["background"]["drawing"]
                    .as_str()
                    .map(|s| s == "on")
            })
            .unwrap_or(false)
        {
            d.ok(format!(
                "workspace pill follows AeroSpace (workspace {focused})"
            ));
        } else {
            d.bad(format!(
                "workspace {focused} is focused but its pill is not lit; add to ~/.aerospace.toml:"
            ));
            println!("      exec-on-workspace-change = ['/bin/bash', '-c',");
            println!("        'sketchybar --trigger aerospace_workspace_change FOCUSED_WORKSPACE=$AEROSPACE_FOCUSED_WORKSPACE']");
        }
    }

    workspaces::doctor_workspaces(&mut d, &s, helper.is_some());

    if agent_plist(ALPHA).is_file() {
        if alpha_loaded() {
            d.ok("native menu bar hidden (menubar-alpha running)");
        } else {
            d.bad(
                "menubar-alpha stopped, the native bar slides in on hover (minbar native-bar hide)",
            );
        }
    }

    // The mic/camera watcher is part of the bar's daemon.
    if helper.is_some() {
        d.ok(format!("mic/camera indicator watching ({})", mic_cam_now()));
    } else {
        d.bad("mic/camera indicator not watching: the bar's daemon is not running (minbar reload)");
    }

    if s.raw("MINBAR_CLAWD") == Some("on") {
        let file = install::claude_settings();
        if file.is_file() && !owned_by_me(&file) {
            let user = std::env::var("USER").unwrap_or_default();
            d.bad(format!(
                "{} is not yours (a sudo'd installer?): sudo chown {user}:staff it",
                file.display()
            ));
        } else if hooks_installed() {
            d.ok(format!("clawd hooks in {}", file.display()));
        } else {
            d.info(
                "clawd hooks not installed: clawd only appears with them (minbar hooks install)",
            );
        }
    }
    if d.rc == 0 {
        Ok(())
    } else {
        Err(Exit(d.rc))
    }
}

fn owned_by_me(p: &std::path::Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    // SAFETY: geteuid has no failure mode.
    let me = unsafe { libc::geteuid() };
    std::fs::metadata(p).map(|m| m.uid() == me).unwrap_or(false)
}

pub fn do_inspect(item: &str) -> R {
    need_bar()?;
    let mut item = item.to_string();
    if item.is_empty() {
        if !interactive() {
            die!("inspect which item? (sketchybar --query bar lists them)");
        }
        let mut items: Vec<String> = sb_query("bar")
            .and_then(|v| {
                v["items"].as_array().map(|a| {
                    a.iter()
                        .filter_map(|i| i.as_str().map(String::from))
                        .collect()
                })
            })
            .unwrap_or_default();
        items.sort();
        let list: String = items.iter().map(|i| format!("{i}\n")).collect();
        match gum(
            &["filter", "--header", "inspect which item?  (esc: back)"],
            Some(&list),
        ) {
            Ok(i) => item = i,
            Err(_) => return Ok(()),
        }
    }
    let text = sb(&["--query", &item])?;
    let pretty = if serde_json::from_str::<serde_json::Value>(&text).is_ok() {
        jq_pretty(&text)
    } else {
        text
    };
    if interactive() && has("gum") {
        pager(pretty.as_bytes());
    } else {
        print!("{pretty}");
    }
    Ok(())
}

/// `jq .` on valid JSON: two-space indent, `"key": value`, `{}` and `[]` for
/// empty ones, and every literal kept as the bar wrote it (`0.000000` stays,
/// where a parse and print would say `0.0`).
pub fn jq_pretty(src: &str) -> String {
    let mut out = String::with_capacity(src.len() * 2);
    let mut depth = 0usize;
    let newline = |out: &mut String, depth: usize| {
        out.push('\n');
        out.push_str(&"  ".repeat(depth));
    };
    let mut chars = src.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            ' ' | '\t' | '\n' | '\r' => {}
            '"' => {
                out.push('"');
                while let Some(s) = chars.next() {
                    out.push(s);
                    if s == '\\' {
                        if let Some(e) = chars.next() {
                            out.push(e);
                        }
                    } else if s == '"' {
                        break;
                    }
                }
            }
            '{' | '[' => {
                while chars.peek().is_some_and(|n| n.is_ascii_whitespace()) {
                    chars.next();
                }
                let close = if c == '{' { '}' } else { ']' };
                if chars.peek() == Some(&close) {
                    chars.next();
                    out.push(c);
                    out.push(close);
                } else {
                    out.push(c);
                    depth += 1;
                    newline(&mut out, depth);
                }
            }
            '}' | ']' => {
                depth = depth.saturating_sub(1);
                newline(&mut out, depth);
                out.push(c);
            }
            ',' => {
                out.push(',');
                newline(&mut out, depth);
            }
            ':' => out.push_str(": "),
            other => out.push(other),
        }
    }
    out.push('\n');
    out
}

// ---------------------------------------------------------------- the interactive menu

fn self_exe() -> PathBuf {
    std::env::current_exe().unwrap_or_else(|_| PathBuf::from("minbar"))
}

/// `minbar <args>` in a child; its stdout captured, stderr kept.
fn self_output(args: &[&str]) -> String {
    Command::new(self_exe())
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default()
}

/// An action, as the shell's `(…) || true`: a die or an esc ends only it.
pub fn action(args: &[&str]) {
    let _ = Command::new(self_exe()).args(args).status();
}

/// An action whose output the menu drops (`… >/dev/null`).
pub fn action_quiet(args: &[&str]) {
    let _ = Command::new(self_exe())
        .args(args)
        .stdout(Stdio::null())
        .status();
}

fn pager(bytes: &[u8]) {
    if let Ok(mut child) = Command::new("gum")
        .arg("pager")
        .stdin(Stdio::piped())
        .spawn()
    {
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(bytes);
        }
        let _ = child.wait();
    }
}

/// `minbar <verb> 2>&1 | gum pager`.
fn paged(verb: &str) {
    let Ok((reader, writer)) = std::io::pipe() else {
        return;
    };
    let Ok(writer2) = writer.try_clone() else {
        return;
    };
    let child = Command::new(self_exe())
        .arg(verb)
        .stdin(Stdio::null())
        .stdout(writer)
        .stderr(writer2)
        .spawn();
    let Ok(mut child) = child else { return };
    let _ = Command::new("gum").arg("pager").stdin(reader).status();
    let _ = child.wait();
}

fn menu_controls() -> R {
    loop {
        let mut list = String::new();
        list += &format!("{:<26} {}\n", "Caffeine (keep awake)", state_of("caffeine"));
        list += &format!("{:<26} {}\n", "Wi-Fi radio", state_of("wifi"));
        list += &format!("{:<26} {}\n", "Bluetooth", state_of("bluetooth"));
        if has("tailscale") {
            list += &format!("{:<26} {}\n", "Tailscale", state_of("tailscale"));
        }
        list += &format!("{:<26} {}\n", "Sound: mute / unmute", state_of("volume"));
        list += "Sound: set volume…\n";
        let Ok(choice) = gum(
            &[
                "choose",
                "--header",
                "controls — enter toggles  (esc: back)",
            ],
            Some(&list),
        ) else {
            return Ok(());
        };
        if choice.starts_with("Caffeine") {
            action(&["toggle", "caffeine"]);
        } else if choice.starts_with("Wi-Fi") {
            action(&["toggle", "wifi"]);
        } else if choice.starts_with("Bluetooth") {
            action(&["toggle", "bluetooth"]);
        } else if choice.starts_with("Tailscale") {
            action(&["toggle", "tailscale"]);
        } else if choice.starts_with("Sound: mute") {
            action(&["toggle", "mute"]);
        } else if choice.starts_with("Sound: set") {
            if let Ok(n) = crate::common::ask("volume 0-100", "40") {
                action(&["volume", &n]);
            }
        }
    }
}

/// Stays open and reloads on every pick, to compare sizes on the bar itself.
fn menu_font_size() -> R {
    loop {
        let cur = cur_val("MINBAR_FONT_SIZE");
        let header = format!(
            "font size — now {cur}, settings {}  (esc: back)",
            base_val("MINBAR_FONT_SIZE")
        );
        let list: String = (10..=16).map(|n| format!("{n}\n")).collect();
        let Ok(n) = gum(
            &[
                "choose",
                "--height",
                "9",
                "--selected",
                &cur,
                "--header",
                &header,
            ],
            Some(&list),
        ) else {
            return Ok(());
        };
        action_quiet(&["font-size", &n]);
    }
}

fn menu_layout() -> R {
    loop {
        let mut list: String = layout_show()
            .lines()
            .filter(|l| !l.starts_with("workspaces"))
            .map(|l| format!("{l}\n"))
            .collect();
        list += "reset to the settings\n";
        let header = "layout — enter changes it and reloads; runtime only, minbar.conf stays the default  (esc: back)";
        let Ok(choice) = gum(&["choose", "--header", header], Some(&list)) else {
            return Ok(());
        };
        if choice.starts_with("variant") {
            action_quiet(&["layout", "variant", "toggle"]);
        } else if choice.starts_with("font-size") {
            let _ = menu_font_size();
        } else if choice.starts_with("stats") {
            action_quiet(&["layout", "stats", "toggle"]);
        } else if choice.starts_with("net") {
            action_quiet(&["layout", "net", "toggle"]);
        } else if choice.starts_with("wifi-name") {
            action_quiet(&["layout", "wifi-name", "toggle"]);
        } else if choice.starts_with("reset") {
            action_quiet(&["layout", "reset"]);
        }
    }
}

pub fn menu() -> R {
    if !has("gum") {
        die!("the interactive menu needs gum (brew install gum); `minbar help` lists the verbs");
    }
    loop {
        let live = preview_live();
        let header = if daemon_pid().is_some() {
            let mut h = format!("MinBar — {}", cur_val("MINBAR_VARIANT"));
            if live {
                h += &format!(", PREVIEW of {}", preview_src());
            }
            h
        } else {
            "MinBar — NOT RUNNING".to_string()
        };
        let preview_item = if live {
            "Preview: back to the installed config"
        } else {
            "Preview a checkout live"
        };
        let hide_item = if bar_hidden() {
            "Show the bar"
        } else {
            "Hide the bar"
        };
        let mut items = vec![
            "Status",
            "Doctor",
            "Controls",
            "Layout",
            "Font size",
            "Workspaces",
            "Clawd: sessions shown before +K",
            "Reload",
            "Restart",
            hide_item,
        ];
        if agent_plist(ALPHA).is_file() {
            items.push(if alpha_loaded() {
                "macOS menu bar: show it"
            } else {
                "macOS menu bar: hide it again"
            });
        }
        items.extend([preview_item, "Inspect an item", "Permissions", "Quit"]);
        let h = format!("{header}   (enter: pick, esc: quit)");
        let mut args = vec!["choose", "--header", &h];
        args.extend(items.iter().copied());
        let Ok(choice) = gum(&args, None) else {
            return Ok(());
        };
        match choice.as_str() {
            "Status" => paged("status"),
            "Doctor" => paged("doctor"),
            "Controls" => {
                let _ = menu_controls();
            }
            "Layout" => {
                let _ = menu_layout();
            }
            "Font size" => {
                let _ = menu_font_size();
            }
            "Workspaces" => {
                let _ = workspaces::menu_workspaces();
            }
            c if c.starts_with("Clawd") => {
                let _ = menu_clawd();
            }
            "Reload" => action(&["reload"]),
            "Restart" => action(&["restart"]),
            "Show the bar" => action(&["show"]),
            "Hide the bar" => action(&["hide"]),
            "macOS menu bar: show it" => action(&["native-bar", "show"]),
            "macOS menu bar: hide it again" => action(&["native-bar", "hide"]),
            c if c.starts_with("Preview a checkout") => {
                let cwd = std::env::current_dir().unwrap_or_default();
                if let Ok(d) = crate::common::ask("checkout to preview", &cwd.to_string_lossy()) {
                    action(&["preview", "on", &d]);
                }
            }
            c if c.starts_with("Preview: back") => action(&["preview", "off"]),
            c if c.starts_with("Inspect") => action(&["inspect"]),
            "Permissions" => action(&["permissions"]),
            "Quit" => return Ok(()),
            _ => {}
        }
    }
}
