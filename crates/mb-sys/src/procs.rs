//! Processes: caffeine.sh's `pgrep -xf 'caffeinate -disu'` and its detached
//! start, and `command -v`.

use std::ffi::{c_void, CString};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

/// PIDs whose full command line is exactly `cmdline`, args joined by single
/// spaces (`pgrep -xf` with a literal pattern). Other users' arguments are
/// unreadable without root, as for pgrep, so only our own processes match.
/// Every pid on the system but this process's.
pub fn all_pids() -> Vec<i32> {
    let mut pids = vec![0 as libc::c_int; 4096];
    loop {
        let size = (pids.len() * std::mem::size_of::<libc::c_int>()) as libc::c_int;
        // SAFETY: buffer and its byte size.
        let n = unsafe { libc::proc_listallpids(pids.as_mut_ptr() as *mut c_void, size) };
        if n < 0 {
            return Vec::new();
        }
        if (n as usize) < pids.len() {
            pids.truncate(n as usize);
            break;
        }
        pids.resize(pids.len() * 2, 0);
    }
    // SAFETY: getpid has no preconditions.
    let me = unsafe { libc::getpid() };
    pids.retain(|&p| p > 0 && p != me);
    pids
}

/// The path of `pid`'s executable.
pub fn exe_of(pid: i32) -> Option<std::path::PathBuf> {
    let mut buf = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: buf is as large as proc_pidpath may write.
    let n = unsafe { libc::proc_pidpath(pid, buf.as_mut_ptr().cast(), buf.len() as u32) };
    if n <= 0 {
        return None;
    }
    buf.truncate(n as usize);
    Some(std::path::PathBuf::from(
        String::from_utf8_lossy(&buf).into_owned(),
    ))
}

pub fn pids_with_cmdline(cmdline: &str) -> Vec<i32> {
    let mut buf = vec![0u8; argmax()];
    all_pids()
        .into_iter()
        .filter(|&p| cmdline_of(p, &mut buf).is_some_and(|c| c == cmdline))
        .collect()
}

fn argmax() -> usize {
    let mut mib = [libc::CTL_KERN, libc::KERN_ARGMAX];
    let mut v: libc::c_int = 0;
    let mut len = std::mem::size_of::<libc::c_int>();
    // SAFETY: out-pointer and length describe a local int.
    let rc = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            2,
            &mut v as *mut _ as *mut c_void,
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    if rc == 0 && v > 0 {
        v as usize
    } else {
        1 << 20
    }
}

/// argv joined by spaces, from KERN_PROCARGS2: argc, the exec path, NUL
/// padding, then argc strings (then the environment, ignored).
fn cmdline_of(pid: i32, buf: &mut [u8]) -> Option<String> {
    let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
    let mut len = buf.len();
    // SAFETY: buf is writable for len bytes.
    let rc = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            3,
            buf.as_mut_ptr() as *mut c_void,
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    if rc != 0 {
        return None;
    }
    parse_procargs(&buf[..len])
}

fn parse_procargs(b: &[u8]) -> Option<String> {
    let argc = i32::from_ne_bytes(b.get(..4)?.try_into().ok()?);
    let mut rest = &b[4..];
    // exec path, then its padding NULs
    let end = rest.iter().position(|&c| c == 0)?;
    rest = &rest[end..];
    let start = rest.iter().position(|&c| c != 0)?;
    rest = &rest[start..];
    // Each argument ends with a NUL; a buffer cut short reads as unknown.
    let mut args = Vec::with_capacity(argc.max(0) as usize);
    for _ in 0..argc.max(0) {
        let end = rest.iter().position(|&c| c == 0)?;
        args.push(String::from_utf8_lossy(&rest[..end]).into_owned());
        rest = &rest[end + 1..];
    }
    Some(args.join(" "))
}

