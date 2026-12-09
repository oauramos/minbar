//! What the bar shows about the system, read in-process: no tool is spawned on
//! a polling path (the shell plugins ran vm_stat, iostat, netstat, route, df,
//! pmset, networksetup, ipconfig, blueutil, osascript, sqlite3, pgrep on every
//! tick). Writes (a click turning Wi-Fi off) may still call a tool.
//!
//! CONTRACT: these signatures are used by mb-bar and the minbar CLI. Keep them;
//! add, don't rename. Every function is cheap enough for a 2 s poll unless its
//! doc says otherwise, and never panics on a missing device or permission.

pub mod cpu {
    /// Total CPU busy percentage between two calls (cpu.sh: `iostat -c 2 -w 1`,
    /// user + system). host_statistics(HOST_CPU_LOAD_INFO) tick deltas, so no
    /// 1 s sleep: the first call returns the average since boot.
    pub struct CpuSampler {
        _p: (),
    }

    impl CpuSampler {
        pub fn new() -> Self {
            todo!("mb-sys: cpu")
        }
        /// 0..=100, rounded.
        pub fn sample(&mut self) -> u32 {
            todo!("mb-sys: cpu")
        }
    }

    impl Default for CpuSampler {
        fn default() -> Self {
            Self::new()
        }
    }
}

pub mod mem {
    /// ram.sh: (active + wired + compressor pages) × page size ÷ hw.memsize,
    /// rounded (awk `%.0f`). None when the kernel won't say.
    pub fn ram_percent() -> Option<u32> {
        todo!("mb-sys: mem")
    }
}

pub mod disk {
    /// disk.sh: df's Capacity column for `path` (/System/Volumes/Data):
    /// used ÷ (used + available), rounded up, as df prints it.
    pub fn used_percent(path: &str) -> Option<u32> {
        todo!("mb-sys: disk {path}")
    }
}

pub mod net {
    /// `route get default`'s interface (en0, en5, utun4…).
    pub fn default_interface() -> Option<String> {
        todo!("mb-sys: net")
    }

    /// Cumulative (received, sent) bytes of `iface`, 64-bit (netstat -ibn's
    /// <Link> row), so a 4 GB wrap never reads as a reset.
    pub fn interface_bytes(iface: &str) -> Option<(u64, u64)> {
        todo!("mb-sys: net {iface}")
    }

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct HardwarePort {
        /// "Wi-Fi", "Ethernet", "Thunderbolt Bridge", "USB 10/100/1000 LAN"…
        pub name: String,
        /// "en0"…
        pub device: String,
    }

    /// `networksetup -listallhardwareports`, in its order.
    pub fn hardware_ports() -> Vec<HardwarePort> {
        todo!("mb-sys: net")
    }

    /// The Wi-Fi device (lib.sh wifi_iface).
    pub fn wifi_interface() -> Option<String> {
        todo!("mb-sys: net")
    }

    /// Every hardware port that is not Wi-Fi, a Thunderbolt port/bridge,
    /// Bluetooth or a tethered iPhone/iPad (lib.sh wired_ifaces).
    pub fn wired_interfaces() -> Vec<String> {
        todo!("mb-sys: net")
    }

    /// `ipconfig getifaddr <iface>`: its IPv4 address, if it has one.
    pub fn ipv4_address(iface: &str) -> Option<String> {
        todo!("mb-sys: net {iface}")
    }

    /// Is the Wi-Fi radio on (`networksetup -getairportpower`)?
    pub fn wifi_power(iface: &str) -> Option<bool> {
        todo!("mb-sys: net {iface}")
    }

    /// Turn the radio on or off (a click: may call networksetup).
    pub fn set_wifi_power(iface: &str, on: bool) -> std::io::Result<()> {
        todo!("mb-sys: net {iface} {on}")
    }

    /// The SSID as wifi.sh gets it (`ipconfig getsummary`, ` SSID : ` line),
    /// None when absent or `<redacted>`. Only called with MINBAR_SHOW_WIFI_NAME
    /// on, so it may spawn.
    pub fn wifi_ssid(iface: &str) -> Option<String> {
        todo!("mb-sys: net {iface}")
    }

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Service {
        /// false when the service is disabled (`(*)` in the order list).
        pub enabled: bool,
        pub name: String,
        pub device: String,
    }

