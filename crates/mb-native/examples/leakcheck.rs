//! Repeated calls must not grow the process: the daemon lists menus at every
//! app switch and reads the mic/camera state on every change, for weeks.
//!
//!   cargo run --release -p mb-native --example leakcheck [N]
//!
//! Prints the resident size after a warm-up and after N more calls of each.
fn rss_kb() -> u64 {
    // SAFETY: plain integers; all-zero is a valid value.
    let mut info: libc::rusage_info_v2 = unsafe { std::mem::zeroed() };
    // SAFETY: our own pid and a rusage_info_v2 out-buffer.
    let r = unsafe {
        libc::proc_pid_rusage(
            std::process::id() as i32,
            libc::RUSAGE_INFO_V2,
            (&mut info as *mut libc::rusage_info_v2).cast(),
        )
    };
    if r == 0 {
        info.ri_resident_size / 1024
    } else {
        0
    }
}

fn main() {
    let n: usize = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(10_000);
    let trusted = mb_native::ax::trusted(false);
    println!("accessibility trusted: {trusted}");

    for _ in 0..200 {
        let _ = mb_native::menus::list();
        let _ = mb_native::miccam::state();
    }
    let base = rss_kb();
    let t = std::time::Instant::now();
    let mut titles = 0;
    for _ in 0..n {
        titles = mb_native::menus::list().map(|v| v.len()).unwrap_or(0);
    }
    let menus_time = t.elapsed();
    let after_menus = rss_kb();
    let t = std::time::Instant::now();
    for _ in 0..n {
        let _ = mb_native::miccam::state();
    }
    let miccam_time = t.elapsed();
    let after_miccam = rss_kb();
    println!(
        "menus::list x{n}: {titles} titles, {:?}/call, rss {base} -> {after_menus} KB",
        menus_time / n as u32
    );
    println!(
        "miccam::state x{n}: {:?}/call, rss {after_menus} -> {after_miccam} KB",
        miccam_time / n as u32
    );
}
