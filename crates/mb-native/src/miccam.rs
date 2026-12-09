//! helpers/mic-cam/mic-cam.c in Rust: is a microphone or a camera in use
//! right now, and by which apps. Feeds the bar's privacy indicator: macOS
//! still draws its own orange / green dot with the native menu bar hidden,
//! but only as a few pixels in the screen corner, and it names no app without
//! the menu bar's Control Center.
//!
//! Microphone: CoreAudio's process objects (macOS 14.2+), per process,
//! through kAudioProcessPropertyIsRunningInput. The device-level "running
//! somewhere" flag is not enough: AirPods or EarPods are one device with input
//! AND output, so playing music would light the mic.
//! Camera: CoreMediaIO, kCMIODevicePropertyDeviceIsRunningSomewhere. Device
//! level only: no public API says which app has the camera.
//! Neither needs a TCC grant: both read metadata and never capture anything.
//!
//! App names: the outermost "X.app" in the path of the process's RESPONSIBLE
//! process, so a browser tab reads "Google Chrome" (not its helper) and Safari
//! "Safari" (not com.apple.WebKit.GPU). responsibility_get_pid_responsible_for_pid
//! is private, so it is looked up with dlsym and skipped if it ever goes away.
//!
//! [`watch`] is what the `mic-cam --watch` launchd agent did, now a part of
//! the bar daemon: listeners on the process list, on each process object's
//! input and on each camera, delivered on a private serial queue, idle in
//! between.

use std::ffi::{c_char, c_void, CString};
use std::sync::{Mutex, OnceLock};

use block2::RcBlock;

use crate::dispatch::Queue;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub mic: bool,
    pub cam: bool,
    /// Apps recording sound, by the outermost `X.app` of the responsible
    /// process's path, in mic-cam.c's order.
    pub apps: Vec<String>,
}

impl State {
    /// mic-cam.c's output: `mic 0|1`, `cam 0|1`, then `app <name>` lines.
    pub fn to_text(&self) -> String {
        let mut s = format!("mic {}\ncam {}\n", self.mic as u8, self.cam as u8);
        for a in &self.apps {
            s.push_str("app ");
            s.push_str(a);
            s.push('\n');
        }
        s
    }
}

#[repr(C)]
struct Address {
    selector: u32,
    scope: u32,
    element: u32,
}

const fn fourcc(s: &[u8; 4]) -> u32 {
    ((s[0] as u32) << 24) | ((s[1] as u32) << 16) | ((s[2] as u32) << 8) | s[3] as u32
}

const SYSTEM_OBJECT: u32 = 1; // kAudioObjectSystemObject, kCMIOObjectSystemObject
const SCOPE_GLOBAL: u32 = fourcc(b"glob");
const ELEMENT_MAIN: u32 = 0;
const PROCESSES: Address = Address {
    selector: fourcc(b"prs#"),
    scope: SCOPE_GLOBAL,
    element: ELEMENT_MAIN,
};
const RUNNING_INPUT: Address = Address {
    selector: fourcc(b"piri"),
    scope: SCOPE_GLOBAL,
    element: ELEMENT_MAIN,
};
const PID: Address = Address {
    selector: fourcc(b"ppid"),
    scope: SCOPE_GLOBAL,
    element: ELEMENT_MAIN,
};
const CAMERAS: Address = Address {
    selector: fourcc(b"dev#"),
    scope: SCOPE_GLOBAL,
    element: ELEMENT_MAIN,
};
const CAMERA_RUNNING: Address = Address {
    selector: fourcc(b"gone"),
    scope: fourcc(b"****"),
    element: 0xFFFF_FFFF,
};

type Listener = block2::Block<dyn Fn(u32, *const c_void)>;

