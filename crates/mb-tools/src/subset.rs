//! scripts/hack-subset.sh of 0.3.0: fonts/HackNerdFont-MinBar.ttf, Hack Nerd
//! Font Regular cut down to ASCII, Latin-1 and the icons MinBar's code draws
//! (every private-use character in crates/), so the bar ships its icon font
//! instead of asking for a cask. Run it again after adding an icon to the code.
//!
//!   cargo xtask font-subset <HackNerdFont-Regular.ttf>
//!
//! The source is HackNerdFont-Regular.ttf from a Nerd Fonts release (Hack.zip;
//! the committed subset comes from Nerd Fonts 3.5.1, Hack 3.003). Needs
//! pyftsubset (fonttools): `nix shell nixpkgs#python3Packages.fonttools`.
use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use crate::util::{absolute, repo, run};

fn private_use(c: u32) -> bool {
    (0xE000..=0xF8FF).contains(&c) || (0xF0000..=0xFFFFD).contains(&c)
}

/// The private-use codepoints in `text`: literal characters, and `\u{…}`
/// escapes.
fn codepoints(text: &str, out: &mut BTreeSet<u32>) {
    out.extend(text.chars().map(|c| c as u32).filter(|&c| private_use(c)));
    let re = regex_lite::Regex::new(r"\\u\{([0-9a-fA-F]+)\}").expect("escape pattern");
    for m in re.captures_iter(text) {
        if let Ok(c) = u32::from_str_radix(&m[1], 16) {
            if private_use(c) {
                out.insert(c);
            }
        }
    }
}

/// Every `.rs` file under `dir`, at any depth.
fn rust_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        let Ok(t) = e.file_type() else { continue };
        if t.is_dir() {
            rust_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

pub fn main(args: &[String]) -> i32 {
    let Some(src) = args.first() else {
        eprintln!("usage: cargo xtask font-subset <HackNerdFont-Regular.ttf>");
        return 64;
    };
    let src = absolute(&std::env::current_dir().unwrap_or_default(), src);
    let root = repo();
    if let Err(e) = std::env::set_current_dir(&root) {
        eprintln!("xtask: {}: {e}", root.display());
        return 1;
    }
    let mut files = Vec::new();
    rust_files(Path::new("crates"), &mut files);
    let mut cps = BTreeSet::new();
    for f in &files {
        if let Ok(bytes) = std::fs::read(f) {
            // Python's read_text(errors="ignore"): undecodable bytes dropped.
            codepoints(
                &String::from_utf8_lossy(&bytes).replace('\u{FFFD}', ""),
                &mut cps,
            );
        }
    }
    let icons: Vec<String> = cps.iter().map(|c| format!("U+{c:04X}")).collect();
    let icons = icons.join(",");
    println!("icons: {icons}");
    let pyftsubset = std::env::var("PYFTSUBSET")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "pyftsubset".into());
    let unicodes = format!("--unicodes=U+0020-007E,U+00A0-00FF,{icons}");
    if let Err(code) = run(Command::new(&pyftsubset).arg(&src).args([
        unicodes.as_str(),
        "--layout-features=*",
        "--name-IDs=*",
        "--name-languages=*",
        "--name-legacy",
        "--notdef-outline",
        "--output-file=fonts/HackNerdFont-MinBar.ttf",
    ])) {
        return code;
    }
    match run(Command::new("ls").args(["-l", "fonts/HackNerdFont-MinBar.ttf"])) {
        Ok(()) => 0,
        Err(code) => code,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literals_and_escapes() {
        let mut s = BTreeSet::new();
        // Built at run time: a literal here would add these to the font.
        let text = format!(
            "{} {} {} {}",
            char::from_u32(0xE0A0).unwrap(),
            ["\\u{", "f0001", "}"].concat(),
            ["\\u{", "41", "}"].concat(),
            char::from_u32(0xF8FF).unwrap()
        );
        codepoints(&text, &mut s);
        assert_eq!(s.into_iter().collect::<Vec<_>>(), [0xE0A0, 0xF8FF, 0xF0001]);
    }
}
