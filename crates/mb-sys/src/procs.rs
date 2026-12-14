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
    argv_of(pid, buf).map(|a| a.join(" "))
}

/// `pid`'s arguments (our own processes only, as for pgrep).
pub fn argv(pid: i32) -> Option<Vec<String>> {
    argv_of(pid, &mut vec![0u8; argmax()])
}

fn argv_of(pid: i32, buf: &mut [u8]) -> Option<Vec<String>> {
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
    parse_argv(&buf[..len])
}

#[cfg(test)]
fn parse_procargs(b: &[u8]) -> Option<String> {
    parse_argv(b).map(|a| a.join(" "))
}

fn parse_argv(b: &[u8]) -> Option<Vec<String>> {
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
    Some(args)
}

/// `struct vnode_fdinfowithpath` (sys/proc_info.h), which libc leaves out:
/// proc_fileinfo (24 bytes), then vnode_info (vinfo_stat, 136 bytes; vi_type,
/// vi_pad, fsid_t), then the path, MAXPATHLEN bytes.
const PROC_PIDFDVNODEPATHINFO: libc::c_int = 2;
const VNODE_FDINFOWITHPATH_SIZE: usize = 1200;
/// Where vinfo_stat's vst_mode and the path sit in it.
const VST_MODE_AT: usize = 24 + 4;
const VIP_PATH_AT: usize = 24 + 152;

/// The regular files `pid` holds open, in descriptor order, at most `limit`
/// of them (a VM's disks are among its first descriptors; the files it
/// shares with its guest can run into the thousands). Our own processes only.
pub fn open_files(pid: i32, limit: usize) -> Vec<PathBuf> {
    let fd_size = std::mem::size_of::<libc::proc_fdinfo>();
    // SAFETY: a null buffer asks for the size needed.
    let n = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDLISTFDS, 0, std::ptr::null_mut(), 0) };
    if n <= 0 {
        return Vec::new();
    }
    // Room for a few more opened since.
    let cap = n as usize / fd_size + 16;
    let mut fds: Vec<libc::proc_fdinfo> = vec![
        libc::proc_fdinfo {
            proc_fd: 0,
            proc_fdtype: 0
        };
        cap
    ];
    // SAFETY: fds holds cap entries, and that many bytes are passed.
    let n = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDLISTFDS,
            0,
            fds.as_mut_ptr().cast(),
            (cap * fd_size) as libc::c_int,
        )
    };
    if n <= 0 {
        return Vec::new();
    }
    fds.truncate(n as usize / fd_size);
    let mut out = Vec::new();
    let mut buf = vec![0u8; VNODE_FDINFOWITHPATH_SIZE];
    for fd in fds {
        if out.len() >= limit {
            break;
        }
        if fd.proc_fdtype != libc::PROX_FDTYPE_VNODE as u32 {
            continue;
        }
        // SAFETY: buf is as large as the flavor's struct.
        let got = unsafe {
            libc::proc_pidfdinfo(
                pid,
                fd.proc_fd,
                PROC_PIDFDVNODEPATHINFO,
                buf.as_mut_ptr().cast(),
                VNODE_FDINFOWITHPATH_SIZE as libc::c_int,
            )
        };
        if got as usize != VNODE_FDINFOWITHPATH_SIZE {
            continue;
        }
        let mode = u16::from_ne_bytes([buf[VST_MODE_AT], buf[VST_MODE_AT + 1]]);
        if mode & libc::S_IFMT != libc::S_IFREG {
            continue;
        }
        let path = &buf[VIP_PATH_AT..];
        let end = path.iter().position(|&c| c == 0).unwrap_or(path.len());
        if end > 0 {
            out.push(PathBuf::from(
                String::from_utf8_lossy(&path[..end]).into_owned(),
            ));
        }
    }
    out
}

/// When `pid` started, Unix seconds.
pub fn start_time(pid: i32) -> Option<u64> {
    // SAFETY: proc_bsdinfo is plain data; zeroed is a valid value.
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    // SAFETY: info is as large as the size passed.
    let n = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDTBSDINFO,
            0,
            (&mut info as *mut libc::proc_bsdinfo).cast(),
            size,
        )
    };
    (n == size && info.pbi_start_tvsec > 0).then_some(info.pbi_start_tvsec)
}

/// The memory `pid` costs the machine (its physical footprint, what Activity
/// Monitor's Memory column shows), bytes.
pub fn footprint(pid: i32) -> Option<u64> {
    // SAFETY: rusage_info_v4 is plain data; zeroed is a valid value.
    let mut ri: libc::rusage_info_v4 = unsafe { std::mem::zeroed() };
    // SAFETY: the flavor's struct, by pointer.
    let rc = unsafe {
        libc::proc_pid_rusage(
            pid,
            libc::RUSAGE_INFO_V4,
            (&mut ri as *mut libc::rusage_info_v4).cast(),
        )
    };
    (rc == 0).then_some(ri.ri_phys_footprint)
}

