//! menubar-alpha's Objective-C side, without SkyLight or the run loop: safe
//! while the real agent runs. Use a debug build, which checks each message's
//! selector and type encoding.
//!
//!   cargo run -p mb-native --example alpha-selfcheck
fn main() {
    match mb_native::menubar_alpha::selfcheck() {
        Ok(()) => {
            println!("menubar-alpha: AppKit loaded, observers registered, application registered")
        }
        Err(e) => {
            eprintln!("menubar-alpha selfcheck: {e}");
            std::process::exit(1);
        }
    }
}
