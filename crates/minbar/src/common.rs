//! Paths, names and small helpers every part of the CLI shares (cli/common.sh).

use std::ffi::OsStr;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

use mb_conf::Settings;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// launchd labels: the bar, and the helper agents next to it. MICCAM and
/// WORKSPACES are a shell install's agents: the bar's daemon hosts both now,
/// so they are only ever removed.
pub const LABEL: &str = "com.github.oauramos.minbar";
pub const ALPHA: &str = "com.github.oauramos.minbar.menubar-alpha";
pub const MICCAM: &str = "com.github.oauramos.minbar.mic-cam";
pub const WORKSPACES: &str = "com.github.oauramos.minbar.workspaces";
pub const BUNDLE_ID: &str = "com.github.oauramos.minbar";

/// A verb's way out: the process exit code. `die` prints first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Exit(pub i32);

pub type R<T = ()> = Result<T, Exit>;

/// `die <message>`: "minbar: …" on stderr, exit 1.
macro_rules! die {
    ($($t:tt)*) => {{
        eprintln!("minbar: {}", format!($($t)*));
        return Err($crate::common::Exit(1));
    }};
}
pub(crate) use die;

pub fn note(msg: impl AsRef<str>) {
    eprintln!("minbar: {}", msg.as_ref());
}

/// Every path the CLI uses, resolved once (common.sh's globals).
pub struct Ctx {
    pub root: PathBuf,
    pub libexec: PathBuf,
    pub bar: PathBuf,
    pub rc: PathBuf,
    pub conf_dir: PathBuf,
    pub conf_file: PathBuf,
    pub state: PathBuf,
    pub ovr: PathBuf,
    pub preview: PathBuf,
    pub logs: PathBuf,
    pub agents: PathBuf,
    pub gui: String,
    pub app: PathBuf,
    pub home: PathBuf,
}

static CTX: OnceLock<Ctx> = OnceLock::new();

pub fn ctx() -> &'static Ctx {
    CTX.get_or_init(|| {
        let home = mb_conf::home();
        let root = mb_conf::minbar_root();
        let bar = root.join("bar");
        let state = mb_conf::state_dir();
        // SAFETY: getuid has no failure mode.
        let uid = unsafe { libc::getuid() };
        Ctx {
            libexec: libexec_dir(),
            rc: bar.join("minbarrc"),
            bar,
            root,
            conf_dir: mb_conf::conf_dir(),
            conf_file: mb_conf::conf_file(),
            ovr: state.join("layout.env"),
            state,
            preview: home.join(".cache/minbar-preview"),
            logs: mb_conf::logs_dir(),
            agents: home.join("Library/LaunchAgents"),
            gui: format!("gui/{uid}"),
            app: Settings::load().app_path(),
            home,
        }
    })
}

fn baked_prefix() -> Option<PathBuf> {
    if let Some(p) = option_env!("MINBAR_PREFIX_BAKED").filter(|p| !p.is_empty()) {
        return Some(PathBuf::from(p));
    }
    // make install bakes the root as <prefix>/share/minbar.
    let root = Path::new(option_env!("MINBAR_ROOT_BAKED").filter(|p| !p.is_empty())?);
    root.ends_with("share/minbar")
        .then(|| root.parent().and_then(Path::parent).map(Path::to_path_buf))?
}

/// Where the helper names (`menus`, `mic-cam`, `menubar-alpha`, links to this
/// executable) live: `$MINBAR_LIBEXEC`, the baked path, `<prefix>/libexec/minbar`
/// next to this executable, else the executable's own directory (a checkout).
fn libexec_dir() -> PathBuf {
    if let Some(p) = std::env::var_os("MINBAR_LIBEXEC").filter(|p| !p.is_empty()) {
        return PathBuf::from(p);
    }
    if let Some(p) = option_env!("MINBAR_LIBEXEC_BAKED").filter(|p| !p.is_empty()) {
        return PathBuf::from(p);
    }
    if let Some(prefix) = baked_prefix() {
        return prefix.join("libexec/minbar");
    }
    let exe = std::env::current_exe()
        .ok()
        .and_then(|p| p.canonicalize().ok());
    if let Some(exe) = exe {
        if let Some(dir) = exe.parent() {
            if let Some(prefix) = dir.parent() {
                let cand = prefix.join("libexec/minbar");
                if cand.is_dir() {
                    return cand;
                }
            }
            return dir.to_path_buf();
        }
    }
    PathBuf::from("/usr/local/libexec/minbar")
}

