//! scripts/privacy-check.sh of 0.3.0: fails when a file in the repo carries
//! something personal: absolute home paths, private-network addresses, tailnet
//! names, e-mail addresses. Personal words (host names, names, places) are not
//! listed here, which would publish them: they live one ERE per line in
//! .privacy-patterns (git-ignored) or the file $MINBAR_PRIVACY_PATTERNS names;
//! CI writes it from a secret.
//!
//!   cargo xtask privacy          every file git would commit
//!
//! Output as `grep -nIE` printed it, pattern by pattern: `file:line:text`.
use std::io::Write;
use std::path::Path;
use std::process::Command;

const GENERIC: [&str; 4] = [
    r"/Users/[A-Za-z0-9._-]+",
    r"(^|[^0-9.])(192\.168|10\.[0-9]{1,3}\.[0-9]{1,3}|172\.(1[6-9]|2[0-9]|3[01]))\.[0-9]{1,3}",
    r"[A-Za-z0-9-]+\.ts\.net",
    r"[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}",
];

/// Never scanned: the private patterns themselves, and the shell script of
/// 0.3.0 that wrote the generic ones down. This file is scanned: none of the
/// generic patterns matches it (a test checks).
const SKIP: [&str; 2] = [".privacy-patterns", "scripts/privacy-check.sh"];

/// git's own output for `args` in the current directory; its exit code (with
/// its message already on stderr) when it fails.
fn git(args: &[&str]) -> Result<String, i32> {
    match Command::new("git")
        .args(args)
        .stderr(std::process::Stdio::inherit())
        .output()
    {
        Ok(o) if o.status.success() => Ok(String::from_utf8_lossy(&o.stdout).into_owned()),
        Ok(o) => Err(o.status.code().unwrap_or(1)),
        Err(e) => {
            eprintln!("xtask: git: {e}");
            Err(127)
        }
    }
}

/// An ERE as grep -E read it, in regex-lite's syntax: `\<` and `\>` (word
/// starts and ends) become `\b`.
fn ere(p: &str) -> String {
    p.replace(r"\<", r"\b").replace(r"\>", r"\b")
}

pub fn main(_args: &[String]) -> i32 {
    let top = match git(&["rev-parse", "--show-toplevel"]) {
        Ok(t) => t.trim_end_matches('\n').to_string(),
        Err(code) => return code,
    };
    if let Err(e) = std::env::set_current_dir(&top) {
        eprintln!("xtask: {top}: {e}");
        return 1;
    }

    let mut patterns: Vec<String> = GENERIC.iter().map(|s| s.to_string()).collect();
    let extra = std::env::var("MINBAR_PRIVACY_PATTERNS")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| ".privacy-patterns".into());
    match std::fs::read_to_string(&extra) {
        Ok(text) if Path::new(&extra).is_file() => {
            for line in text.lines() {
                if line.is_empty() || line.starts_with('#') {
                    continue;
                }
                patterns.push(line.to_string());
            }
        }
        _ => eprintln!("privacy-check: no {extra}, checking the generic patterns only"),
    }

    let listed = match git(&["ls-files", "--cached", "--others", "--exclude-standard"]) {
        Ok(l) => l,
        Err(code) => return code,
    };
    let files: Vec<&str> = listed
        .lines()
        .filter(|f| !SKIP.contains(f) && Path::new(f).is_file())
        .collect();
    // grep -I: a file with a NUL in it is binary, and skipped.
    let texts: Vec<Option<Vec<u8>>> = files
        .iter()
        .map(|f| std::fs::read(f).ok().filter(|b| !b.contains(&0)))
        .collect();

    let mut out = std::io::stdout().lock();
    let mut hit = false;
    for p in &patterns {
        let re = match regex_lite::Regex::new(&ere(p)) {
            Ok(re) => re,
            Err(e) => {
                eprintln!("grep: {p}: {e}");
                continue;
            }
        };
        for (f, text) in files.iter().zip(&texts) {
            let Some(text) = text else { continue };
            let mut lines: Vec<&[u8]> = text.split(|&b| b == b'\n').collect();
            if text.ends_with(b"\n") {
                lines.pop();
            }
            for (n, line) in lines.iter().enumerate() {
                if re.is_match(&String::from_utf8_lossy(line)) {
                    hit = true;
                    // grep names the file only when it was given more than one.
                    if files.len() > 1 {
                        let _ = write!(out, "{f}:");
                    }
                    let _ = write!(out, "{}:", n + 1);
                    let _ = out.write_all(line);
                    let _ = out.write_all(b"\n");
                }
            }
        }
    }
    if hit {
        return 1;
    }
    let _ = writeln!(
        out,
        "privacy-check: clean ({} files, {} patterns)",
        files.len(),
        patterns.len()
    );
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generic_patterns_miss_their_own_source() {
        let src = include_str!("privacy.rs");
        for p in GENERIC {
            let re = regex_lite::Regex::new(p).unwrap();
            for line in src.lines() {
                assert!(!re.is_match(line), "{p} matches {line}");
            }
        }
    }

    #[test]
    fn word_edges() {
        let re = regex_lite::Regex::new(&ere(r"\<cat\>")).unwrap();
        assert!(re.is_match("a cat sat"));
        assert!(!re.is_match("concatenate"));
    }
}