/// The parent of `pid`.
pub fn ppid(pid: i32) -> Option<i32> {
    // SAFETY: proc_bsdinfo is plain data; zeroed is a valid value.
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    // SAFETY: info is as large as the size passed.
    let n = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDTBSDINFO,
            0,
            (&mut info as *mut libc::proc_bsdinfo).cast(),
            size,
        )
    };
    (n == size).then_some(info.pbi_ppid as i32)
}

/// The folder `pid` works in (our own processes only).
pub fn cwd(pid: i32) -> Option<PathBuf> {
    // SAFETY: proc_vnodepathinfo is plain data; zeroed is a valid value.
    let mut info: libc::proc_vnodepathinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_vnodepathinfo>() as libc::c_int;
    // SAFETY: info is as large as the size passed.
    let n = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDVNODEPATHINFO,
            0,
            (&mut info as *mut libc::proc_vnodepathinfo).cast(),
            size,
        )
    };
    if n != size {
        return None;
    }
    // libc lays MAXPATHLEN out as 32 arrays of 32.
    let bytes: Vec<u8> = info
        .pvi_cdir
        .vip_path
        .iter()
        .flatten()
        .take_while(|&&c| c != 0)
        .map(|&c| c as u8)
        .collect();
    (!bytes.is_empty()).then(|| PathBuf::from(String::from_utf8_lossy(&bytes).into_owned()))
}

/// `pid` and every process under it, parents first.
pub fn tree(pid: i32) -> Vec<i32> {
    let mut children: std::collections::HashMap<i32, Vec<i32>> = std::collections::HashMap::new();
    for p in all_pids() {
        if let Some(pp) = ppid(p) {
            children.entry(pp).or_default().push(p);
        }
    }
    let mut out = vec![pid];
    let mut i = 0;
    while i < out.len() {
        let parent = out[i];
        if let Some(kids) = children.get(&parent) {
            out.extend(kids.iter().copied().filter(|&k| k != parent));
        }
        i += 1;
    }
    out
}

/// Is `pid` alive (a zombie counts as gone)?
pub fn alive(pid: i32) -> bool {
    if pid <= 0 {
        return false;
    }
    // SAFETY: signal 0 only checks the pid.
    if unsafe { libc::kill(pid, 0) } != 0 {
        return false;
    }
    // SAFETY: proc_bsdinfo is plain data; zeroed is a valid value.
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    // SAFETY: info is as large as the size passed.
    let n = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDTBSDINFO,
            0,
            (&mut info as *mut libc::proc_bsdinfo).cast(),
            size,
        )
    };
    n != size || info.pbi_status != libc::SZOMB
}

/// SIGTERM `pid`, then SIGKILL if it is still there after `grace`. Only
/// that pid; true when it is gone.
pub fn terminate(pid: i32, grace: std::time::Duration) -> bool {
    if pid <= 1 {
        return false;
    }
    // SAFETY: kill(2) on the one pid given.
    unsafe { libc::kill(pid, libc::SIGTERM) };
    let until = std::time::Instant::now() + grace;
    while alive(pid) && std::time::Instant::now() < until {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    if alive(pid) {
        // SAFETY: as above.
        unsafe { libc::kill(pid, libc::SIGKILL) };
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    !alive(pid)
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
    fn finds_its_own_open_file() {
        let path = std::env::temp_dir().join(format!("mb-sys-open-{}", std::process::id()));
        let file = std::fs::File::create(&path).unwrap();
        // The kernel names it without links (/tmp is /private/tmp).
        let want = path.canonicalize().unwrap();
        let me = std::process::id() as i32;
        let found = open_files(me, 4096);
        drop(file);
        let _ = std::fs::remove_file(&path);
        assert!(found.contains(&want), "{} not in {found:?}", want.display());
        assert!(open_files(me, 0).is_empty());
        assert!(start_time(me).is_some_and(|t| t > 1_600_000_000));
        assert!(footprint(me).is_some_and(|b| b > 0));
        assert!(argv(me).is_some_and(|a| !a.is_empty()));
    }

    #[test]
    fn parents_folders_and_trees() {
        let me = std::process::id() as i32;
        let mut child = std::process::Command::new("/bin/sleep")
            .arg("30")
            .current_dir("/")
            .spawn()
            .unwrap();
        let pid = child.id() as i32;
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert_eq!(ppid(pid), Some(me));
        assert_eq!(cwd(pid), Some(PathBuf::from("/")));
        let t = tree(me);
        assert_eq!(t[0], me);
        assert!(t.contains(&pid));
        let _ = child.kill();
        let _ = child.wait();
        assert_eq!(ppid(pid), None);
    }

    #[test]
    fn terminates_a_child() {
        let mut child = std::process::Command::new("/bin/sleep")
            .arg("30")
            .spawn()
            .unwrap();
        let pid = child.id() as i32;
        assert!(alive(pid));
        // The child stays a zombie until waited for: reap it on a thread.
        let reaper = std::thread::spawn(move || child.wait());
        assert!(terminate(pid, std::time::Duration::from_secs(2)));
        let _ = reaper.join();
        assert!(!alive(pid));
        assert!(!terminate(1, std::time::Duration::ZERO));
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