    /// `networksetup -listnetworkserviceorder`, parsed (connection.sh).
    pub fn network_services() -> Vec<Service> {
        todo!("mb-sys: net")
    }

    /// `networksetup -setnetworkserviceenabled <name> on|off`.
    pub fn set_service_enabled(name: &str, on: bool) -> std::io::Result<()> {
        todo!("mb-sys: net {name} {on}")
    }
}

pub mod power {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Battery {
        pub percent: u32,
        /// On AC power (battery.sh greps 'AC Power'): charging or full.
        pub on_ac: bool,
    }

    /// The internal battery, None on a desktop (`pmset -g batt`).
    pub fn battery() -> Option<Battery> {
        todo!("mb-sys: power")
    }

    /// The rc's `pmset -g batt | grep -q InternalBattery`.
    pub fn has_internal_battery() -> bool {
        todo!("mb-sys: power")
    }
}

pub mod bluetooth {
    /// Controller power (`blueutil -p`), None when it can't be read (no
    /// Bluetooth permission for this process, no controller).
    pub fn power() -> Option<bool> {
        todo!("mb-sys: bluetooth")
    }

    /// Turn the controller on or off; false when that failed (bluetooth.sh
    /// then opens the Privacy pane).
    pub fn set_power(on: bool) -> bool {
        todo!("mb-sys: bluetooth {on}")
    }
}

pub mod audio {
    /// Default output device volume, 0-100 (`output volume of (get volume settings)`).
    pub fn output_volume() -> Option<u32> {
        todo!("mb-sys: audio")
    }

    pub fn output_muted() -> Option<bool> {
        todo!("mb-sys: audio")
    }

    /// Clamped to 0-100. False when the device has no settable volume.
    pub fn set_output_volume(v: u32) -> bool {
        todo!("mb-sys: audio {v}")
    }

    pub fn set_output_muted(muted: bool) -> bool {
        todo!("mb-sys: audio {muted}")
    }
}

pub mod procs {
    /// PIDs whose full command line is exactly `cmdline`, args joined by single
    /// spaces (`pgrep -xf`). Own user's processes are enough.
    pub fn pids_with_cmdline(cmdline: &str) -> Vec<i32> {
        todo!("mb-sys: procs {cmdline}")
    }

    /// Start `argv` in its own session, detached from us, stdio to /dev/null
    /// (caffeine.sh's `perl -MPOSIX=setsid -e 'setsid; exec @ARGV'`), so it
    /// outlives the bar. Returns its pid.
    pub fn spawn_detached(argv: &[&str]) -> std::io::Result<i32> {
        todo!("mb-sys: procs {argv:?}")
    }

    /// Is `name` an executable on PATH (`command -v`)?
    pub fn has_command(name: &str) -> bool {
        todo!("mb-sys: procs {name}")
    }
}

pub mod tailscale {
    /// `BackendState` is Running (`tailscale status --json --peers=false`).
    /// Spawns the CLI: there is no other public way to ask.
    pub fn running() -> Option<bool> {
        todo!("mb-sys: tailscale")
    }

    /// `tailscale up` / `tailscale down`.
    pub fn set(on: bool) -> bool {
        todo!("mb-sys: tailscale {on}")
    }
}

pub mod notifications {
    use std::path::PathBuf;

    /// `~/Library/Group Containers/group.com.apple.usernoted/db2/db`.
    pub fn db_path() -> PathBuf {
        todo!("mb-sys: notifications")
    }

    /// Seconds since 2001-01-01 (Cocoa reference date), notifications.sh `now`.
    pub fn cocoa_now() -> i64 {
        todo!("mb-sys: notifications")
    }

    /// `select count(*) from record where delivered_date > seen`, read-only.
    /// None without Full Disk Access or a database.
    pub fn count_since(seen: i64) -> Option<u64> {
        todo!("mb-sys: notifications {seen}")
    }

    /// Can this process read the database (probe.sh's `select 1`)?
    pub fn readable() -> bool {
        todo!("mb-sys: notifications")
    }
}

pub mod clock {
    /// strftime(3) in local time: `date '+%a %d %b  %H:%M'`.
    pub fn format_now(fmt: &str) -> String {
        todo!("mb-sys: clock {fmt}")
    }

    /// Unix seconds now (`date +%s`).
    pub fn unix_now() -> i64 {
        todo!("mb-sys: clock")
    }
}
