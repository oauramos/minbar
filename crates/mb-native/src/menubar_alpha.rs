//! helpers/menubar-alpha/menubar-alpha.m in Rust: keep the native macOS menu
//! bar at a fixed alpha for as long as this process lives. Same SkyLight call
//! yabai's `menubar_opacity` makes (SLSSetMenuBarInsetAndAlpha); no scripting
//! addition and no SIP change needed.
//!
//! The setting is scoped to the calling WindowServer connection and reverts
//! the moment that connection closes, so this must run as a daemon (launchd
//! KeepAlive), not as a one-shot. At alpha 0 the menu bar also stops
//! hit-testing, so it never slides in on hover — the permanent hide macOS
//! itself won't offer (_HIHideMenuBar only auto-hides).
//!
//! Like yabai, the bar is restored to 1.0 while a native-fullscreen space is
//! active on the menu-bar display (macOS does this on its own on entering
//! fullscreen; fullscreen apps rely on the hover reveal to reach their menus)
//! and hidden again on leaving it.
//!
//! AppKit is opened here, at run time, not linked: the other entry points of
//! the one `minbar` executable (the Claude Code hook above all) then start
//! without loading it.
//!
//! Usage: menubar-alpha [-v] [alpha]   (default 0.0; -v logs each change)

use std::ffi::{c_int, c_void, CStr, CString};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering};

use block2::RcBlock;
use objc2::msg_send;
use objc2::runtime::{AnyClass, AnyObject};

use crate::sky;

static CID: AtomicI32 = AtomicI32::new(0);
static ALPHA: AtomicU32 = AtomicU32::new(0);
static VERBOSE: AtomicBool = AtomicBool::new(false);

fn apply(why: &str) {
    let s = sky::get();
    let cid = CID.load(Ordering::Relaxed);
    let a = if s.menubar_display_is_fullscreen(cid) {
        1.0
    } else {
        f32::from_bits(ALPHA.load(Ordering::Relaxed))
    };
    let err = s.set_alpha(cid, a).unwrap_or(-1);
    if VERBOSE.load(Ordering::Relaxed) || err != 0 {
        eprintln!("menubar-alpha: {why} -> alpha {a:.2} (err {err})");
    }
}

/// Closing the connection restores the bar anyway; do it explicitly so a
/// `launchctl stop` leaves no window where the bar is hidden with nobody
/// owning it.
extern "C" fn restore_and_exit(_sig: c_int) {
    if let Some(f) = sky::get().set_menu_bar_inset_and_alpha {
        // SAFETY: the table is initialised before the handler is installed;
        // one SkyLight call and _exit, as menubar-alpha.m's handler.
        unsafe { f(CID.load(Ordering::Relaxed), 0.0, 1.0, 1.0) };
    }
    // SAFETY: async-signal-safe exit.
    unsafe { libc::_exit(0) }
}

/// strtof(3): the leading float of `s`, 0.0 when there is none (as the .m
/// parses its argument).
fn strtof(s: &str) -> f32 {
    let Ok(c) = CString::new(s) else { return 0.0 };
    // SAFETY: a valid C string; the end pointer is not needed.
    unsafe { libc::strtof(c.as_ptr(), std::ptr::null_mut()) }
}

/// The NSString behind an AppKit `extern NSString *const` symbol.
fn appkit_string(handle: *mut c_void, name: &CStr) -> Option<*mut AnyObject> {
    // SAFETY: handle is AppKit's; the symbol is the address of an NSString pointer.
    let p = unsafe { libc::dlsym(handle, name.as_ptr()) } as *const *mut AnyObject;
    if p.is_null() {
        return None;
    }
    // SAFETY: p points at the constant's storage, set when AppKit loaded.
    let s = unsafe { *p };
    (!s.is_null()).then_some(s)
}

