//! Total CPU busy percentage (cpu.sh: `iostat -n 0 -c 2 -w 1`, `us` + `sy`).
//!
//! iostat printed the second of two samples one second apart, which kept the
//! plugin alive for a second on every tick. The daemon instead keeps the
//! previous tick counts and reads the busy share since its last call, so the
//! window is the poll interval (STAT_FREQ: 2 s classic, 5 s mini) and nothing
//! sleeps. Same counters as iostat: host_statistics(HOST_CPU_LOAD_INFO), all
//! cores summed; `us` is user + nice, `sy` system, each rounded as iostat
//! prints them (`%.0f`, ties to even) and added as the shell's awk did.

use crate::cf;

type Ticks = [u32; libc::CPU_STATE_MAX as usize];

/// Busy % between calls: [`CpuSampler::sample`] compares with the previous call.
pub struct CpuSampler {
    prev: Option<Ticks>,
}

impl CpuSampler {
    pub fn new() -> Self {
        CpuSampler { prev: None }
    }

    /// 0..=100, rounded. The first call returns the average since boot.
    pub fn sample(&mut self) -> u32 {
        let Some(now) = load_ticks() else { return 0 };
        let prev = self
            .prev
            .replace(now)
            .unwrap_or([0; libc::CPU_STATE_MAX as usize]);
        busy_percent(&prev, &now)
    }
}

impl Default for CpuSampler {
    fn default() -> Self {
        Self::new()
    }
}

fn load_ticks() -> Option<Ticks> {
    let mut info = libc::host_cpu_load_info {
        cpu_ticks: [0; libc::CPU_STATE_MAX as usize],
    };
    let mut count = libc::HOST_CPU_LOAD_INFO_COUNT;
    // SAFETY: info is a host_cpu_load_info and count its size in integers,
    // as the flavor requires.
    let kr = unsafe {
        cf::host_statistics(
            cf::host(),
            libc::HOST_CPU_LOAD_INFO,
            &mut info as *mut _ as *mut libc::c_int,
            &mut count,
        )
    };
    (kr == 0).then_some(info.cpu_ticks)
}

/// The counters are 32-bit and wrap (natural_t): deltas wrap with them.
fn busy_percent(prev: &Ticks, now: &Ticks) -> u32 {
    let d = |i: libc::c_int| u64::from(now[i as usize].wrapping_sub(prev[i as usize]));
    let user = d(libc::CPU_STATE_USER) + d(libc::CPU_STATE_NICE);
    let system = d(libc::CPU_STATE_SYSTEM);
    let total = user + system + d(libc::CPU_STATE_IDLE);
    if total == 0 {
        return 0;
    }
    let pct = |v: u64| (100.0 * v as f64 / total as f64).round_ties_even() as u32;
    (pct(user) + pct(system)).min(100)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounds_like_iostat_and_wraps() {
        // user 10, sys 7, idle 83 of 100 ticks → 10 + 7
        assert_eq!(busy_percent(&[0, 0, 0, 0], &[10, 7, 83, 0]), 17);
        // nice counts as user
        assert_eq!(busy_percent(&[0, 0, 0, 0], &[5, 5, 85, 5]), 15);
        // a counter that wrapped since the last call
        assert_eq!(busy_percent(&[u32::MAX - 4, 0, 0, 0], &[5, 0, 90, 0]), 10);
        // nothing elapsed
        assert_eq!(busy_percent(&[1, 2, 3, 4], &[1, 2, 3, 4]), 0);
        // each part rounded on its own: 12.5 → 12 (even), 12.5 → 12
        assert_eq!(busy_percent(&[0; 4], &[25, 25, 150, 0]), 24);
    }

    #[test]
    fn samples_something() {
        let mut s = CpuSampler::new();
        assert!(s.sample() <= 100);
        assert!(s.sample() <= 100);
    }
}
