//! verify/cli/run.sh and verify/hook/run.sh of 0.3.0, and their stubs: what
//! rust-anything runs for each case, in a fresh copy of the case's home/.
//!
//!   xtask verify-run cli shell|rust ARGS…    the `minbar` CLI, hermetic
//!   xtask verify-run hook shell|rust STATE   clawd's Claude Code hook
//!
//! cli: HOME is the case's home/ (relative, so outputs name the same paths on
//! every run); launchctl knows no agent, so no verb sees a running bar or
//! reloads it; the bar is never reached: the shell's `sketchybar` is a stub
//! and the Rust side records (SBAR_RECORD), both into bar.log, one JSON array
//! per command line.
//!
//! hook: the session store, the Claude Code session registry and HOME are the
//! case's home/, so the case's written files are the store as the hook left
//! it. Both sides trigger claude_state on the running bar (the shell hook
//! finds the real sketchybar whatever PATH says); that only makes the bar
//! redraw.
//!
//! The shell sides are 0.2's CLI and hook, from a checkout of an older tag
//! (SHELL_MINBAR, SHELL_HOOK); only `app record` needs them. The stubs are
//! this executable, linked under target/verify-stubs as `sketchybar` and
//! `launchctl`.
use std::io::Write;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::util::{pwd, repo};

const STUBS: [&str; 2] = ["sketchybar", "launchctl"];

/// Run as a stub when this executable was started under a stub's name.
pub fn as_stub() -> Option<i32> {
    let argv0 = std::env::args_os().next()?;
    let name = Path::new(&argv0).file_name()?.to_str()?.to_string();
    match name.as_str() {
        // Records the command, as sbar's SBAR_RECORD does: one compact JSON
        // array per line.
        "sketchybar" => {
            let args: Vec<String> = std::env::args().skip(1).collect();
            let line = serde_json::to_string(&args).unwrap_or_default();
            let Ok(path) = std::env::var("SBAR_RECORD") else {
                return Some(1);
            };
            let written = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
                .and_then(|mut f| writeln!(f, "{line}"));
            Some(if written.is_ok() { 0 } else { 1 })
        }
        // No agent is loaded: nothing to print, nothing to touch.
        "launchctl" => Some(1),
        _ => None,
    }
}

/// target/verify-stubs, holding a link to this executable per stub.
fn stubs() -> std::io::Result<PathBuf> {
    let dir = repo().join("target/verify-stubs");
    std::fs::create_dir_all(&dir)?;
    let me = std::env::current_exe()?;
    for name in STUBS {
        let link = dir.join(name);
        if std::fs::read_link(&link).ok().as_deref() != Some(me.as_path()) {
            // Cases run side by side: a link of our own, renamed over the
            // old one, so no two runs ever see a half-made stub.
            let tmp = dir.join(format!(".{name}.{}", std::process::id()));
            let _ = std::fs::remove_file(&tmp);
            std::os::unix::fs::symlink(&me, &tmp)?;
            std::fs::rename(&tmp, &link)?;
        }
    }
    Ok(dir)
}

fn usage() -> i32 {
    eprintln!("verify-run cli shell|rust ARGS…  |  verify-run hook shell|rust STATE");
    64
}

/// exec() `cmd`; only returns when that failed.
fn exec(mut cmd: Command, what: &str) -> i32 {
    let e = cmd.exec();
    eprintln!("verify-run: {what}: {e}");
    127
}

fn required(var: &str, hint: &str) -> Option<String> {
    match std::env::var(var) {
        Ok(v) if !v.is_empty() => Some(v),
        _ => {
            eprintln!("verify-run: {var}: parameter null or not set ({hint})");
            None
        }
    }
}

pub fn main(args: &[String]) -> i32 {
    let (Some(kind), Some(side)) = (args.first(), args.get(1)) else {
        return usage();
    };
    let rest = &args[2..];
    let root = repo();
    let cwd = pwd();
    match kind.as_str() {
        "cli" => {
            let stub_dir = match stubs() {
                Ok(d) => d,
                Err(e) => {
                    eprintln!("verify-run: stubs: {e}");
                    return 1;
                }
            };
            let _ = std::fs::create_dir_all("home");
            let _ = std::fs::create_dir_all("tmp");
            let path = format!(
                "{}:/usr/bin:/bin:/usr/sbin:/sbin:/opt/homebrew/bin",
                stub_dir.display()
            );
            let mut cmd = match side.as_str() {
                // 0.2's bin/minbar from a checkout of an older tag.
                "shell" => {
                    let Some(sh) = required("SHELL_MINBAR", "<0.2 checkout>/bin/minbar") else {
                        return 1;
                    };
                    let mut c = Command::new("/bin/bash");
                    c.arg(sh);
                    c
                }
                "rust" => {
                    let exe = std::env::var("RUST_MINBAR")
                        .ok()
                        .filter(|v| !v.is_empty())
                        .map(PathBuf::from)
                        .unwrap_or_else(|| root.join("target/debug/minbar"));
                    let mut c = Command::new(exe);
                    c.env("MINBAR_ROOT", &root);
                    c
                }
                _ => return usage(),
            };
            cmd.args(rest)
                .env("HOME", "home")
                .env("TMPDIR", format!("{}/tmp/", cwd.display()))
                .env("MINBAR_CONF", "home/.config/minbar/minbar.conf")
                .env("SBAR_RECORD", cwd.join("home/bar.log"))
                .env("PATH", path);
            exec(cmd, side)
        }
        "hook" => {
            let _ = std::fs::create_dir_all("home");
            let mut cmd = match side.as_str() {
                // 0.2's clawd/src/clawd.hook.sh from a checkout of an older tag.
                "shell" => {
                    let Some(sh) = required("SHELL_HOOK", "<0.2 checkout>/clawd/src/clawd.hook.sh")
                    else {
                        return 1;
                    };
                    let mut c = Command::new("/bin/sh");
                    c.arg(sh);
                    c
                }
                "rust" => Command::new(
                    std::env::var("RUST_HOOK")
                        .ok()
                        .filter(|v| !v.is_empty())
                        .map(PathBuf::from)
                        .unwrap_or_else(|| root.join("target/debug/minbar-clawd-hook")),
                ),
                _ => return usage(),
            };
            let home = cwd.join("home");
            cmd.args(rest)
                .env("HOME", &home)
                .env("XDG_CACHE_HOME", home.join(".cache"))
                .env("CLAUDE_CONFIG_DIR", home.join(".claude"));
            exec(cmd, side)
        }
        _ => usage(),
    }
}
