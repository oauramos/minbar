//! scripts/icon.sh of 0.3.0: app/AppIcon.icns from the two drawings in
//! app/icon. The .icns is committed, so only a change to a drawing needs this
//! (and rsvg-convert: `nix shell nixpkgs#librsvg`, or brew install librsvg).
//!   minbar.svg        128 px and up
//!   minbar-small.svg  16 and 32 px: the claw in one piece, a bar for the word
use std::process::Command;

use crate::util::{repo, run, TempDir};

pub fn main(_args: &[String]) -> i32 {
    let app = repo().join("app");
    if let Err(e) = std::env::set_current_dir(&app) {
        eprintln!("xtask: {}: {e}", app.display());
        return 1;
    }
    let tmp = match TempDir::new("icon") {
        Ok(t) => t,
        Err(e) => {
            eprintln!("xtask: a temporary directory: {e}");
            return 1;
        }
    };
    let set_dir = tmp.0.join("AppIcon.iconset");
    if let Err(e) = std::fs::create_dir(&set_dir) {
        eprintln!("xtask: {}: {e}", set_dir.display());
        return 1;
    }
    for size in [16u32, 32, 128, 256, 512] {
        let drawing = if size > 32 {
            "icon/minbar.svg"
        } else {
            "icon/minbar-small.svg"
        };
        for (px, name) in [
            (size, format!("icon_{size}x{size}.png")),
            (size * 2, format!("icon_{size}x{size}@2x.png")),
        ] {
            let px = px.to_string();
            if let Err(code) = run(Command::new("rsvg-convert")
                .args(["-w", &px, "-h", &px, drawing, "-o"])
                .arg(set_dir.join(name)))
            {
                return code;
            }
        }
    }
    if let Err(code) = run(Command::new("iconutil")
        .args(["--convert", "icns", "--output", "AppIcon.icns"])
        .arg(&set_dir))
    {
        return code;
    }
    println!("app/AppIcon.icns");
    0
}