#[link(name = "CoreAudio", kind = "framework")]
extern "C" {
    fn AudioObjectGetPropertyDataSize(
        id: u32,
        addr: *const Address,
        qsize: u32,
        qdata: *const c_void,
        size: *mut u32,
    ) -> i32;
    fn AudioObjectGetPropertyData(
        id: u32,
        addr: *const Address,
        qsize: u32,
        qdata: *const c_void,
        size: *mut u32,
        data: *mut c_void,
    ) -> i32;
    fn AudioObjectAddPropertyListenerBlock(
        id: u32,
        addr: *const Address,
        queue: *mut c_void,
        block: &Listener,
    ) -> i32;
}

#[link(name = "CoreMediaIO", kind = "framework")]
extern "C" {
    fn CMIOObjectGetPropertyDataSize(
        id: u32,
        addr: *const Address,
        qsize: u32,
        qdata: *const c_void,
        size: *mut u32,
    ) -> i32;
    fn CMIOObjectGetPropertyData(
        id: u32,
        addr: *const Address,
        qsize: u32,
        qdata: *const c_void,
        size: u32,
        used: *mut u32,
        data: *mut c_void,
    ) -> i32;
    fn CMIOObjectAddPropertyListenerBlock(
        id: u32,
        addr: *const Address,
        queue: *mut c_void,
        block: &Listener,
    ) -> i32;
}

/// The pid macOS holds responsible for `pid` (the app behind a helper), or
/// `pid` itself.
fn responsible(pid: libc::pid_t) -> libc::pid_t {
    type Fn = unsafe extern "C" fn(libc::pid_t) -> libc::pid_t;
    static FN: OnceLock<Option<Fn>> = OnceLock::new();
    let f = FN.get_or_init(|| {
        // SAFETY: dlsym in the default namespace for a C function of this signature.
        let p = unsafe {
            libc::dlsym(
                libc::RTLD_DEFAULT,
                c"responsibility_get_pid_responsible_for_pid".as_ptr(),
            )
        };
        // SAFETY: a non-null address of that function.
        (!p.is_null()).then(|| unsafe { std::mem::transmute::<*mut c_void, Fn>(p) })
    });
    // SAFETY: the private function takes and returns a pid.
    let r = f.map_or(-1, |f| unsafe { f(pid) });
    if r > 0 {
        r
    } else {
        pid
    }
}

fn pid_path(pid: libc::pid_t) -> Option<String> {
    let mut buf = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: buf is PROC_PIDPATHINFO_MAXSIZE bytes, as proc_pidpath requires.
    let n = unsafe { libc::proc_pidpath(pid, buf.as_mut_ptr().cast(), buf.len() as u32) };
    (n > 0).then(|| String::from_utf8_lossy(&buf[..n as usize]).into_owned())
}

/// Truncate to what mic-cam.c's 128-byte name buffer held, on a character
/// boundary.
fn clip(mut s: String) -> String {
    if s.len() > 127 {
        let mut end = 127;
        while !s.is_char_boundary(end) {
            end -= 1;
        }
        s.truncate(end);
    }
    s
}

fn app_name(pid: libc::pid_t) -> String {
    let Some(mut path) = pid_path(responsible(pid)).or_else(|| pid_path(pid)) else {
        return format!("pid {pid}");
    };
    // The first ".app/" is the outermost bundle.
    if let Some(i) = path.find(".app/") {
        path.truncate(i);
    }
    let base = path.rsplit_once('/').map_or(path.as_str(), |(_, b)| b);
    clip(base.to_string())
}

/// Where a scan registers listeners and keeps the ids that carry one.
struct Reg<'a> {
    watcher: &'static Watcher,
    seen: &'a mut Vec<u32>,
}

