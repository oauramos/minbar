//! SkyLight, the private WindowServer framework, looked up at run time: the
//! build links only public frameworks, and a macOS that drops a symbol
//! degrades the feature that needs it instead of failing to launch.

use std::ffi::{c_char, c_int, c_void, CStr};
use std::sync::OnceLock;

use core_foundation_sys::string::CFStringRef;

/// Carbon's ProcessSerialNumber.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Psn {
    pub high: u32,
    pub low: u32,
}

#[allow(clippy::type_complexity)]
pub struct Sky {
    pub main_connection_id: Option<unsafe extern "C" fn() -> c_int>,
    pub set_menu_bar_inset_and_alpha: Option<unsafe extern "C" fn(c_int, f64, f64, f32) -> i32>,
    pub set_menu_bar_visibility_override_on_display:
        Option<unsafe extern "C" fn(c_int, c_int, bool)>,
    pub get_front_process: Option<unsafe extern "C" fn(*mut Psn) -> i32>,
    pub get_connection_id_for_psn: Option<unsafe extern "C" fn(c_int, *mut Psn, *mut c_int) -> i32>,
    pub connection_get_pid: Option<unsafe extern "C" fn(c_int, *mut libc::pid_t) -> i32>,
    pub copy_active_menu_bar_display_identifier: Option<unsafe extern "C" fn(c_int) -> CFStringRef>,
    pub managed_display_get_current_space: Option<unsafe extern "C" fn(c_int, CFStringRef) -> u64>,
    pub space_get_type: Option<unsafe extern "C" fn(c_int, u64) -> c_int>,
}

const PATH: &CStr = c"/System/Library/PrivateFrameworks/SkyLight.framework/SkyLight";

fn sym(handle: *mut c_void, name: &CStr) -> *mut c_void {
    if handle.is_null() {
        return std::ptr::null_mut();
    }
    // SAFETY: handle came from dlopen and name is a valid C string.
    unsafe { libc::dlsym(handle, name.as_ptr() as *const c_char) }
}

macro_rules! load {
    ($h:expr, $name:literal) => {{
        let p = sym($h, $name);
        // SAFETY: p is the address of the named SkyLight function, whose C
        // signature is the one the field declares (yabai and menus.c call it
        // with the same one); NULL becomes None.
        (!p.is_null()).then(|| unsafe { std::mem::transmute::<*mut c_void, _>(p) })
    }};
}

/// The process-wide table, loaded once. Read-only afterwards.
pub fn get() -> &'static Sky {
    static SKY: OnceLock<Sky> = OnceLock::new();
    SKY.get_or_init(|| {
        // SAFETY: dlopen of a system framework path; the handle is never closed.
        let h = unsafe { libc::dlopen(PATH.as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL) };
        Sky {
            main_connection_id: load!(h, c"SLSMainConnectionID"),
            set_menu_bar_inset_and_alpha: load!(h, c"SLSSetMenuBarInsetAndAlpha"),
            set_menu_bar_visibility_override_on_display: load!(
                h,
                c"SLSSetMenuBarVisibilityOverrideOnDisplay"
            ),
            get_front_process: load!(h, c"_SLPSGetFrontProcess"),
            get_connection_id_for_psn: load!(h, c"SLSGetConnectionIDForPSN"),
            connection_get_pid: load!(h, c"SLSConnectionGetPID"),
            copy_active_menu_bar_display_identifier: load!(
                h,
                c"SLSCopyActiveMenuBarDisplayIdentifier"
            ),
            managed_display_get_current_space: load!(h, c"SLSManagedDisplayGetCurrentSpace"),
            space_get_type: load!(h, c"SLSSpaceGetType"),
        }
    })
}

impl Sky {
    /// This process's WindowServer connection (created on first use).
    pub fn cid(&self) -> Option<c_int> {
        // SAFETY: no arguments; returns the connection id.
        self.main_connection_id.map(|f| unsafe { f() })
    }

    /// SLSSetMenuBarInsetAndAlpha(cid, 0, 1, alpha), the call menus.c and
    /// yabai make. Returns its CGError, or None without the symbol.
    pub fn set_alpha(&self, cid: c_int, alpha: f32) -> Option<i32> {
        // SAFETY: plain values; cid is this process's connection.
        self.set_menu_bar_inset_and_alpha
            .map(|f| unsafe { f(cid, 0.0, 1.0, alpha) })
    }

    pub fn set_override(&self, cid: c_int, on: bool) {
        if let Some(f) = self.set_menu_bar_visibility_override_on_display {
            // SAFETY: plain values; display 0 is the one menus.c passes.
            unsafe { f(cid, 0, on) }
        }
    }

    /// The frontmost process's pid, as menus.c finds it (front PSN, its
    /// connection, the connection's pid). None when a call is missing or
    /// the WindowServer answers nothing usable.
    pub fn front_pid(&self) -> Option<libc::pid_t> {
        let (front, conn_for_psn, conn_pid) = (
            self.get_front_process?,
            self.get_connection_id_for_psn?,
            self.connection_get_pid?,
        );
        let cid = self.cid()?;
        let mut psn = Psn::default();
        let mut target: c_int = 0;
        let mut pid: libc::pid_t = 0;
        // SAFETY: out-pointers to locals, initialised so a failing call
        // leaves 0 instead of the garbage menus.c could pass on.
        unsafe {
            front(&mut psn);
            conn_for_psn(cid, &mut psn, &mut target);
            if target == 0 {
                return None;
            }
            conn_pid(target, &mut pid);
        }
        (pid > 0).then_some(pid)
    }

    /// Is the active menu-bar display showing a native-fullscreen space
    /// (space type 4, yabai's space_is_fullscreen)?
    pub fn menubar_display_is_fullscreen(&self, cid: c_int) -> bool {
        let (Some(copy_uuid), Some(current), Some(kind)) = (
            self.copy_active_menu_bar_display_identifier,
            self.managed_display_get_current_space,
            self.space_get_type,
        ) else {
            return false;
        };
        // SAFETY: the identifier is a +1 CFString (Copy rule) released right
        // after use; the space id is a plain integer.
        unsafe {
            let uuid = copy_uuid(cid);
            if uuid.is_null() {
                return false;
            }
            let sid = current(cid, uuid);
            core_foundation_sys::base::CFRelease(uuid as _);
            kind(cid, sid) == 4
        }
    }
}

#[cfg(test)]
mod tests {
    /// Every symbol MinBar uses is still exported (only looked up, none called).
    #[test]
    fn symbols_resolve() {
        let s = super::get();
        assert!(s.main_connection_id.is_some());
        assert!(s.set_menu_bar_inset_and_alpha.is_some());
        assert!(s.set_menu_bar_visibility_override_on_display.is_some());
        assert!(s.get_front_process.is_some());
        assert!(s.get_connection_id_for_psn.is_some());
        assert!(s.connection_get_pid.is_some());
        assert!(s.copy_active_menu_bar_display_identifier.is_some());
        assert!(s.managed_display_get_current_space.is_some());
        assert!(s.space_get_type.is_some());
    }
}
