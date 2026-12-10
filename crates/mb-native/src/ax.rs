//! Accessibility (HIServices, through ApplicationServices) and the few
//! CoreGraphics calls menus.c makes.

use std::ffi::c_void;

use core_foundation_sys::array::CFArrayRef;
use core_foundation_sys::base::{CFIndex, CFTypeRef};
use core_foundation_sys::dictionary::{
    kCFTypeDictionaryKeyCallBacks, kCFTypeDictionaryValueCallBacks, CFDictionaryCreate,
    CFDictionaryRef,
};
use core_foundation_sys::number::{kCFBooleanFalse, kCFBooleanTrue};
use core_foundation_sys::string::CFStringRef;

use crate::cf::Cf;

pub(crate) type AXUIElementRef = CFTypeRef;
pub(crate) type AXError = i32;
pub(crate) const AX_SUCCESS: AXError = 0;
pub(crate) const AX_VALUE_CGPOINT: u32 = 1;
pub(crate) const AX_VALUE_CGSIZE: u32 = 2;

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct CGPoint {
    pub x: f64,
    pub y: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct CGSize {
    pub width: f64,
    pub height: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct CGRect {
    pub origin: CGPoint,
    pub size: CGSize,
}

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    static kAXTrustedCheckOptionPrompt: CFStringRef;
    fn AXIsProcessTrustedWithOptions(options: CFDictionaryRef) -> u8;
    pub(crate) fn AXUIElementCreateApplication(pid: libc::pid_t) -> AXUIElementRef;
    pub(crate) fn AXUIElementCreateSystemWide() -> AXUIElementRef;
    pub(crate) fn AXUIElementCopyAttributeValue(
        element: AXUIElementRef,
        attribute: CFStringRef,
        value: *mut CFTypeRef,
    ) -> AXError;
    pub(crate) fn AXUIElementPerformAction(element: AXUIElementRef, action: CFStringRef)
        -> AXError;
    pub(crate) fn AXValueGetValue(value: CFTypeRef, kind: u32, out: *mut c_void) -> u8;

    pub(crate) static kCGWindowOwnerName: CFStringRef;
    pub(crate) static kCGWindowOwnerPID: CFStringRef;
    pub(crate) static kCGWindowName: CFStringRef;
    pub(crate) static kCGWindowLayer: CFStringRef;
    pub(crate) static kCGWindowBounds: CFStringRef;
    pub(crate) fn CGWindowListCopyWindowInfo(option: u32, relative_to: u32) -> CFArrayRef;
    pub(crate) fn CGRectMakeWithDictionaryRepresentation(
        dict: CFDictionaryRef,
        rect: *mut CGRect,
    ) -> bool;
    pub(crate) fn CGEventSourceCreate(state: i32) -> CFTypeRef;
    pub(crate) fn CGEventCreateKeyboardEvent(source: CFTypeRef, key: u16, down: bool) -> CFTypeRef;
    pub(crate) fn CGEventSetFlags(event: CFTypeRef, flags: u64);
    pub(crate) fn CGEventPost(tap: u32, event: CFTypeRef);
}

/// AXIsProcessTrustedWithOptions, showing macOS's "would like to control
/// this Mac" dialog only when asked: the bar lists menus on every app switch,
/// and a dialog each time would loop while a grant is pending (menus.c shows
/// it only with MENUS_PROMPT set; MinBar's probe asks for it).
pub fn trusted(prompt: bool) -> bool {
    // SAFETY: a one-entry dictionary of a CFString key and a CFBoolean value,
    // both process-lifetime constants, with the standard type callbacks; it is
    // released when the Cf drops.
    unsafe {
        let keys = [kAXTrustedCheckOptionPrompt as *const c_void];
        let values = [if prompt {
            kCFBooleanTrue
        } else {
            kCFBooleanFalse
        } as *const c_void];
        let dict = CFDictionaryCreate(
            std::ptr::null(),
            keys.as_ptr(),
            values.as_ptr(),
            1 as CFIndex,
            &kCFTypeDictionaryKeyCallBacks,
            &kCFTypeDictionaryValueCallBacks,
        );
        let Some(dict) = Cf::owned(dict as CFTypeRef) else {
            return false;
        };
        AXIsProcessTrustedWithOptions(dict.as_ptr() as CFDictionaryRef) != 0
    }
}

/// `AXUIElementCopyAttributeValue` as an owned value.
pub(crate) fn copy_attr(element: &Cf, attribute: &str) -> Option<Cf> {
    let name = crate::cf::string(attribute);
    let mut value: CFTypeRef = std::ptr::null();
    // SAFETY: element is a live AXUIElement, name a CFString, value an
    // out-pointer; on success value is +1 (Copy rule).
    let err = unsafe {
        AXUIElementCopyAttributeValue(element.as_ptr(), name.as_ptr() as CFStringRef, &mut value)
    };
    if err != AX_SUCCESS {
        // A failing call may still hand something back: release it.
        drop(Cf::owned(value));
        return None;
    }
    Cf::owned(value)
}

pub(crate) fn perform(element: &Cf, action: &str) -> AXError {
    let name = crate::cf::string(action);
    // SAFETY: element is a live AXUIElement and name a CFString.
    unsafe { AXUIElementPerformAction(element.as_ptr(), name.as_ptr() as CFStringRef) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a front app that just quit, hangs or has no menu bar answers: an
    /// error and no value.
    #[test]
    fn a_failed_read_is_none() {
        // SAFETY: a +1 element; no process has this pid, so every read fails.
        let app = Cf::owned(unsafe { AXUIElementCreateApplication(i32::MAX) }).unwrap();
        assert!(copy_attr(&app, "AXMenuBar").is_none());
    }
}