fn audio_ids() -> Option<Vec<u32>> {
    let mut size = 0u32;
    // SAFETY: size query on the system object, out-pointer to a local.
    if unsafe {
        AudioObjectGetPropertyDataSize(SYSTEM_OBJECT, &PROCESSES, 0, std::ptr::null(), &mut size)
    } != 0
    {
        return None;
    }
    let mut ids = vec![0u32; size as usize / 4];
    // SAFETY: ids holds `size` bytes of AudioObjectIDs.
    let err = unsafe {
        AudioObjectGetPropertyData(
            SYSTEM_OBJECT,
            &PROCESSES,
            0,
            std::ptr::null(),
            &mut size,
            ids.as_mut_ptr().cast(),
        )
    };
    if err != 0 {
        return None;
    }
    ids.truncate(size as usize / 4);
    Some(ids)
}

fn audio_u32(id: u32, addr: &Address) -> Option<u32> {
    let mut v = 0u32;
    let mut size = 4u32;
    // SAFETY: a 4-byte property read into a u32.
    let err = unsafe {
        AudioObjectGetPropertyData(
            id,
            addr,
            0,
            std::ptr::null(),
            &mut size,
            (&mut v as *mut u32).cast(),
        )
    };
    (err == 0).then_some(v)
}

/// Who is recording sound: names of the apps whose processes run input,
/// once each, in process-list order; ours excluded.
fn scan_mic(mut reg: Option<Reg>) -> Vec<String> {
    let Some(ids) = audio_ids() else {
        return Vec::new();
    };
    let me = std::process::id() as libc::pid_t;
    let mut apps: Vec<String> = Vec::new();
    for &id in &ids {
        if let Some(r) = reg.as_mut() {
            if !r.seen.contains(&id) && r.watcher.listen_audio(id, &RUNNING_INPUT) {
                r.seen.push(id);
            }
        }
        if audio_u32(id, &RUNNING_INPUT).unwrap_or(0) == 0 {
            continue;
        }
        let Some(pid) = audio_u32(id, &PID).map(|p| p as libc::pid_t) else {
            continue;
        };
        if pid == me {
            continue;
        }
        let name = app_name(pid);
        if !apps.contains(&name) && apps.len() < 16 {
            apps.push(name);
        }
    }
    // Process objects that are gone took their listeners with them.
    if let Some(r) = reg {
        r.seen.retain(|s| ids.contains(s));
    }
    apps
}

fn camera_ids() -> Option<Vec<u32>> {
    let mut size = 0u32;
    // SAFETY: size query on the system object, out-pointer to a local.
    if unsafe {
        CMIOObjectGetPropertyDataSize(SYSTEM_OBJECT, &CAMERAS, 0, std::ptr::null(), &mut size)
    } != 0
    {
        return None;
    }
    let mut ids = vec![0u32; size as usize / 4];
    let mut used = 0u32;
    // SAFETY: ids holds `size` bytes of CMIOObjectIDs.
    let err = unsafe {
        CMIOObjectGetPropertyData(
            SYSTEM_OBJECT,
            &CAMERAS,
            0,
            std::ptr::null(),
            size,
            &mut used,
            ids.as_mut_ptr().cast(),
        )
    };
    if err != 0 {
        return None;
    }
    ids.truncate(used as usize / 4);
    Some(ids)
}

/// Is any camera running somewhere? Every device is visited, so a watcher
/// gets a listener on each.
fn scan_cam(mut reg: Option<Reg>) -> bool {
    let Some(ids) = camera_ids() else {
        return false;
    };
    let mut any = false;
    for &id in &ids {
        if let Some(r) = reg.as_mut() {
            if !r.seen.contains(&id) && r.watcher.listen_cam(id, &CAMERA_RUNNING) {
                r.seen.push(id);
            }
        }
        let mut on = 0u32;
        let mut used = 0u32;
        // SAFETY: a 4-byte property read into a u32.
        let err = unsafe {
            CMIOObjectGetPropertyData(
                id,
                &CAMERA_RUNNING,
                0,
                std::ptr::null(),
                4,
                &mut used,
                (&mut on as *mut u32).cast(),
            )
        };
        if err == 0 && on != 0 {
            any = true;
        }
    }
    if let Some(r) = reg {
        r.seen.retain(|s| ids.contains(s));
    }
    any
}