/// The `minbar` Claude Code's hooks run: a path that outlives upgrades. The
/// prefix `make install` baked (Homebrew's opt/, not the versioned Cellar),
/// else this executable as it was called.
pub fn stable_minbar() -> PathBuf {
    if let Some(prefix) = baked_prefix() {
        return prefix.join("bin/minbar");
    }
    std::env::current_exe().unwrap_or_else(|_| PathBuf::from("minbar"))
}

/// bin/minbar's PATH: the helpers first, the macOS tools (defaults, codesign,
/// security, launchctl, shasum) last, so a restricted PATH such as
/// home-manager's activation still finds them.
pub fn export_path() {
    let old = std::env::var("PATH").unwrap_or_default();
    // A package may bake the directories of the tools it depends on (Nix:
    // gum, sketchybar), in place of a wrapper script in front of every run.
    let extra = option_env!("MINBAR_PATH_BAKED")
        .filter(|p| !p.is_empty())
        .map(|p| format!("{p}:"))
        .unwrap_or_default();
    let path = format!(
        "{}:{extra}{old}:/usr/bin:/bin:/usr/sbin:/sbin",
        ctx().libexec.display()
    );
    // Before any thread starts: main calls this first.
    std::env::set_var("PATH", path);
}

static ASSUME_YES: AtomicBool = AtomicBool::new(false);

pub fn assume_yes() {
    ASSUME_YES.store(true, Ordering::Relaxed);
}

/// stdin + stderr, not stdout: menus run with stdout captured.
pub fn interactive() -> bool {
    // SAFETY: isatty on the standard descriptors.
    unsafe { libc::isatty(0) == 1 && libc::isatty(2) == 1 }
}

/// `command -v`.
pub fn which(name: &str) -> Option<PathBuf> {
    if name.contains('/') {
        let p = PathBuf::from(name);
        return is_executable(&p).then_some(p);
    }
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|d| d.join(name))
        .find(|p| is_executable(p))
}

pub fn has(name: &str) -> bool {
    which(name).is_some()
}

pub fn is_executable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p)
        .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

pub fn onoff(v: &str) -> &'static str {
    if v == "1" {
        "on"
    } else {
        "off"
    }
}

/// `confirm <question>`: yes with --yes, the default answer off a terminal.
pub fn confirm(question: &str) -> bool {
    if ASSUME_YES.load(Ordering::Relaxed) || !interactive() {
        return true;
    }
    if has("gum") {
        return Command::new("gum")
            .args(["confirm", question])
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
    }
    eprint!("{question} [Y/n] ");
    let _ = std::io::stderr().flush();
    let mut answer = String::new();
    if let Ok(mut tty) = std::fs::File::open("/dev/tty") {
        let mut buf = [0u8; 1];
        while tty.read(&mut buf).map(|n| n == 1).unwrap_or(false) && buf[0] != b'\n' {
            answer.push(buf[0] as char);
        }
    }
    !matches!(answer.trim(), "n" | "N" | "no" | "No")
}

/// `ask <prompt> [placeholder]`: esc makes gum exit 130 and the caller goes back.
pub fn ask(prompt: &str, placeholder: &str) -> R<String> {
    if !interactive() {
        die!("missing value: {prompt} (not a terminal; pass it as an argument)");
    }
    if !has("gum") {
        die!("the interactive menu needs gum (brew install gum)");
    }
    gum(
        &[
            "input",
            "--header",
            &format!("{prompt}  (esc: back)"),
            "--placeholder",
            placeholder,
        ],
        None,
    )
}

/// gum with its UI on the terminal and its answer captured; Err when it
/// exits non-zero (esc).
pub fn gum(args: &[&str], input: Option<&str>) -> R<String> {
    let mut cmd = Command::new("gum");
    cmd.args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit());
    cmd.stdin(if input.is_some() {
        Stdio::piped()
    } else {
        Stdio::inherit()
    });
    let Ok(mut child) = cmd.spawn() else {
        return Err(Exit(1));
    };
    if let Some(text) = input {
        let mut stdin = child.stdin.take().unwrap();
        let _ = stdin.write_all(text.as_bytes());
    }
    let out = child.wait_with_output().map_err(|_| Exit(1))?;
    if !out.status.success() {
        return Err(Exit(out.status.code().unwrap_or(1)));
    }
    Ok(String::from_utf8_lossy(&out.stdout)
        .trim_end_matches('\n')
        .to_string())
}

pub fn heading(text: &str) {
    if has("gum") {
        let _ = Command::new("gum").args(["style", "--bold", text]).status();
    } else {
        println!("{text}");
    }
}

