//! The clock (clock.sh: `date '+%a %d %b  %H:%M'`).

use std::ffi::CString;

extern "C" {
    fn tzset();
}

/// strftime(3) in local time: `date '+%a %d %b  %H:%M'`. Names come from the
/// C locale, as the plugins got them under launchd. tzset runs every call so
/// a daemon that lives for weeks follows a time-zone change.
pub fn format_now(fmt: &str) -> String {
    let Ok(cfmt) = CString::new(fmt) else {
        return String::new();
    };
    // SAFETY: time with a null out-pointer; tzset has no preconditions.
    let t = unsafe {
        tzset();
        libc::time(std::ptr::null_mut())
    };
    // SAFETY: plain old data localtime_r fills.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: valid in and out pointers.
    if unsafe { libc::localtime_r(&t, &mut tm) }.is_null() {
        return String::new();
    }
    let mut buf = vec![0u8; 256];
    // SAFETY: buf is writable for its length; strftime NUL-terminates and
    // returns the length written (0 when it did not fit).
    let n = unsafe {
        libc::strftime(
            buf.as_mut_ptr() as *mut libc::c_char,
            buf.len(),
            cfmt.as_ptr(),
            &tm,
        )
    };
    String::from_utf8_lossy(&buf[..n]).into_owned()
}

/// Unix seconds now (`date +%s`).
pub fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats() {
        let s = format_now("%a %d %b  %H:%M");
        assert_eq!(s.len(), 17, "{s:?}");
        assert_eq!(&s[3..4], " ");
        assert_eq!(&s[10..12], "  ");
        assert!(unix_now() > 1_700_000_000);
    }
}