/// Read the state once.
pub fn state() -> State {
    let apps = scan_mic(None);
    State {
        mic: !apps.is_empty(),
        cam: scan_cam(None),
        apps,
    }
}

/// How many rescans every watcher in this process has made, the first one
/// included. A watcher whose listeners fire rescans on any audio client or
/// camera coming and going, also when the state stays the same: this is how
/// the daemon (or a test) can tell it is alive without provoking a change.
#[doc(hidden)]
pub fn watch_rescans() -> u64 {
    RESCANS.load(std::sync::atomic::Ordering::Relaxed)
}

static RESCANS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

struct Inner {
    audio_seen: Vec<u32>,
    cam_seen: Vec<u32>,
    pending: bool,
    last: Option<State>,
    on_change: Box<dyn FnMut(&State) + Send>,
}

struct Watcher {
    queue: Queue,
    inner: Mutex<Inner>,
}

impl Watcher {
    fn block(&'static self) -> RcBlock<dyn Fn(u32, *const c_void)> {
        RcBlock::new(move |_n: u32, _addrs: *const c_void| self.notify())
    }

    fn listen_audio(&'static self, id: u32, addr: &Address) -> bool {
        let b = self.block();
        // SAFETY: the framework copies the block; the queue lives forever.
        unsafe { AudioObjectAddPropertyListenerBlock(id, addr, self.queue.0, &b) == 0 }
    }

    fn listen_cam(&'static self, id: u32, addr: &Address) -> bool {
        let b = self.block();
        // SAFETY: the framework copies the block; the queue lives forever.
        unsafe { CMIOObjectAddPropertyListenerBlock(id, addr, self.queue.0, &b) == 0 }
    }

    /// A process starting to record fires several notifications in a row
    /// (it registers, then starts input): coalesce them into one rescan
    /// 150 ms later.
    fn notify(&'static self) {
        {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if inner.pending {
                return;
            }
            inner.pending = true;
        }
        self.queue
            .after_ms(150, self as *const Watcher as *mut c_void, fire);
    }

    /// Rescan (registering listeners on new objects) and report a change.
    fn update(&'static self) {
        RESCANS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let inner = &mut *inner;
        let apps = scan_mic(Some(Reg {
            watcher: self,
            seen: &mut inner.audio_seen,
        }));
        let cam = scan_cam(Some(Reg {
            watcher: self,
            seen: &mut inner.cam_seen,
        }));
        let now = State {
            mic: !apps.is_empty(),
            cam,
            apps,
        };
        if inner.last.as_ref() == Some(&now) {
            return;
        }
        (inner.on_change)(&now);
        inner.last = Some(now);
    }
}

extern "C" fn fire(ctx: *mut c_void) {
    // SAFETY: ctx is the leaked &'static Watcher passed to after_ms.
    let w: &'static Watcher = unsafe { &*(ctx as *const Watcher) };
    w.inner.lock().unwrap_or_else(|e| e.into_inner()).pending = false;
    w.update();
}

extern "C" fn first_update(ctx: *mut c_void) {
    // SAFETY: ctx is the leaked &'static Watcher passed to sync.
    let w: &'static Watcher = unsafe { &*(ctx as *const Watcher) };
    w.update();
}

/// Watch for changes on a background queue (CoreAudio / CoreMediaIO
/// listeners, event-driven, idle in between): `on_change` runs once at start
/// and again whenever the state differs from the last one reported, always on
/// that queue, never two at a time. Returns once the first call is done; the
/// watcher lives as long as the process.
pub fn watch<F: FnMut(&State) + Send + 'static>(on_change: F) -> std::io::Result<()> {
    let queue = Queue::serial(c"com.github.oauramos.minbar.mic-cam");
    if queue.0.is_null() {
        return Err(std::io::Error::other("dispatch_queue_create failed"));
    }
    let w: &'static Watcher = Box::leak(Box::new(Watcher {
        queue,
        inner: Mutex::new(Inner {
            audio_seen: Vec::new(),
            cam_seen: Vec::new(),
            pending: false,
            last: None,
            on_change: Box::new(on_change),
        }),
    }));
    w.listen_audio(SYSTEM_OBJECT, &PROCESSES);
    w.listen_cam(SYSTEM_OBJECT, &CAMERAS);
    queue.sync(w as *const Watcher as *mut c_void, first_update);
    Ok(())
}

