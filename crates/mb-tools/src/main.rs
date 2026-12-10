//! `cargo xtask <task>`: MinBar's build, install and maintenance tasks, the
//! Makefile, scripts/*.sh and clawd's Python tools of 0.3.0 in Rust.
//!
//! Build (make-style: targets, then `VAR=value`):
//!   cargo xtask [all]                        the executables and the Simple Icons font
//!   cargo xtask install PREFIX=… [RUNTIME_PREFIX=…] [EXTRA_PATH=…] [SI_DIR=… | SI_TARBALL=…]
//!   cargo xtask check                        fmt --check, clippy -D warnings, the tests
//!   cargo xtask binaries | fonts | clean
//!
//! Maintenance:
//!   cargo xtask privacy                      personal data in any file git would commit
//!   cargo xtask font-subset <HackNerdFont-Regular.ttf>
//!   cargo xtask icon                         app/AppIcon.icns from app/icon/*.svg
//!   cargo xtask clawd-frames [--out DIR] [--color RRGGBB] …
//!   cargo xtask readme-assets [--out DIR]    clawd's README pictures
//!   cargo xtask verify-run cli|hook shell|rust ARGS…   verify/'s runner
mod assets;
mod build;
mod frames;
mod glyphs;
mod icon;
mod privacy;
mod subset;
mod util;
mod verify;

const USAGE: &str = "\
usage: cargo xtask <task> [args]

build (targets and VAR=value, as make took them):
  [all]                 the executables (target/release) and the Simple Icons font into fonts/
  binaries | fonts      one half of that
  install PREFIX=…      the install layout Homebrew and Nix run
                        [RUNTIME_PREFIX=…] [EXTRA_PATH=…] [SI_DIR=… | SI_TARBALL=…] [CARGO=…]
  check                 cargo fmt --check, clippy -D warnings, the tests
  clean                 cargo clean and the generated fonts

maintenance:
  privacy               personal data in any file git would commit
  font-subset <ttf>     fonts/HackNerdFont-MinBar.ttf from Hack Nerd Font Regular (needs pyftsubset)
  icon                  app/AppIcon.icns from app/icon (needs rsvg-convert)
  clawd-frames          clawd's sprite as PNGs (--out --color --dead-color --cell-w --cell-h --pose)
  readme-assets         clawd's README pictures into clawd/assets (--out DIR)
  verify-run            verify/'s runner: verify-run cli|hook shell|rust ARGS…
";

fn main() {
    // Under a stub's name (verify-run puts links to this executable first on
    // PATH), be that stub.
    if let Some(code) = verify::as_stub() {
        std::process::exit(code);
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let rest = args.get(1..).unwrap_or(&[]);
    let code = match args.first().map(String::as_str) {
        Some("privacy") => privacy::main(rest),
        Some("font-subset") => subset::main(rest),
        Some("icon") => icon::main(rest),
        Some("clawd-frames") => frames::main(rest),
        Some("readme-assets") => assets::main(rest),
        Some("verify-run") => verify::main(rest),
        Some("help" | "-h" | "--help") => {
            print!("{USAGE}");
            0
        }
        _ => build::main(&args),
    };
    std::process::exit(code);
}
