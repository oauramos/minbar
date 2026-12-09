//! The two private WindowServer calls the bar needs, looked up at run time
//! (a macOS without them loses the blur, nothing else): the background blur
//! SketchyBar puts behind its windows and the menu bar's autohide state.

use std::ffi::{c_int, c_void, CStr};
use std::sync::OnceLock;

struct Sky {
    main_connection_id: Option<unsafe extern "C" fn() -> c_int>,
    set_blur: Option<unsafe extern "C" fn(c_int, u32, u32) -> i32>,
    autohide: Option<unsafe extern "C" fn(c_int, *mut c_int) -> i32>,
}

const PATH: &CStr = c"/System/Library/PrivateFrameworks/SkyLight.framework/SkyLight";

fn sym(h: *mut c_void, name: &CStr) -> *mut c_void {
    if h.is_null() {
        return std::ptr::null_mut();
    }
    // SAFETY: a dlopen handle and a C string.
    unsafe { libc::dlsym(h, name.as_ptr()) }
}

fn sky() -> &'static Sky {
    static S: OnceLock<Sky> = OnceLock::new();
    S.get_or_init(|| {
        // SAFETY: dlopen of a system framework; the handle is kept forever.
        let h = unsafe { libc::dlopen(PATH.as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL) };
        macro_rules! load {
            ($n:literal) => {{
                let p = sym(h, $n);
                // SAFETY: the symbol's C signature is the field's (as
                // SketchyBar declares it); NULL becomes None.
                (!p.is_null()).then(|| unsafe { std::mem::transmute::<*mut c_void, _>(p) })
            }};
        }
        Sky {
            main_connection_id: load!(c"SLSMainConnectionID"),
            set_blur: load!(c"SLSSetWindowBackgroundBlurRadius"),
            autohide: load!(c"SLSGetMenuBarAutohideEnabled"),
        }
    })
}

fn cid() -> Option<c_int> {
    // SAFETY: no arguments; returns this process's connection.
    sky().main_connection_id.map(|f| unsafe { f() })
}

/// Blur what is behind a window (0 removes it).
pub fn set_blur(wid: u32, radius: u32) {
    if let (Some(c), Some(f)) = (cid(), sky().set_blur) {
        // SAFETY: our connection and one of our windows.
        unsafe { f(c, wid, radius) };
    }
}

/// Does the macOS menu bar hide itself (so the bar can take its place)?
pub fn menu_bar_autohides() -> bool {
    let (Some(c), Some(f)) = (cid(), sky().autohide) else {
        return false;
    };
    let mut status: c_int = 0;
    // SAFETY: our connection and an out-pointer.
    unsafe { f(c, &mut status) };
    status != 0
}
