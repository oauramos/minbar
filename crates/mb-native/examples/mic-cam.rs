//! `mic-cam`, run from the crate: compare with helpers/mic-cam (build/bin/mic-cam).
fn main() {
    let args: Vec<String> = std::env::args().collect();
    std::process::exit(mb_native::miccam::cli(&args));
}
