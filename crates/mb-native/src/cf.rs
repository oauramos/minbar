//! CoreFoundation plumbing: an owning reference that releases on drop, and
//! string conversions in both directions.

use core_foundation_sys::base::{CFGetTypeID, CFIndex, CFRelease, CFRetain, CFTypeRef};
use core_foundation_sys::string::{
    kCFStringEncodingUTF8, CFStringCreateWithBytes, CFStringGetCString, CFStringGetLength,
    CFStringGetMaximumSizeForEncoding, CFStringGetTypeID, CFStringRef,
};

/// An owned CF reference (Create / Copy rule): released when dropped.
pub struct Cf(CFTypeRef);

impl Cf {
    /// Take ownership of a +1 reference; None for NULL.
    pub fn owned(r: CFTypeRef) -> Option<Cf> {
        // Not `then_some(Cf(r))`: it builds the Cf first and, for NULL, drops
        // it, and CFRelease(NULL) kills the process.
        if r.is_null() {
            return None;
        }
        Some(Cf(r))
    }

    /// Retain a borrowed reference (Get rule) so it outlives its container.
    pub fn retained(r: CFTypeRef) -> Option<Cf> {
        if r.is_null() {
            return None;
        }
        // SAFETY: r is a valid, non-null CF object borrowed from a live container.
        unsafe { CFRetain(r) };
        Some(Cf(r))
    }

    pub fn as_ptr(&self) -> CFTypeRef {
        self.0
    }
}

impl Drop for Cf {
    fn drop(&mut self) {
        // SAFETY: we hold exactly one reference, taken in owned() or retained().
        unsafe { CFRelease(self.0) }
    }
}

// SAFETY: the CF objects held here (strings, arrays, AX elements, values) are
// immutable or documented thread-safe; ownership moves with the value.
unsafe impl Send for Cf {}

/// A new CFString holding `s` (UTF-8).
pub fn string(s: &str) -> Cf {
    // SAFETY: the bytes are valid UTF-8 for the given length; the result is +1.
    let r = unsafe {
        CFStringCreateWithBytes(
            std::ptr::null(),
            s.as_ptr(),
            s.len() as CFIndex,
            kCFStringEncodingUTF8,
            0,
        )
    };
    Cf::owned(r as CFTypeRef).expect("CFStringCreateWithBytes")
}

/// The text of a CF object if it is a CFString (AX attributes can be
/// anything), converted whole: menus.c sized its buffer at two bytes per
/// UTF-16 unit, which cut three-byte characters (CJK titles) short.
pub fn to_string(r: CFTypeRef) -> Option<String> {
    if r.is_null() {
        return None;
    }
    // SAFETY: r is a valid CF object; the type check comes before any
    // string call, and the buffer is the encoding's maximum plus the NUL.
    unsafe {
        if CFGetTypeID(r) != CFStringGetTypeID() {
            return None;
        }
        let s = r as CFStringRef;
        let len = CFStringGetLength(s);
        let max = CFStringGetMaximumSizeForEncoding(len, kCFStringEncodingUTF8) + 1;
        let mut buf = vec![0u8; max.max(1) as usize];
        if CFStringGetCString(
            s,
            buf.as_mut_ptr().cast(),
            buf.len() as CFIndex,
            kCFStringEncodingUTF8,
        ) == 0
        {
            return None;
        }
        let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
        buf.truncate(end);
        Some(String::from_utf8_lossy(&buf).into_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn null_is_none_and_never_released() {
        assert!(Cf::owned(std::ptr::null()).is_none());
        assert!(Cf::retained(std::ptr::null()).is_none());
    }
}
