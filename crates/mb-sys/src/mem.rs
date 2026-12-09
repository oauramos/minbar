//! RAM in use (ram.sh): vm_stat's active + wired + compressor-occupied pages
//! × the page size ÷ hw.memsize, printed with awk's `%.0f`. Same counters as
//! vm_stat (host_statistics64 HOST_VM_INFO64), same page size as `pagesize`
//! (16384 on Apple Silicon).

use crate::cf;

/// ram.sh: (active + wired + compressor pages) × page size ÷ hw.memsize,
/// rounded (awk `%.0f`). None when the kernel won't say.
pub fn ram_percent() -> Option<u32> {
    let (active, wired, compressor) = page_counts()?;
    let total = cf::sysctl_u64("hw.memsize").filter(|&t| t > 0)?;
    // SAFETY: sysconf has no preconditions.
    let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    let page = if page > 0 { page as u64 } else { 16384 };
    Some(percent(active + wired + compressor, page, total))
}

fn percent(pages: u64, page: u64, total: u64) -> u32 {
    (pages as f64 * page as f64 / total as f64 * 100.0).round_ties_even() as u32
}

fn page_counts() -> Option<(u64, u64, u64)> {
    // SAFETY: plain old data; the kernel fills it.
    let mut vm: libc::vm_statistics64 = unsafe { std::mem::zeroed() };
    let mut count = libc::HOST_VM_INFO64_COUNT;
    // SAFETY: vm is a vm_statistics64 and count its size in integers, as
    // HOST_VM_INFO64 requires.
    let kr = unsafe {
        cf::host_statistics64(
            cf::host(),
            libc::HOST_VM_INFO64,
            &mut vm as *mut _ as *mut libc::c_int,
            &mut count,
        )
    };
    if kr != 0 {
        return None;
    }
    // Copies, not references: the struct is packed.
    let (a, w, c) = (vm.active_count, vm.wire_count, vm.compressor_page_count);
    Some((u64::from(a), u64::from(w), u64::from(c)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formula_matches_ram_sh() {
        // 16 GiB in 16 KiB pages is 1048576 pages: half of them → 50
        assert_eq!(percent(524_288, 16384, 17_179_869_184), 50);
        // 0.4 % → 0, 0.6 % → 1
        assert_eq!(percent(4194, 16384, 17_179_869_184), 0);
        assert_eq!(percent(6291, 16384, 17_179_869_184), 1);
    }

    #[test]
    fn reads() {
        let p = ram_percent().expect("ram");
        assert!(p > 0 && p <= 100, "{p}");
    }
}
