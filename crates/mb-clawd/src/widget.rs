//! clawd.widget.sh: clawd's event, items and box, added from the rc.
//!
//! Herd slots are bar items, and items can only be added from the rc, so the
//! pool is built up front (CLAWD_HERD_POOL, never fewer than the rc cap or a
//! runtime cap already asks for); unused slots stay drawing=off and the render
//! decides how many to fill. The item that ran clawd.plugin.sh gets
//! `mach_helper` instead of `script`, so its events reach the daemon.

use std::path::Path;

use sbar::Batch;

use crate::config::{Config, Style};
use crate::{Layout, Mode};

/// Builds the widget's commands into `b` and returns what the rc needs.
pub fn add(b: &mut Batch, cfg: &mut Config, helper: &str) -> Layout {
    let state = cfg.state_dir.clone();
    for d in ["", "sessions", "agents", "owners"] {
        let _ = std::fs::create_dir_all(state.join(d));
    }
    cfg.grow_pool();
    // The resolved settings, for `minbar clawd` (and a shell plugin, if one
    // still runs against this store).
    let _ = std::fs::write(state.join("clawd.env"), cfg.env_file());
    stop_shell_workers(&state);

    let pos = cfg.position.clone();
    // Nothing fires claude_state while a session just sits asleep, so with
    // hibernation on the driver also runs once a minute, to fold a session
    // into the hibernation clawd soon after it crosses CLAWD_HIBERNATE_AFTER.
    let freq = if cfg.n("hibernate_after") > 0 {
        "60"
    } else {
        "0"
    };
    let helper_prop = format!("mach_helper={helper}");

    b.add_event("claude_state");

    let box_members: Vec<String>;
    let mode;
    if cfg.herd() {
        mode = Mode::Herd;
        // The invisible driver: always takes claude_state and drives the slots.
        b.add_item("clawd", &pos).set(
            "clawd",
            [
                "drawing=off",
                "width=0",
                "updates=on",
                "icon.drawing=off",
                "label.drawing=off",
                "background.drawing=off",
                &helper_prop,
                &format!("update_freq={freq}"),
            ],
        );
        b.subscribe("clawd", ["claude_state"]);
        let pool = cfg.n("herd_pool").max(0);
        // The right side lays out right to left: hibernation clawd, overflow
        // and the high slots go first, so it reads s0 s1 … +K zZ.
        if pos == "right" {
            add_hibernate(b, cfg, &pos);
            add_more(b, cfg, &pos);
            for k in (0..pool).rev() {
                add_slot(b, cfg, &pos, k);
            }
        } else {
            for k in 0..pool {
                add_slot(b, cfg, &pos, k);
            }
            add_more(b, cfg, &pos);
            add_hibernate(b, cfg, &pos);
        }
        // An explicit member list: SketchyBar's regex has no alternation.
        let mut m: Vec<String> = (0..pool).rev().map(|k| format!("clawd.s{k}")).collect();
        m.push("clawd.more".into());
        m.push("clawd.hibernate".into());
        box_members = m;
    } else {
        mode = Mode::Hero;
        // Left to right: [clawd] [dots]; the right side lays out right to left.
        let dots = cfg.show_dots == "1";
        if pos == "right" {
            if dots {
                add_dots(b, cfg, &pos);
            }
            add_mascot(b, cfg, &pos, &helper_prop, freq);
        } else {
            add_mascot(b, cfg, &pos, &helper_prop, freq);
            if dots {
                add_dots(b, cfg, &pos);
            }
        }
        box_members = vec!["clawd".into(), "/clawd\\..*/".into()];
    }

    b.add_bracket("clawd_box", box_members.iter().cloned()).set(
        "clawd_box",
        [
            format!("background.color={}", cfg.bg),
            format!("background.border_color={}", cfg.border),
            format!("background.border_width={}", cfg.border_width),
            format!("background.corner_radius={}", cfg.radius),
            format!("background.height={}", cfg.height),
        ],
    );
    // The first render, which picks up sessions already running.
    b.trigger("claude_state", &[]);
    Layout { mode, box_members }
}

