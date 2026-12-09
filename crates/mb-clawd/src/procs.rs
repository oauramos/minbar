//! What clawd asks about processes, answered by libproc and sysctl instead of
//! `ps` (the hook runs on every Claude Code event; the shell spent a `ps` per
//! question).
//!
//! The start stamp must read exactly as clawd.hook.sh wrote it, so the store
//! stays shared with a shell install: `ps -o lstart=` is strftime's `%c` in the
//! C locale ("Wed Dec  9 12:13:04 2026") padded to the column's 28 characters,
//! then `tr -s ' ' '_'` folds every run of spaces, the padding included, into
//! one underscore: "Wed_Dec_9_12:13:04_2026_".

use std::ffi::c_void;

fn bsdinfo(pid: i32) -> Option<libc::proc_bsdinfo> {
    if pid <= 0 {
        return None;
    }
    // SAFETY: proc_bsdinfo is plain data; zeroed is a valid value to fill.
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as i32;
    // SAFETY: the buffer is exactly `size` bytes of a proc_bsdinfo.
    let n = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDTBSDINFO,
            0,
            &mut info as *mut _ as *mut c_void,
            size,
        )
    };
    (n == size).then_some(info)
}

/// The parent of `pid` (`ps -o ppid=`), None when it is gone.
pub fn ppid(pid: i32) -> Option<i32> {
    bsdinfo(pid).map(|i| i.pbi_ppid as i32)
}

/// `ps -o lstart= -p PID | tr -s ' ' '_' | tr -d '\n'`, None when `pid` is gone.
pub fn start_stamp(pid: i32) -> Option<String> {
    let info = bsdinfo(pid)?;
    Some(lstart_stamp(info.pbi_start_tvsec as i64))
}

const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// The stamp for a start time in Unix seconds, in local time. Written out
/// rather than through strftime so a locale can never change it: the hook and
/// the daemon run under different environments and must agree.
pub fn lstart_stamp(secs: i64) -> String {
    // SAFETY: tm is plain data; localtime_r fills it from a valid time_t.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let t = secs as libc::time_t;
    // SAFETY: both pointers are to locals.
    unsafe { libc::localtime_r(&t, &mut tm) };
    let day = DAYS.get(tm.tm_wday as usize).copied().unwrap_or("Sun");
    let mon = MONTHS.get(tm.tm_mon as usize).copied().unwrap_or("Jan");
    // "%a %b %e %H:%M:%S %Y" is 24 characters for any year 1000-9999, and the
    // column is 28 wide, so the padding always folds into one trailing "_".
    format!(
        "{day}_{mon}_{}_{:02}:{:02}:{:02}_{}_",
        tm.tm_mday,
        tm.tm_hour,
        tm.tm_min,
        tm.tm_sec,
        tm.tm_year + 1900
    )
}

/// A process's argv (KERN_PROCARGS2), None when it can't be read (gone, or
/// another user's).
pub fn argv(pid: i32) -> Option<Vec<String>> {
    if pid <= 0 {
        return None;
    }
    let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
    let mut size: libc::size_t = 0;
    // SAFETY: a size query (null buffer) on a valid mib.
    let r = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            3,
            std::ptr::null_mut(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if r != 0 || size < 4 {
        return None;
    }
    let mut buf = vec![0u8; size];
    // SAFETY: buf holds `size` bytes, the size the kernel asked for.
    let r = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            3,
            buf.as_mut_ptr() as *mut c_void,
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if r != 0 || size < 4 {
        return None;
    }
    buf.truncate(size);
    // Layout: argc (int), the executable path, NUL padding, then argv[0..argc].
    let argc = i32::from_ne_bytes([buf[0], buf[1], buf[2], buf[3]]).max(0) as usize;
    let mut rest = &buf[4..];
    let path_end = rest.iter().position(|&b| b == 0)?;
    rest = &rest[path_end..];
    let start = rest.iter().position(|&b| b != 0)?;
    rest = &rest[start..];
    let mut out = Vec::with_capacity(argc);
    for part in rest.split(|&b| b == 0).take(argc) {
        out.push(String::from_utf8_lossy(part).into_owned());
    }
    Some(out)
}

/// `ps -o comm=`: argv[0] as the process was started, else the kernel's name.
fn comm(pid: i32) -> Option<String> {
    if let Some(a) = argv(pid) {
        if let Some(first) = a.into_iter().next() {
            return Some(first);
        }
    }
    let info = bsdinfo(pid)?;
    let raw: Vec<u8> = info
        .pbi_comm
        .iter()
        .take_while(|&&c| c != 0)
        .map(|&c| c as u8)
        .collect();
    Some(String::from_utf8_lossy(&raw).into_owned())
}

/// Does `pid` look like the Claude Code CLI: installed as `claude`, or a JS
/// runtime running it (clawd.hook.sh is_claude)?
pub fn is_claude(pid: i32) -> bool {
    let Some(c) = comm(pid) else { return false };
    match c.rsplit('/').next().unwrap_or("") {
        "claude" => true,
        "node" | "bun" | "deno" => argv(pid)
            .map(|a| a.join(" ").contains("claude"))
            .unwrap_or(false),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stamp_matches_ps_shape() {
        let me = std::process::id() as i32;
        let s = start_stamp(me).expect("own start time");
        assert!(s.ends_with('_'));
        assert!(!s.contains(' '));
        assert!(!s.contains("__"));
        assert_eq!(s.split('_').count(), 6, "{s}");
    }

    #[test]
    fn own_argv_is_readable() {
        let a = argv(std::process::id() as i32).unwrap();
        assert!(!a.is_empty());
        assert!(!is_claude(std::process::id() as i32));
    }
}
