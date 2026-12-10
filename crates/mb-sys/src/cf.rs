//! The few CoreFoundation and Mach helpers the readers share: an owned CF
//! reference that releases itself, CFString/CFNumber conversions, and the
//! host port (cached: every mach_host_self() call adds a send-right reference
//! the caller would have to drop, and the daemon polls for weeks).

use std::ffi::{c_void, CStr};
use std::sync::OnceLock;

use core_foundation_sys::array::{CFArrayGetCount, CFArrayGetValueAtIndex, CFArrayRef};
use core_foundation_sys::base::{CFGetTypeID, CFRelease, CFTypeRef};
use core_foundation_sys::dictionary::{CFDictionaryGetValue, CFDictionaryRef};
use core_foundation_sys::number::{
    kCFNumberSInt64Type, CFNumberGetTypeID, CFNumberGetValue, CFNumberRef,
};
use core_foundation_sys::string::{
    kCFStringEncodingUTF8, CFStringCreateWithBytes, CFStringGetCString, CFStringGetCStringPtr,
    CFStringGetLength, CFStringGetMaximumSizeForEncoding, CFStringGetTypeID, CFStringRef,
};

/// A CF object we own (Create/Copy rule): released on drop.
pub struct Owned(CFTypeRef);

impl Owned {
    /// None for NULL, so a failed Copy reads as "absent".
    pub fn new(r: CFTypeRef) -> Option<Owned> {
        // Not `then_some(Owned(r))`: it builds the Owned first and, for NULL, drops
        // it, and CFRelease(NULL) kills the process.
        if r.is_null() {
            return None;
        }
        Some(Owned(r))
    }

    pub fn get(&self) -> CFTypeRef {
        self.0
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: we hold the one reference the Create/Copy call returned.
        unsafe { CFRelease(self.0) }
    }
}

/// A CFString made from `s` (owned).
pub fn cfstr(s: &str) -> Owned {
    // SAFETY: bytes and length describe a valid UTF-8 buffer for the call.
    let r = unsafe {
        CFStringCreateWithBytes(
            std::ptr::null(),
            s.as_ptr(),
            s.len() as _,
            kCFStringEncodingUTF8,
            0,
        )
    };
    Owned::new(r as CFTypeRef).expect("CFStringCreateWithBytes")
}

/// A CFString's text, None for NULL or another type.
pub fn string(r: CFTypeRef) -> Option<String> {
    if r.is_null() {
        return None;
    }
    // SAFETY: r is a valid CF object (checked non-null); the type is checked
    // before it is used as a CFString, and the buffer is sized by CF itself.
    unsafe {
        if CFGetTypeID(r) != CFStringGetTypeID() {
            return None;
        }
        let s = r as CFStringRef;
        let fast = CFStringGetCStringPtr(s, kCFStringEncodingUTF8);
        if !fast.is_null() {
            return Some(CStr::from_ptr(fast).to_string_lossy().into_owned());
        }
        let max =
            CFStringGetMaximumSizeForEncoding(CFStringGetLength(s), kCFStringEncodingUTF8) + 1;
        let mut buf = vec![0u8; max as usize];
        if CFStringGetCString(s, buf.as_mut_ptr() as *mut _, max, kCFStringEncodingUTF8) == 0 {
            return None;
        }
        Some(
            CStr::from_ptr(buf.as_ptr() as *const _)
                .to_string_lossy()
                .into_owned(),
        )
    }
}

/// A CFNumber as i64, None for NULL or another type.
pub fn number(r: CFTypeRef) -> Option<i64> {
    if r.is_null() {
        return None;
    }
    // SAFETY: type checked before the cast; the out-pointer is a local i64,
    // the size kCFNumberSInt64Type writes.
    unsafe {
        if CFGetTypeID(r) != CFNumberGetTypeID() {
            return None;
        }
        let mut v: i64 = 0;
        (CFNumberGetValue(
            r as CFNumberRef,
            kCFNumberSInt64Type,
            &mut v as *mut i64 as *mut c_void,
        ))
        .then_some(v)
    }
}

/// `dict[key]` (Get rule: not owned, valid while `dict` is).
pub fn dict_get(dict: CFDictionaryRef, key: &str) -> CFTypeRef {
    if dict.is_null() {
        return std::ptr::null();
    }
    let k = cfstr(key);
    // SAFETY: dict is a valid CFDictionary, k a live CFString.
    unsafe { CFDictionaryGetValue(dict, k.get()) }
}

/// The elements of a CFArray (Get rule: valid while the array is).
pub fn array_items(arr: CFArrayRef) -> Vec<CFTypeRef> {
    if arr.is_null() {
        return Vec::new();
    }
    // SAFETY: arr is a valid CFArray; indices stay below its count.
    unsafe {
        (0..CFArrayGetCount(arr))
            .map(|i| CFArrayGetValueAtIndex(arr, i))
            .collect()
    }
}

#[allow(non_camel_case_types)]
pub type kern_return_t = libc::c_int;

extern "C" {
    fn mach_host_self() -> libc::mach_port_t;
    pub fn host_statistics(
        host: libc::mach_port_t,
        flavor: libc::c_int,
        info: *mut libc::c_int,
        count: *mut libc::mach_msg_type_number_t,
    ) -> kern_return_t;
    pub fn host_statistics64(
        host: libc::mach_port_t,
        flavor: libc::c_int,
        info: *mut libc::c_int,
        count: *mut libc::mach_msg_type_number_t,
    ) -> kern_return_t;
}

/// The host port, looked up once for the life of the process.
pub fn host() -> libc::mach_port_t {
    static HOST: OnceLock<libc::mach_port_t> = OnceLock::new();
    // SAFETY: no arguments; returns a send right we keep for good.
    *HOST.get_or_init(|| unsafe { mach_host_self() })
}

/// `sysctlbyname` for a u64 (hw.memsize…).
pub fn sysctl_u64(name: &str) -> Option<u64> {
    let c = std::ffi::CString::new(name).ok()?;
    let mut v: u64 = 0;
    let mut len = std::mem::size_of::<u64>();
    // SAFETY: out-pointer and length describe a local u64.
    let rc = unsafe {
        libc::sysctlbyname(
            c.as_ptr(),
            &mut v as *mut u64 as *mut c_void,
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    (rc == 0 && len == std::mem::size_of::<u64>()).then_some(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn null_is_none_and_never_released() {
        assert!(Owned::new(std::ptr::null()).is_none());
    }
}
