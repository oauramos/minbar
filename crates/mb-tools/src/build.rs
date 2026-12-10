//! The Makefile of 0.3.0: targets and `VAR=value` arguments as make took
//! them, the same steps and the same output (as `make -s`: a step is not
//! echoed). The install layout (Homebrew and Nix run `install`):
//!
//!   bin/minbar                                    the one executable: the CLI, and by the name
//!                                                 it runs under, menus / mic-cam / menubar-alpha
//!   libexec/minbar/{menus,menubar-alpha,mic-cam}  links to bin/minbar
//!   libexec/minbar/clawd-hook                     clawd's Claude Code hook, lean: it runs at
//!                                                 every Claude Code event
//!   libexec/minbar/minbar-bar                     the bar (mb-render), which MinBar.app runs
//!   share/minbar/bar/minbarrc                     the bar's config program, a file of its own:
//!                                                 the bar realpath()s its config, a link would
//!                                                 run as minbar
//!   share/minbar/{clawd,fonts,app}
//!   share/minbar/clawd/src/clawd.hook.sh          a link to libexec's clawd-hook: the path 0.2
//!                                                 wrote into ~/.claude/settings.json
//!
//! Private frameworks (SkyLight) are looked up at run time, so the build needs
//! only the macOS SDK.
use std::collections::HashMap;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::util::{absolute, command_line, repo, run};

const BUILD: &str = "build";
const RELEASE: &str = "target/release";

// Simple Icons as a font (CC0): brand logos Nerd Fonts lacks (Tailscale).
// Codepoints change per release, so fonts/simple-icons.tsv maps slug -> glyph
// and mb-conf's si_glyph looks them up. Homebrew passes its staged resource as
// SI_DIR and Nix its fetched tarball as SI_TARBALL (no network in either build);
// otherwise the tarball is downloaded.
const SI_VERSION: &str = "16.32.0";
const SI_SHA256: &str = "ba62d72011035947551db0b89f4d84814d8208c8c7b06f3f48f3ede38a20ff11";

/// The products `binaries` and `install` build.
const PRODUCTS: [&str; 4] = ["minbar", "mb-bar", "mb-clawd", "mb-render"];

/// make's variables: the command line first, then the environment for the
/// ones the Makefile set with `?=` (and SI_DIR, which it only read).
struct Vars {
    cli: HashMap<String, String>,
    base: PathBuf,
}

impl Vars {
    fn get(&self, name: &str) -> Option<String> {
        if let Some(v) = self.cli.get(name) {
            return Some(v.clone());
        }
        match name {
            "CARGO" | "PREFIX" | "RUNTIME_PREFIX" | "EXTRA_PATH" | "SI_TARBALL" | "SI_DIR" => {
                std::env::var(name).ok()
            }
            _ => None,
        }
    }

    fn cargo(&self) -> String {
        self.get("CARGO").unwrap_or_else(|| "cargo".into())
    }

    /// A path variable, relative ones against where the task was started.
    fn path(&self, name: &str) -> Option<PathBuf> {
        self.get(name)
            .filter(|v| !v.is_empty())
            .map(|v| absolute(&self.base, &v))
    }

    fn prefix(&self) -> PathBuf {
        self.path("PREFIX")
            .unwrap_or_else(|| PathBuf::from("/usr/local"))
    }

    fn runtime_prefix(&self) -> PathBuf {
        self.path("RUNTIME_PREFIX").unwrap_or_else(|| self.prefix())
    }

    fn si_tarball(&self) -> PathBuf {
        self.path("SI_TARBALL")
            .unwrap_or_else(|| default_tarball(&repo()))
    }
}

fn default_tarball(root: &Path) -> PathBuf {
    root.join(BUILD)
        .join(format!("simple-icons-font-{SI_VERSION}.tgz"))
}

pub fn main(args: &[String]) -> i32 {
    let base = std::env::current_dir().unwrap_or_else(|_| repo());
    let mut cli = HashMap::new();
    let mut targets = Vec::new();
    for a in args {
        match a.split_once('=') {
            Some((k, v)) if !k.is_empty() && !k.starts_with('-') => {
                cli.insert(k.to_string(), v.to_string());
            }
            _ => targets.push(a.as_str()),
        }
    }
    if targets.is_empty() {
        targets.push("all");
    }
    let vars = Vars { cli, base };
    let root = repo();
    if let Err(e) = std::env::set_current_dir(&root) {
        eprintln!("xtask: {}: {e}", root.display());
        return 2;
    }
    for t in targets {
        let r = match t {
            "all" => binaries(&vars).and_then(|_| fonts(&vars)),
            "binaries" => binaries(&vars),
            "fonts" => fonts(&vars),
            "install" => fonts(&vars).and_then(|_| install(&vars)),
            "check" => check(&vars),
            "clean" => clean(&vars),
            _ => {
                eprintln!("xtask: no task `{t}' (cargo xtask help)");
                return 2;
            }
        };
        if let Err(code) = r {
            eprintln!("xtask: *** [{t}] Error {code}");
            return 2;
        }
    }
    0
}