const USAGE: &str = "usage: mic-cam                  print mic/cam state\n       mic-cam --watch CMD...   run CMD whenever it changes\n";

/// Start CMD fire-and-forget (posix_spawnp, our environment); SIGCHLD is
/// ignored, so the kernel reaps it.
fn spawn(cmd: &[CString]) {
    let mut argv: Vec<*mut c_char> = cmd.iter().map(|c| c.as_ptr() as *mut c_char).collect();
    argv.push(std::ptr::null_mut());
    extern "C" {
        static environ: *const *mut c_char;
    }
    let mut pid: libc::pid_t = 0;
    // SAFETY: argv is a NULL-terminated array of C strings that outlive the
    // call; environ is the process environment.
    let err = unsafe {
        libc::posix_spawnp(
            &mut pid,
            argv[0],
            std::ptr::null(),
            std::ptr::null(),
            argv.as_ptr(),
            environ,
        )
    };
    if err != 0 {
        // perror's format: strerror's text alone. posix_spawnp returns the
        // error instead of setting errno, so it is printed from that.
        // SAFETY: strerror returns a static, NUL-terminated message.
        let msg = unsafe { std::ffi::CStr::from_ptr(libc::strerror(err)) };
        eprintln!("{}: {}", cmd[0].to_string_lossy(), msg.to_string_lossy());
    }
}

/// The `mic-cam` executable: `mic-cam` prints the state; `mic-cam --watch
/// CMD [ARG…]` runs CMD at start and on every change, forever (the launchd
/// agent the shell bar used: `--watch sketchybar --trigger mic_cam_change`).
/// `args` is the whole argv, argv\[0\] included.
pub fn cli(args: &[String]) -> i32 {
    if args.len() <= 1 {
        print!("{}", state().to_text());
        return 0;
    }
    if args.len() < 3 || args[1] != "--watch" {
        eprint!("{USAGE}");
        return 64;
    }
    let Ok(cmd) = args[2..]
        .iter()
        .map(|a| CString::new(a.as_str()))
        .collect::<Result<Vec<_>, _>>()
    else {
        eprint!("{USAGE}");
        return 64;
    };
    // SAFETY: setting a signal disposition; CMD is fire-and-forget.
    unsafe { libc::signal(libc::SIGCHLD, libc::SIG_IGN) };
    if let Err(e) = watch(move |_| spawn(&cmd)) {
        eprintln!("mic-cam: {e}");
        return 1;
    }
    crate::dispatch::main()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_matches_c() {
        let s = State {
            mic: true,
            cam: false,
            apps: vec!["Zoom".into(), "Google Chrome".into()],
        };
        assert_eq!(s.to_text(), "mic 1\ncam 0\napp Zoom\napp Google Chrome\n");
        assert_eq!(State::default().to_text(), "mic 0\ncam 0\n");
    }

    #[test]
    fn names_the_outermost_bundle() {
        assert_eq!(fourcc(b"prs#"), 0x7072_7323);
        let long = "é".repeat(100);
        assert_eq!(clip(long).len(), 126);
    }

    #[test]
    fn reads_state() {
        // Read-only: whatever the machine is doing, it must not fail.
        let s = state();
        assert_eq!(s.mic, !s.apps.is_empty());
    }

    #[test]
    fn usage_exit_code() {
        assert_eq!(cli(&["mic-cam".into(), "--watch".into()]), 64);
        assert_eq!(cli(&["mic-cam".into(), "-x".into(), "y".into()]), 64);
    }
}
