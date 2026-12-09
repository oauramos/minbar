//! Do miccam::watch's listeners fire? Without touching the mic or camera:
//! a read-only `osascript` volume query connects a new CoreAudio client,
//! which changes the process-object list the watcher listens to.
//!
//!   cargo run -p mb-native --example watchcheck
fn main() {
    let calls = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
    let c = calls.clone();
    mb_native::miccam::watch(move |s| {
        c.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        print!("callback: {}", s.to_text());
    })
    .expect("watch");
    println!(
        "after start: {} callback(s), {} rescan(s)",
        calls.load(std::sync::atomic::Ordering::Relaxed),
        mb_native::miccam::watch_rescans()
    );
    let out = std::process::Command::new("/usr/bin/osascript")
        .args(["-e", "output volume of (get volume settings)"])
        .output()
        .expect("osascript");
    println!(
        "osascript read the volume: {}",
        String::from_utf8_lossy(&out.stdout).trim()
    );
    std::thread::sleep(std::time::Duration::from_millis(1500));
    println!(
        "after a CoreAudio client came and went: {} callback(s), {} rescan(s)",
        calls.load(std::sync::atomic::Ordering::Relaxed),
        mb_native::miccam::watch_rescans()
    );
}
