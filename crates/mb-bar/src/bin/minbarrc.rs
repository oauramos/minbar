//! The bar's config program (share/minbar/bar/minbarrc). SketchyBar resolves
//! its config path with realpath(3), so this must be a file of its own, not a
//! symlink to `minbar`: a symlink would run as `minbar`.
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(mb_bar::rc_main(&args));
}