fn cargo_build(vars: &Vars) -> Command {
    let mut cmd = command_line(&vars.cargo());
    cmd.args(["build", "--release", "--locked"]);
    for p in PRODUCTS {
        cmd.args(["-p", p]);
    }
    cmd
}

fn binaries(vars: &Vars) -> Result<(), i32> {
    run(&mut cargo_build(vars))
}

fn mtime(p: &Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

/// fonts/simple-icons.tsv and fonts/SimpleIcons.otf, when the table is
/// missing or older than the tarball it comes from.
fn fonts(vars: &Vars) -> Result<(), i32> {
    let tsv = Path::new("fonts/simple-icons.tsv");
    let si_dir = vars.path("SI_DIR");
    if si_dir.is_none() {
        let tarball = vars.si_tarball();
        if !tarball.exists() {
            if tarball != default_tarball(&repo()) {
                eprintln!(
                    "xtask: no rule to make {}, needed by fonts/simple-icons.tsv",
                    tarball.display()
                );
                return Err(2);
            }
            download(&tarball)?;
        }
        let fresh = match (mtime(tsv), mtime(&tarball)) {
            (Some(t), Some(src)) => t >= src,
            _ => false,
        };
        if fresh {
            return Ok(());
        }
    } else if tsv.exists() {
        return Ok(());
    }
    make_fonts(si_dir, &vars.si_tarball())
}

/// curl, then shasum -c on the download: what the Makefile ran.
fn download(tarball: &Path) -> Result<(), i32> {
    let dir = tarball.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir).map_err(|_| 1)?;
    // The Makefile's path for it (relative), so shasum names it alike.
    let rel = tarball.strip_prefix(repo()).unwrap_or(tarball);
    let part = format!("{}.part", rel.display());
    let url = format!(
        "https://registry.npmjs.org/simple-icons-font/-/simple-icons-font-{SI_VERSION}.tgz"
    );
    run(Command::new("curl").args(["-fsSL", "-o", &part, &url]))?;
    let mut check = Command::new("shasum");
    check.args(["-a", "256", "-c", "-"]);
    check.stdin(std::process::Stdio::piped());
    let mut child = check.spawn().map_err(|e| {
        eprintln!("xtask: shasum: {e}");
        127
    })?;
    {
        use std::io::Write;
        let mut stdin = child.stdin.take().ok_or(1)?;
        writeln!(stdin, "{SI_SHA256}  {part}").map_err(|_| 1)?;
    }
    match child.wait() {
        Ok(s) if s.success() => {}
        Ok(s) => return Err(s.code().unwrap_or(1)),
        Err(_) => return Err(1),
    }
    std::fs::rename(&part, rel).map_err(|e| {
        eprintln!("xtask: {part}: {e}");
        1
    })
}

fn make_fonts(si_dir: Option<PathBuf>, tarball: &Path) -> Result<(), i32> {
    std::fs::create_dir_all("fonts").map_err(|_| 1)?;
    let mut src = match si_dir {
        Some(d) => d,
        None => {
            let dest = Path::new(BUILD).join("si");
            std::fs::create_dir_all(&dest).map_err(|_| 1)?;
            run(Command::new("tar")
                .arg("-xzf")
                .arg(tarball)
                .arg("-C")
                .arg(&dest))?;
            dest
        }
    };
    if !src.join("font").is_dir() {
        src = src.join("package");
    }
    println!("fonts from {}", src.display());
    let otf = src.join("font/SimpleIcons.otf");
    std::fs::copy(&otf, "fonts/SimpleIcons.otf").map_err(|e| {
        eprintln!("xtask: {}: {e}", otf.display());
        1
    })?;
    let json_path = src.join("font/simple-icons.json");
    let json = std::fs::read_to_string(&json_path).map_err(|e| {
        eprintln!("xtask: {}: {e}", json_path.display());
        1
    })?;
    let table = crate::glyphs::table(&json).map_err(|e| {
        eprintln!("xtask: {}: {e}", json_path.display());
        1
    })?;
    std::fs::write("fonts/simple-icons.tsv", table).map_err(|_| 1)
}

