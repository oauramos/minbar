//! Every reading mb-sys offers, and what one call costs (µs). Reads only:
//! nothing here changes the system. `--warm` repeats each read once first,
//! so first-call setup (CoreWLAN's XPC connection, framework loading) is
//! shown apart from the steady cost the daemon pays.
use std::time::Instant;

use mb_sys::*;

fn time<T: std::fmt::Debug>(label: &str, warm: bool, mut f: impl FnMut() -> T) -> T {
    if warm {
        f();
    }
    let t = Instant::now();
    let v = f();
    let us = t.elapsed().as_micros();
    println!("{label:<34} {us:>8} µs  {v:?}");
    v
}

/// Resident memory (KiB) and open descriptors of this process.
fn footprint() -> (u64, usize) {
    // SAFETY: plain old data proc_pidinfo fills for our own pid.
    let mut ti: libc::proc_taskinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_taskinfo>() as libc::c_int;
    // SAFETY: buffer and size describe ti.
    unsafe {
        libc::proc_pidinfo(
            libc::getpid(),
            libc::PROC_PIDTASKINFO,
            0,
            &mut ti as *mut _ as *mut libc::c_void,
            size,
        )
    };
    let fds = std::fs::read_dir("/dev/fd").map(|d| d.count()).unwrap_or(0);
    (ti.pti_resident_size / 1024, fds)
}

/// `--soak N`: every polling read N times, as the daemon would over days,
/// then the memory and descriptor counts before and after.
fn soak(n: usize) {
    let wifi = net::wifi_interface().unwrap_or_default();
    let mut cpu = cpu::CpuSampler::new();
    let round = |cpu: &mut cpu::CpuSampler| {
        cpu.sample();
        mem::ram_percent();
        disk::used_percent("/System/Volumes/Data");
        if let Some(i) = net::default_interface() {
            net::interface_bytes(&i);
        }
        for w in net::wired_interfaces() {
            net::ipv4_address(&w);
        }
        net::wifi_power(&wifi);
        net::network_services();
        power::battery();
        bluetooth::power();
        audio::output_volume();
        audio::output_muted();
        procs::pids_with_cmdline("caffeinate -disu");
        notifications::count_since(0);
        clock::format_now("%a %d %b  %H:%M");
    };
    // Warm up: frameworks and caches load on first use.
    for _ in 0..20 {
        round(&mut cpu);
    }
    let (rss0, fd0) = footprint();
    let t = Instant::now();
    for k in 1..=n {
        round(&mut cpu);
        if k % (n / 5).max(1) == 0 {
            let (rss, fds) = footprint();
            println!("  after {k:>6}: RSS {rss} KiB, fds {fds}");
        }
    }
    let (rss1, fd1) = footprint();
    println!(
        "{n} rounds in {:?} ({:.0} µs a round): RSS {rss0} → {rss1} KiB, fds {fd0} → {fd1}",
        t.elapsed(),
        t.elapsed().as_micros() as f64 / n as f64
    );
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if let Some(i) = args.iter().position(|a| a == "--soak") {
        soak(args.get(i + 1).and_then(|n| n.parse().ok()).unwrap_or(2000));
        return;
    }
    let warm = args.iter().any(|a| a == "--warm");
    let mut cpu = cpu::CpuSampler::new();
    time("cpu (since boot)", false, || cpu.sample());
    std::thread::sleep(std::time::Duration::from_secs(1));
    time("cpu (last 1 s)", false, || cpu.sample());
    time("mem::ram_percent", warm, mem::ram_percent);
    time("disk::used_percent Data", warm, || {
        disk::used_percent("/System/Volumes/Data")
    });
    let iface = time("net::default_interface", warm, net::default_interface);
    if let Some(i) = &iface {
        time("net::interface_bytes(default)", warm, || {
            net::interface_bytes(i)
        });
    }
    time("net::hardware_ports", warm, net::hardware_ports);
    let wifi = time("net::wifi_interface", warm, net::wifi_interface);
    time("net::wired_interfaces", warm, net::wired_interfaces);
    for w in net::wired_interfaces() {
        time(&format!("net::ipv4_address({w})"), warm, || {
            net::ipv4_address(&w)
        });
    }
    if let Some(w) = &wifi {
        time(&format!("net::ipv4_address({w})"), warm, || {
            net::ipv4_address(w)
        });
        time("net::wifi_power", warm, || net::wifi_power(w));
        time("net::wifi_ssid (spawns)", false, || net::wifi_ssid(w));
    }
    time("net::network_services", warm, net::network_services);
    time("power::battery", warm, power::battery);
    time(
        "power::has_internal_battery",
        warm,
        power::has_internal_battery,
    );
    time("bluetooth::authorization", warm, bluetooth::authorization);
    time("bluetooth::power", warm, bluetooth::power);
    time("audio::output_volume", warm, audio::output_volume);
    time("audio::output_muted", warm, audio::output_muted);
    time("procs::pids_with_cmdline", warm, || {
        procs::pids_with_cmdline("caffeinate -disu")
    });
    time("procs::has_command(tailscale)", warm, || {
        procs::has_command("tailscale")
    });
    time(
        "tailscale::backend_state (spawns)",
        false,
        tailscale::backend_state,
    );
    time("notifications::readable", warm, notifications::readable);
    time("notifications::count_since(0)", warm, || {
        notifications::count_since(0)
    });
    time("clock::format_now", warm, || {
        clock::format_now("%a %d %b  %H:%M")
    });
    let running = time("vms::running", warm, vms::running);
    time("vms::stopped", warm, || vms::stopped(&running));
}
