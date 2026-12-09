//! `menus`, run from the crate: compare with helpers/menus (build/bin/menus).
fn main() {
    let args: Vec<String> = std::env::args().collect();
    std::process::exit(mb_native::menus::cli(&args));
}