fn install(vars: &Vars) -> Result<(), i32> {
    let prefix = vars.prefix();
    let runtime = vars.runtime_prefix();
    let mut build = cargo_build(vars);
    build
        .env("MINBAR_PREFIX_BAKED", &runtime)
        .env("MINBAR_ROOT_BAKED", runtime.join("share/minbar"))
        .env("MINBAR_LIBEXEC_BAKED", runtime.join("libexec/minbar"))
        .env(
            "MINBAR_PATH_BAKED",
            vars.get("EXTRA_PATH").unwrap_or_default(),
        );
    run(&mut build)?;
    let io = |what: &Path, e: std::io::Error| {
        eprintln!("xtask: {}: {e}", what.display());
        1
    };
    let libexec = prefix.join("libexec/minbar");
    let share = prefix.join("share/minbar");
    for d in [prefix.join("bin"), libexec.clone(), share.join("bar")] {
        install_dir(&d).map_err(|e| io(&d, e))?;
    }
    let release = Path::new(RELEASE);
    for (from, to) in [
        ("minbar", prefix.join("bin/minbar")),
        ("minbarrc", share.join("bar/minbarrc")),
        ("minbar-clawd-hook", libexec.join("clawd-hook")),
        ("minbar-bar", libexec.join("minbar-bar")),
    ] {
        install_file(&release.join(from), &to).map_err(|e| io(&to, e))?;
    }
    for t in ["menus", "menubar-alpha", "mic-cam"] {
        let link = libexec.join(t);
        force_symlink("../../bin/minbar", &link).map_err(|e| io(&link, e))?;
    }
    let mask = umask();
    for item in ["clawd", "fonts", "app", "LICENSE", "NOTICE.md"] {
        let dest = share.join(item);
        copy_tree(Path::new(item), &dest, mask).map_err(|e| io(&dest, e))?;
    }
    let hook = share.join("clawd/src/clawd.hook.sh");
    force_symlink("../../../../libexec/minbar/clawd-hook", &hook).map_err(|e| io(&hook, e))?;
    Ok(())
}

/// `install -d`: the directory and its parents, 0755.
fn install_dir(d: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(d)?;
    std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o755))
}

/// `install -m 0755`: a fresh copy (never writing through an old file) with
/// exactly that mode.
fn install_file(from: &Path, to: &Path) -> std::io::Result<()> {
    let tmp = to.with_extension("xtask-tmp");
    std::fs::copy(from, &tmp)?;
    std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755))?;
    std::fs::rename(&tmp, to)
}

/// `ln -sf target link`.
fn force_symlink(target: &str, link: &Path) -> std::io::Result<()> {
    match std::fs::symlink_metadata(link) {
        Ok(m) if m.is_dir() => {
            return symlink(
                target,
                link.join(Path::new(target).file_name().unwrap_or_default()),
            )
        }
        Ok(_) => std::fs::remove_file(link)?,
        Err(_) => {}
    }
    symlink(target, link)
}

fn umask() -> u32 {
    // SAFETY: umask only swaps the process's file mode creation mask; it is
    // put back at once.
    unsafe {
        let m = libc::umask(0o022);
        libc::umask(m);
        m as u32
    }
}

/// `cp -R from to`: directories and files with their modes less the umask
/// (an existing file keeps its own), links copied as links.
fn copy_tree(from: &Path, to: &Path, mask: u32) -> std::io::Result<()> {
    let meta = std::fs::symlink_metadata(from)?;
    let mode = meta.permissions().mode() & 0o7777 & !mask;
    if meta.file_type().is_symlink() {
        let target = std::fs::read_link(from)?;
        if std::fs::symlink_metadata(to).is_ok() {
            std::fs::remove_file(to)?;
        }
        symlink(target, to)
    } else if meta.is_dir() {
        if !to.is_dir() {
            std::fs::create_dir(to)?;
            std::fs::set_permissions(to, std::fs::Permissions::from_mode(mode))?;
        }
        let mut entries: Vec<_> = std::fs::read_dir(from)?.collect::<Result<_, _>>()?;
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            copy_tree(&e.path(), &to.join(e.file_name()), mask)?;
        }
        Ok(())
    } else {
        let existed = to.exists();
        std::fs::write(to, std::fs::read(from)?)?;
        if !existed {
            std::fs::set_permissions(to, std::fs::Permissions::from_mode(mode))?;
        }
        Ok(())
    }
}

fn check(vars: &Vars) -> Result<(), i32> {
    let cargo = vars.cargo();
    run(command_line(&cargo).args(["fmt", "--all", "--check"]))?;
    run(command_line(&cargo).args([
        "clippy",
        "--workspace",
        "--all-targets",
        "--locked",
        "--",
        "-D",
        "warnings",
    ]))?;
    run(command_line(&cargo).args(["test", "--workspace", "--locked"]))
}

fn clean(vars: &Vars) -> Result<(), i32> {
    run(command_line(&vars.cargo()).arg("clean"))?;
    let _ = std::fs::remove_dir_all(BUILD);
    for f in ["fonts/SimpleIcons.otf", "fonts/simple-icons.tsv"] {
        let _ = std::fs::remove_file(f);
    }
    Ok(())
}
