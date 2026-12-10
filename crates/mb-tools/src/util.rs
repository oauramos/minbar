//! What every task shares: the repository root and running other programs.
use std::path::{Path, PathBuf};
use std::process::Command;

/// The repository root: two levels above this crate.
pub fn repo() -> PathBuf {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    here.parent()
        .and_then(Path::parent)
        .unwrap_or(here)
        .to_path_buf()
}

/// The working directory as a shell's $PWD names it (the path it was entered
/// by, links and all), else as the kernel does.
pub fn pwd() -> PathBuf {
    let real = std::env::current_dir().unwrap_or_default();
    match std::env::var_os("PWD").map(PathBuf::from) {
        Some(p) if p.is_absolute() && p.canonicalize().ok() == real.canonicalize().ok() => p,
        _ => real,
    }
}

/// `path` against `base` when relative.
pub fn absolute(base: &Path, path: &str) -> PathBuf {
    let p = Path::new(path);
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        base.join(p)
    }
}

/// Run `cmd` to its end; Err(exit code) when it failed or could not start,
/// having said why for the latter.
pub fn run(cmd: &mut Command) -> Result<(), i32> {
    match cmd.status() {
        Ok(s) if s.success() => Ok(()),
        Ok(s) => Err(s.code().unwrap_or(1)),
        Err(e) => {
            eprintln!("xtask: {}: {e}", cmd.get_program().to_string_lossy());
            Err(127)
        }
    }
}

/// A command line such as make's `$(CARGO)`: a program and its first words.
pub fn command_line(line: &str) -> Command {
    let mut words = line.split_whitespace();
    let mut cmd = Command::new(words.next().unwrap_or("cargo"));
    cmd.args(words);
    cmd
}

/// A scratch directory that goes away with this value (mktemp -d + trap).
pub struct TempDir(pub PathBuf);

impl TempDir {
    pub fn new(tag: &str) -> std::io::Result<Self> {
        let base = std::env::temp_dir();
        for n in 0..1000u32 {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.subsec_nanos())
                .unwrap_or(0);
            let p = base.join(format!("xtask-{tag}-{}-{nanos:x}-{n}", std::process::id()));
            match std::fs::create_dir(&p) {
                Ok(()) => return Ok(TempDir(p)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
        Err(std::io::Error::other("no free temporary directory name"))
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
