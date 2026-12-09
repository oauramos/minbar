//! `menubar-alpha`, run from the crate. Don't run it while MinBar's own
//! menubar-alpha agent runs: two connections setting the alpha would fight.
fn main() {
    let args: Vec<String> = std::env::args().collect();
    std::process::exit(mb_native::menubar_alpha::cli(&args));
}
