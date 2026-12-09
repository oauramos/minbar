//! Print the system events mb_sys::watch produces: the current values once
//! (`snapshot`), then every event as it arrives, from an accessory
//! NSApplication (no Dock icon, never activated).
//!
//!     cargo run -p mb-sys --example watch [seconds]
//!
//! With `seconds` it exits after that long; without, it runs until killed.

use std::time::Duration;

use dispatch2::{DispatchQueue, DispatchTime};
use mb_sys::watch::{self, SysEvent};
use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};

fn print(kind: &str, event: &SysEvent) {
    println!("{kind:<8} {:<19} {event:?}", event.name());
}

fn main() {
    let seconds: Option<f64> = std::env::args().nth(1).map(|a| {
        a.parse()
            .ok()
            .filter(|s: &f64| s.is_finite() && *s >= 0.0)
            .expect("usage: watch [seconds]")
    });
    let mtm = MainThreadMarker::new().expect("main thread");
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);

    watch::start(|event| print("event", &event));
    for event in watch::snapshot() {
        print("snapshot", &event);
    }

    if let Some(seconds) = seconds {
        let when = DispatchTime::try_from(Duration::from_secs_f64(seconds)).expect("seconds");
        let _ = DispatchQueue::main().after(when, || std::process::exit(0));
    }
    app.run();
}
