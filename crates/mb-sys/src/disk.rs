//! Disk use (disk.sh: `df -k /System/Volumes/Data`, the Capacity column).
//!
//! On APFS every volume of a container shares its free space, so the
//! container's `f_blocks - f_bfree` counts all of them (system, VM, preboot…).
//! macOS's df reports the volume's own use instead (ATTR_VOL_SPACEUSED) next
//! to the space still available to it, and so does this.

use std::ffi::{c_void, CString};

/// df's Capacity for `path`: the volume's space used ÷ (used + available to
/// non-root), rounded up as df prints it.
pub fn used_percent(path: &str) -> Option<u32> {
    let c = CString::new(path).ok()?;
    // SAFETY: plain old data the call fills.
    let mut st: libc::statfs = unsafe { std::mem::zeroed() };
    // SAFETY: valid C string and out-pointer.
    if unsafe { libc::statfs(c.as_ptr(), &mut st) } != 0 {
        return None;
    }
    let bsize = u64::from(st.f_bsize).max(1);
    let used = match volume_space_used(&st) {
        Some(bytes) => bytes / bsize,
        // Not every file system reports it: blocks - free, as df falls back to.
        None => st.f_blocks.saturating_sub(st.f_bfree),
    };
    Some(capacity(used, st.f_bavail))
}

/// ATTR_VOL_SPACEUSED of the volume holding `st` (asked at its mount point).
fn volume_space_used(st: &libc::statfs) -> Option<u64> {
    // SAFETY: f_mntonname is a NUL-terminated C string the kernel filled.
    let mnt = unsafe { std::ffi::CStr::from_ptr(st.f_mntonname.as_ptr()) };
    // SAFETY: plain old data.
    let mut req: libc::attrlist = unsafe { std::mem::zeroed() };
    req.bitmapcount = libc::ATTR_BIT_MAP_COUNT;
    req.volattr = libc::ATTR_VOL_INFO | libc::ATTR_VOL_SPACEUSED;
    // The reply: a u32 length, then the off_t. 4-byte packed.
    #[repr(C, packed(4))]
    struct Reply {
        len: u32,
        used: i64,
    }
    let mut reply = Reply { len: 0, used: 0 };
    // SAFETY: valid path, request, and a reply buffer of the stated size.
    let rc = unsafe {
        libc::getattrlist(
            mnt.as_ptr(),
            &mut req as *mut libc::attrlist as *mut c_void,
            &mut reply as *mut Reply as *mut c_void,
            std::mem::size_of::<Reply>(),
            0,
        )
    };
    let (len, used) = (reply.len, reply.used);
    (rc == 0 && len as usize >= std::mem::size_of::<Reply>() && used >= 0).then_some(used as u64)
}

fn capacity(used: u64, bavail: u64) -> u32 {
    let used = used as u128;
    let avail = bavail as u128 + used;
    if avail == 0 {
        return 100;
    }
    (used * 100).div_ceil(avail) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounds_up_like_df() {
        // df -k on this machine: Used 158033952, Available 31709264 → 84%
        // (83.29 rounded up).
        assert_eq!(capacity(158_033_952, 31_709_264), 84);
        assert_eq!(capacity(0, 0), 100);
        assert_eq!(capacity(50, 50), 50);
        assert_eq!(capacity(1, 199), 1);
    }

    #[test]
    fn reads_root() {
        let p = used_percent("/").expect("statfs /");
        assert!(p <= 100);
        assert_eq!(used_percent("/no/such/path"), None);
    }
}