/// The shell's animation workers outlive a bar reload and would go on driving
/// the same slots as the daemon: stop them, as the widget did on every load.
/// Skipped under SBAR_RECORD, where nothing outside the recording is touched,
/// and for any bar but MinBar's own (a test bar under another name, or
/// MINBAR_E2E): the workers it would stop belong to the bar that is running.
fn stop_shell_workers(state: &Path) {
    if std::env::var_os("SBAR_RECORD").is_some_and(|v| !v.is_empty())
        || sbar::default_bar_name() != "sketchybar"
        || std::env::var("MINBAR_E2E").as_deref() == Ok("1")
    {
        return;
    }
    for tag in ["__clawd_anim__", "__clawd_herd_anim__"] {
        let _ = std::process::Command::new("/usr/bin/pkill")
            .args(["-f", tag])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
    let _ = std::fs::remove_file(state.join("anim.pid"));
    let _ = std::fs::remove_file(state.join("herd.pid"));
}

/// The badges' look, shared by the mascot, the slots and the hibernation clawd.
fn sprite_props(cfg: &Config, image: &str) -> Vec<String> {
    vec![
        format!("background.image={image}"),
        format!("background.image.scale={}", cfg.img_scale),
        "background.image.drawing=on".into(),
        "background.color=0x00000000".into(),
        format!("icon.font={}", cfg.agent_font),
        format!("icon.color={}", cfg.agent_color),
        "icon.align=left".into(),
        format!("icon.y_offset={}", cfg.agent_yoff),
    ]
}

fn add_mascot(b: &mut Batch, cfg: &Config, pos: &str, helper_prop: &str, freq: &str) {
    b.add_item("clawd", pos);
    let mut p;
    if cfg.style == Style::Image {
        p = sprite_props(cfg, &cfg.idle_pose());
        p.extend([
            "icon.padding_left=0".into(),
            "icon.padding_right=0".into(),
            "icon.drawing=off".into(),
            format!("label.font={}", cfg.ask_font),
            format!("label.color={}", cfg.ask_color),
            "label.align=right".into(),
            format!("label.y_offset={}", cfg.ask_yoff),
            "label.padding_left=0".into(),
            "label.padding_right=0".into(),
            "label.drawing=off".into(),
            format!("width={}", cfg.img_width),
            format!("padding_left={}", cfg.img_pad_left),
        ]);
    } else {
        p = vec![
            format!("icon={}", cfg.idle_pose()),
            format!("icon.font={}", cfg.icon_font),
            format!("icon.color={}", cfg.fg),
            "icon.padding_left=8".into(),
            "icon.padding_right=6".into(),
            format!("label.font={}", cfg.ask_font),
            format!("label.color={}", cfg.ask_color),
            "label.padding_right=6".into(),
            "label.drawing=off".into(),
        ];
    }
    p.push(helper_prop.to_string());
    p.push(format!("update_freq={freq}"));
    b.set("clawd", p).subscribe("clawd", ["claude_state"]);
}

fn add_dots(b: &mut Batch, cfg: &Config, pos: &str) {
    b.add_item("clawd.sessions", pos).set(
        "clawd.sessions",
        [
            "icon.drawing=off".to_string(),
            "label=".into(),
            format!("label.font={}", cfg.dot_font),
            format!("label.color={}", cfg.dot_color),
            "label.padding_left=4".into(),
            "label.padding_right=8".into(),
        ],
    );
}

fn add_slot(b: &mut Batch, cfg: &Config, pos: &str, k: i64) {
    let name = format!("clawd.s{k}");
    let mut p = sprite_props(cfg, &cfg.f_sleep());
    p.extend([
        "icon.padding_left=0".into(),
        "icon.padding_right=0".into(),
        "icon.drawing=off".into(),
        format!("label.font={}", cfg.ask_font),
        format!("label.color={}", cfg.ask_color),
        "label.align=right".into(),
        format!("label.y_offset={}", cfg.ask_yoff),
        "label.padding_left=0".into(),
        "label.padding_right=0".into(),
        "label.drawing=off".into(),
        format!("width={}", cfg.img_width),
        format!("padding_left={}", cfg.img_pad_left),
        "drawing=off".into(),
    ]);
    b.add_item(&name, pos).set(&name, p);
}

fn add_more(b: &mut Batch, cfg: &Config, pos: &str) {
    b.add_item("clawd.more", pos).set(
        "clawd.more",
        [
            "icon.drawing=off".to_string(),
            "label=".into(),
            "label.drawing=off".into(),
            format!("label.font={}", cfg.dot_font),
            format!("label.color={}", cfg.dot_color),
            "label.padding_left=4".into(),
            "label.padding_right=8".into(),
            "drawing=off".into(),
        ],
    );
}

/// The hibernation clawd: one sleeping sprite for every session idle past
/// CLAWD_HIBERNATE_AFTER. Never a session of its own, so its badge has the
/// whole width: the count, pinned top-left like the agent badge.
fn add_hibernate(b: &mut Batch, cfg: &Config, pos: &str) {
    let mut p = sprite_props(cfg, &cfg.f_sleep());
    p.extend([
        format!("icon.width={}", cfg.img_width),
        "icon.padding_left=0".into(),
        "icon.padding_right=0".into(),
        "label.drawing=off".into(),
        format!("width={}", cfg.img_width),
        format!("padding_left={}", cfg.img_pad_left),
        "drawing=off".into(),
    ]);
    b.add_item("clawd.hibernate", pos).set("clawd.hibernate", p);
}