/// Run a tool with the terminal's stdio; its failure is the verb's (`set -e`).
pub fn run<S: AsRef<OsStr>>(prog: &str, args: &[S]) -> R {
    match Command::new(prog).args(args).status() {
        Ok(s) if s.success() => Ok(()),
        Ok(s) => Err(Exit(s.code().unwrap_or(1))),
        Err(e) => {
            eprintln!("minbar: {prog}: {e}");
            Err(Exit(127))
        }
    }
}

/// Run quietly (stdout and stderr to /dev/null): did it succeed?
pub fn ok<S: AsRef<OsStr>>(prog: &str, args: &[S]) -> bool {
    Command::new(prog)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// `$(prog args 2>/dev/null)`: stdout, whatever the exit status.
pub fn out<S: AsRef<OsStr>>(prog: &str, args: &[S]) -> String {
    Command::new(prog)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default()
}

/// `$(prog args 2>&1)`: stdout then stderr, whatever the exit status.
pub fn out_all<S: AsRef<OsStr>>(prog: &str, args: &[S]) -> String {
    Command::new(prog)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map(|o| {
            let mut s = String::from_utf8_lossy(&o.stdout).into_owned();
            s.push_str(&String::from_utf8_lossy(&o.stderr));
            s
        })
        .unwrap_or_default()
}

/// The sketchybar MinBar runs: the one on PATH, resolved through symlinks so
/// the app copies a real file (Homebrew's bin/ entry is a link into the Cellar).
pub fn sketchybar_bin() -> R<PathBuf> {
    let Some(b) = which("sketchybar") else {
        die!("sketchybar is not installed (brew install felixkratz/formulae/sketchybar)")
    };
    Ok(b.canonicalize().unwrap_or(b))
}

/// The bar's pid, from its launchd agent.
pub fn daemon_pid() -> Option<i32> {
    let text = out("launchctl", &["print", &format!("{}/{LABEL}", ctx().gui)]);
    text.lines().find_map(|l| {
        let mut w = l.split_whitespace();
        (w.next() == Some("pid") && w.next() == Some("=")).then(|| w.next()?.parse().ok())?
    })
}

pub fn need_bar() -> R {
    if daemon_pid().is_none() {
        die!("MinBar is not running (minbar restart)");
    }
    Ok(())
}

/// The process the rc forks (the bar's daemon, which runs every item's events
/// and the mic/camera and app-workspace watchers): `$TMPDIR/minbar.<bar>.daemon.pid`
/// when it names a live process, else a process whose argv[0] is the rc
/// (`…/minbarrc`, or `minbar rc`) and is not SketchyBar itself.
pub fn bar_daemon_pid() -> Option<i32> {
    let pidfile = mb_bar::pid_file(&sbar::default_bar_name());
    if let Ok(text) = std::fs::read_to_string(pidfile) {
        if let Ok(pid) = text.trim().parse::<i32>() {
            // SAFETY: signal 0 only checks the process exists.
            if pid > 0 && unsafe { libc::kill(pid, 0) } == 0 {
                return Some(pid);
            }
        }
    }
    let ps = out("ps", &["-axo", "pid=,args="]);
    ps.lines().find_map(|l| {
        let l = l.trim_start();
        let (pid, args) = l.split_once(' ')?;
        let mut words = args.split_whitespace();
        let argv0 = words.next()?;
        let base = argv0.rsplit('/').next()?;
        let is_rc = base == "minbarrc" || (base == "minbar" && words.next() == Some("rc"));
        is_rc.then(|| pid.parse().ok())?
    })
}

/// Talk to the bar as the `sketchybar` client would: its answer on success;
/// a `[!]` answer printed to stderr and exit 1; no bar running: nothing.
pub fn sb(args: &[&str]) -> R<String> {
    let bar = sbar::Bar::new();
    match bar.request(args) {
        Ok(text) => Ok(text),
        Err(sbar::Error::NotRunning(_)) => Ok(String::new()),
        Err(sbar::Error::Bar(text)) => {
            eprint!("{text}");
            Err(Exit(1))
        }
        Err(e) => {
            eprintln!("minbar: {e}");
            Err(Exit(1))
        }
    }
}

/// `sketchybar --query <target>` parsed; None when there is no answer.
pub fn sb_query(target: &str) -> Option<serde_json::Value> {
    let bar = sbar::Bar::new();
    bar.query(target).ok()
}

/// Write `text` through a temp file next to `path`, then rename.
pub fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join(format!(
        ".{}.{}",
        path.file_name().and_then(|n| n.to_str()).unwrap_or("tmp"),
        std::process::id()
    ));
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

pub fn shell_quote(s: &str) -> String {
    if !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "/._-+:@%,=".contains(c))
    {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', r"'\''"))
    }
}
