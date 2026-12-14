//! What the bar shows about the system, read in-process: no tool is spawned on
//! a polling path (the shell plugins ran vm_stat, iostat, netstat, route, df,
//! pmset, networksetup, ipconfig, blueutil, osascript, sqlite3, pgrep on every
//! tick). Writes (a click turning Wi-Fi off) may still call a tool, and so do
//! the two reads with no other public source: tailscale's state, and the SSID
//! (only shown with MINBAR_SHOW_WIFI_NAME).
//!
//! CONTRACT: these signatures are used by mb-bar and the minbar CLI. Keep them;
//! add, don't rename. Every function is cheap enough for a 2 s poll unless its
//! doc says otherwise, and never panics on a missing device or permission.
//! Nothing here holds state between calls except [`cpu::CpuSampler`] and
//! [`watch`], whose event sources live for the life of the process; every
//! other CF object, descriptor and database handle is released before
//! returning.

mod cf;
mod cmd;

pub mod apps;
pub mod audio;
pub mod bluetooth;
pub mod clock;
pub mod cpu;
pub mod disk;
pub mod mem;
pub mod net;
pub mod notifications;
pub mod power;
pub mod procs;
pub mod tailscale;
pub mod vms;
pub mod vpn;
pub mod watch;