/// Load AppKit, call `handler(why)` on a space change and on wake, and
/// register as a (Prohibited) application; returns NSApplication's class for
/// the caller to run. Must be called on the main thread.
fn observe(handler: fn(&str)) -> Result<&'static AnyClass, &'static str> {
    // SAFETY: dlopen of a system framework; the handle is never closed.
    let appkit = unsafe {
        libc::dlopen(
            c"/System/Library/Frameworks/AppKit.framework/AppKit".as_ptr(),
            libc::RTLD_LAZY | libc::RTLD_GLOBAL,
        )
    };
    let (Some(app_cls), Some(ws_cls)) = (
        AnyClass::get(c"NSApplication"),
        AnyClass::get(c"NSWorkspace"),
    ) else {
        return Err("AppKit did not load");
    };
    objc2::rc::autoreleasepool(|_| {
        // SAFETY: plain AppKit messages on the main thread, with the
        // signatures AppKit declares; the observer blocks are copied by the
        // notification center, and its tokens are kept alive by it.
        unsafe {
            let ws: *mut AnyObject = msg_send![ws_cls, sharedWorkspace];
            let nc: *mut AnyObject = msg_send![ws, notificationCenter];
            for (name, why) in [
                (
                    c"NSWorkspaceActiveSpaceDidChangeNotification",
                    "space changed",
                ),
                (c"NSWorkspaceDidWakeNotification", "woke"),
                (c"NSWorkspaceScreensDidWakeNotification", "screens woke"),
            ] {
                let Some(name) = appkit_string(appkit, name) else {
                    continue;
                };
                let block = RcBlock::new(move |_n: *mut AnyObject| handler(why));
                let nil: *mut AnyObject = std::ptr::null_mut();
                let _token: *mut AnyObject = msg_send![nc, addObserverForName: name, object: nil, queue: nil, usingBlock: &*block];
            }
            // NSWorkspace only delivers space/wake notifications to processes
            // registered with the window server as an application, so spin up
            // NSApplication — Prohibited policy keeps it out of the Dock and
            // the Cmd-Tab switcher.
            let app: *mut AnyObject = msg_send![app_cls, sharedApplication];
            let _: bool = msg_send![app, setActivationPolicy: 2isize];
        }
    });
    Ok(app_cls)
}

/// Everything [`cli`] sets up but SkyLight and the run loop: loads AppKit,
/// registers the observers with a no-op handler, registers as an
/// application. A debug build checks every message's selector and type
/// encoding, so this proves the Objective-C side without touching the menu
/// bar (the real agent may be running). Main thread only.
#[doc(hidden)]
pub fn selfcheck() -> Result<(), &'static str> {
    observe(|_| {}).map(|_| ())
}

/// The `menubar-alpha` executable (a launchd agent): keeps the native menu
/// bar invisible as menubar-alpha.m does. Runs forever. `args` is the whole
/// argv, argv\[0\] included.
pub fn cli(args: &[String]) -> i32 {
    let argv0 = args.first().map(String::as_str).unwrap_or("menubar-alpha");
    let mut alpha = 0.0f32;
    for a in args.iter().skip(1) {
        if a == "-v" {
            VERBOSE.store(true, Ordering::Relaxed);
            continue;
        }
        alpha = strtof(a);
        // Two comparisons, as the .m makes them: a NaN passes both, where
        // a range check would reject it.
        #[allow(clippy::manual_range_contains)]
        if alpha < 0.0 || alpha > 1.0 {
            eprintln!("usage: {argv0} [-v] [alpha 0.0-1.0]");
            return 2;
        }
    }
    ALPHA.store(alpha.to_bits(), Ordering::Relaxed);

    let s = sky::get();
    let (Some(cid), Some(_)) = (s.cid(), s.set_menu_bar_inset_and_alpha) else {
        eprintln!("menubar-alpha: SkyLight's menu bar calls are missing on this macOS");
        return 1;
    };
    CID.store(cid, Ordering::Relaxed);
    // SAFETY: installing handlers that only make one SkyLight call and _exit.
    unsafe {
        libc::signal(
            libc::SIGTERM,
            restore_and_exit as *const () as libc::sighandler_t,
        );
        libc::signal(
            libc::SIGINT,
            restore_and_exit as *const () as libc::sighandler_t,
        );
    }
    apply("start");

    let app_cls = match observe(apply) {
        Ok(cls) => cls,
        Err(e) => {
            eprintln!("menubar-alpha: {e}");
            return 1;
        }
    };
    // SAFETY: the shared application, on the main thread; run never returns
    // while the app lives.
    unsafe {
        let app: *mut AnyObject = msg_send![app_cls, sharedApplication];
        let _: () = msg_send![app, run];
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_like_strtof() {
        assert_eq!(strtof("0.5"), 0.5);
        assert_eq!(strtof("abc"), 0.0);
        assert_eq!(strtof("1"), 1.0);
    }

    #[test]
    fn rejects_out_of_range() {
        assert_eq!(cli(&["menubar-alpha".into(), "1.5".into()]), 2);
        assert_eq!(cli(&["menubar-alpha".into(), "-0.1".into()]), 2);
    }
}