/// Start `argv` in its own session, detached from us, stdio to /dev/null
/// (caffeine.sh's `perl -MPOSIX=setsid -e 'setsid; exec @ARGV'`), so it
/// outlives the bar. Returns its pid.
///
/// Double fork: the middle process exits at once and is reaped here, so the
/// tool is launchd's child and never a zombie of a daemon that doesn't wait
/// for it. Everything is prepared before fork; the children only make
/// async-signal-safe calls.
pub fn spawn_detached(argv: &[&str]) -> io::Result<i32> {
    let (path, cargs) = detached_argv(argv)?;
    let mut ptrs: Vec<*const libc::c_char> = cargs.iter().map(|a| a.as_ptr()).collect();
    ptrs.push(std::ptr::null());
    let devnull = CString::new("/dev/null").unwrap();
    let mut pipe = [0 as libc::c_int; 2];
    // SAFETY: pipe fills two fds.
    if unsafe { libc::pipe(pipe.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    extern "C" {
        static environ: *const *const libc::c_char;
    }
    // SAFETY: fork; in the child only async-signal-safe calls follow (setsid,
    // fork, open, dup2, close, write, execve, _exit) on data built above.
    let mid = unsafe { libc::fork() };
    if mid < 0 {
        let e = io::Error::last_os_error();
        // SAFETY: our pipe fds.
        unsafe {
            libc::close(pipe[0]);
            libc::close(pipe[1]);
        }
        return Err(e);
    }
    if mid == 0 {
        // SAFETY: see above; this branch never returns.
        unsafe {
            libc::close(pipe[0]);
            libc::setsid();
            let pid = libc::fork();
            if pid == 0 {
                libc::close(pipe[1]);
                let fd = libc::open(devnull.as_ptr(), libc::O_RDWR);
                if fd >= 0 {
                    libc::dup2(fd, 0);
                    libc::dup2(fd, 1);
                    libc::dup2(fd, 2);
                    if fd > 2 {
                        libc::close(fd);
                    }
                }
                libc::execve(path.as_ptr(), ptrs.as_ptr(), environ);
                libc::_exit(127);
            }
            libc::write(
                pipe[1],
                &pid as *const libc::pid_t as *const c_void,
                std::mem::size_of::<libc::pid_t>(),
            );
            libc::_exit(0);
        }
    }
    // SAFETY: our fds; reading a pid the middle process wrote.
    unsafe {
        libc::close(pipe[1]);
        let mut pid: libc::pid_t = -1;
        let n = libc::read(
            pipe[0],
            &mut pid as *mut libc::pid_t as *mut c_void,
            std::mem::size_of::<libc::pid_t>(),
        );
        libc::close(pipe[0]);
        let mut st = 0;
        libc::waitpid(mid, &mut st, 0);
        if n as usize != std::mem::size_of::<libc::pid_t>() || pid <= 0 {
            return Err(io::Error::other("fork failed"));
        }
        Ok(pid)
    }
}

/// The resolved executable and the argv to exec it with.
fn detached_argv(argv: &[&str]) -> io::Result<(CString, Vec<CString>)> {
    let first = argv
        .first()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "empty argv"))?;
    let path = which(first)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("{first}: not found")))?;
    let path = CString::new(path.as_os_str().as_bytes())?;
    let cargs = argv
        .iter()
        .map(|a| CString::new(*a))
        .collect::<Result<Vec<_>, _>>()?;
    Ok((path, cargs))
}

/// Is `name` an executable on PATH (`command -v`)?
pub fn has_command(name: &str) -> bool {
    which(name).is_some()
}

/// `name` itself when it has a slash, else the first executable file named
/// `name` in a PATH directory.
pub fn which(name: &str) -> Option<PathBuf> {
    if name.is_empty() {
        return None;
    }
    if name.contains('/') {
        let p = Path::new(name);
        return is_executable(p).then(|| p.to_path_buf());
    }
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|d| d.join(name))
        .find(|p| is_executable(p))
}

fn is_executable(p: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(p) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    let Ok(c) = CString::new(p.as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY: valid C string.
    unsafe { libc::access(c.as_ptr(), libc::X_OK) == 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_procargs() {
        let mut b = 2i32.to_ne_bytes().to_vec();
        b.extend_from_slice(b"/usr/bin/caffeinate\0\0\0\0caffeinate\0-disu\0PATH=/bin\0");
        assert_eq!(parse_procargs(&b).as_deref(), Some("caffeinate -disu"));
        let mut short = 3i32.to_ne_bytes().to_vec();
        short.extend_from_slice(b"/x\0a\0b\0");
        assert_eq!(parse_procargs(&short), None);
    }

    #[test]
    fn finds_a_child_by_cmdline() {
        let mut child = std::process::Command::new("/bin/sleep")
            .arg("31.4159")
            .spawn()
            .unwrap();
        let pids = pids_with_cmdline("/bin/sleep 31.4159");
        let _ = child.kill();
        let _ = child.wait();
        assert_eq!(pids, [child.id() as i32]);
        assert!(pids_with_cmdline("no such command line at all").is_empty());
    }

    #[test]
    fn detached_argv_resolves_on_path() {
        let (path, args) = detached_argv(&["caffeinate", "-disu"]).unwrap();
        assert_eq!(path.to_str().unwrap(), "/usr/bin/caffeinate");
        assert_eq!(
            args,
            [
                CString::new("caffeinate").unwrap(),
                CString::new("-disu").unwrap()
            ]
        );
        assert!(detached_argv(&["no-such-tool-xyz"]).is_err());
        assert!(detached_argv(&[]).is_err());
    }

    #[test]
    fn finds_commands() {
        assert!(has_command("sh"));
        assert!(has_command("/bin/sh"));
        assert!(!has_command("no-such-tool-xyz"));
        assert!(!has_command(""));
    }
}
