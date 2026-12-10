//! CoreFoundation, CoreGraphics and CoreText: the C calls SketchyBar's
//! drawing makes, declared by hand, and an owning reference for their objects.

#![allow(non_upper_case_globals, non_camel_case_types, dead_code)]

use std::ffi::c_void;

pub use core_foundation_sys::base::{CFIndex, CFRelease, CFRetain, CFTypeRef};
use core_foundation_sys::dictionary::{
    kCFTypeDictionaryKeyCallBacks, kCFTypeDictionaryValueCallBacks, CFDictionaryCreate,
    CFDictionaryRef,
};
use core_foundation_sys::number::{kCFNumberFloat32Type, kCFNumberIntType, CFNumberCreate};
use core_foundation_sys::string::{
    kCFStringEncodingUTF8, CFStringCreateWithBytes, CFStringGetCString, CFStringGetLength,
    CFStringGetMaximumSizeForEncoding, CFStringRef,
};
pub use objc2_core_foundation::{CGPoint, CGRect, CGSize};

pub type CGFloat = f64;
pub type CGContextRef = *mut c_void;
pub type CGImageRef = *mut c_void;
pub type CGColorSpaceRef = *mut c_void;
pub type CGPathRef = *mut c_void;
pub type CGMutablePathRef = *mut c_void;
pub type CGDataProviderRef = *mut c_void;
pub type CTFontRef = *const c_void;
pub type CTFontDescriptorRef = *const c_void;
pub type CTLineRef = *const c_void;
pub type CGEventRef = *mut c_void;
pub type CGDirectDisplayID = u32;

pub const kCGImageAlphaPremultipliedFirst: u32 = 2;
pub const kCGBitmapByteOrder32Little: u32 = 2 << 12;
pub const kCGPathFillStroke: i32 = 3;
pub const kCGInterpolationNone: i32 = 1;
pub const kCGRenderingIntentDefault: i32 = 0;
pub const kCTLineBoundsUseGlyphPathBounds: usize = 1 << 3;
pub const kCTFontManagerScopeProcess: u32 = 1;
pub const kCTFontUIFontSystem: u32 = 2;

pub const kCGScrollWheelEventDeltaAxis1: u32 = 11;
pub const kCGMouseEventButtonNumber: u32 = 3;
pub const kCGEventFlagMaskShift: u64 = 0x0002_0000;
pub const kCGEventFlagMaskControl: u64 = 0x0004_0000;
pub const kCGEventFlagMaskAlternate: u64 = 0x0008_0000;
pub const kCGEventFlagMaskCommand: u64 = 0x0010_0000;
pub const kCGEventFlagMaskSecondaryFn: u64 = 0x0080_0000;

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    pub fn CGColorSpaceCreateDeviceRGB() -> CGColorSpaceRef;
    pub fn CGColorSpaceCreateWithName(name: CFStringRef) -> CGColorSpaceRef;
    pub static kCGColorSpaceSRGB: CFStringRef;
    pub fn CGColorSpaceRelease(cs: CGColorSpaceRef);
    pub fn CGBitmapContextCreate(
        data: *mut c_void,
        width: usize,
        height: usize,
        bits_per_component: usize,
        bytes_per_row: usize,
        space: CGColorSpaceRef,
        bitmap_info: u32,
    ) -> CGContextRef;
    pub fn CGBitmapContextCreateImage(c: CGContextRef) -> CGImageRef;
    pub fn CGContextRelease(c: CGContextRef);
    pub fn CGContextScaleCTM(c: CGContextRef, sx: CGFloat, sy: CGFloat);
    pub fn CGContextTranslateCTM(c: CGContextRef, tx: CGFloat, ty: CGFloat);
    pub fn CGContextClearRect(c: CGContextRef, rect: CGRect);
    pub fn CGContextSaveGState(c: CGContextRef);
    pub fn CGContextRestoreGState(c: CGContextRef);
    pub fn CGContextSetRGBFillColor(
        c: CGContextRef,
        r: CGFloat,
        g: CGFloat,
        b: CGFloat,
        a: CGFloat,
    );
    pub fn CGContextSetRGBStrokeColor(
        c: CGContextRef,
        r: CGFloat,
        g: CGFloat,
        b: CGFloat,
        a: CGFloat,
    );
    pub fn CGContextSetLineWidth(c: CGContextRef, width: CGFloat);
    pub fn CGContextAddPath(c: CGContextRef, path: CGPathRef);
    pub fn CGContextDrawPath(c: CGContextRef, mode: i32);
    pub fn CGContextClip(c: CGContextRef);
    pub fn CGContextSetTextPosition(c: CGContextRef, x: CGFloat, y: CGFloat);
    pub fn CGContextSetShouldSmoothFonts(c: CGContextRef, b: bool);
    pub fn CGContextSetAllowsFontSmoothing(c: CGContextRef, b: bool);
    pub fn CGContextSetInterpolationQuality(c: CGContextRef, q: i32);
    pub fn CGContextDrawImage(c: CGContextRef, rect: CGRect, image: CGImageRef);
    pub fn CGContextFlush(c: CGContextRef);
    pub fn CGPathCreateMutable() -> CGMutablePathRef;
    pub fn CGPathAddRoundedRect(
        path: CGMutablePathRef,
        m: *const c_void,
        rect: CGRect,
        cw: CGFloat,
        ch: CGFloat,
    );
    pub fn CGPathAddRect(path: CGMutablePathRef, m: *const c_void, rect: CGRect);
    pub fn CGPathRelease(path: CGPathRef);
    pub fn CGImageGetWidth(image: CGImageRef) -> usize;
    pub fn CGImageGetHeight(image: CGImageRef) -> usize;
    pub fn CGImageRelease(image: CGImageRef);
    pub fn CGImageRetain(image: CGImageRef) -> CGImageRef;
    pub fn CGDataProviderCreateWithFilename(filename: *const i8) -> CGDataProviderRef;
    pub fn CGDataProviderRelease(p: CGDataProviderRef);
    pub fn CGImageCreateWithPNGDataProvider(
        source: CGDataProviderRef,
        decode: *const CGFloat,
        interpolate: bool,
        intent: i32,
    ) -> CGImageRef;
    pub fn CGImageCreateWithJPEGDataProvider(
        source: CGDataProviderRef,
        decode: *const CGFloat,
        interpolate: bool,
        intent: i32,
    ) -> CGImageRef;
    pub fn CGDisplayIsBuiltin(display: CGDirectDisplayID) -> u32;
    pub fn CGDisplayBounds(display: CGDirectDisplayID) -> CGRect;
    pub fn CGMainDisplayID() -> CGDirectDisplayID;
    pub fn CGGetActiveDisplayList(
        max: u32,
        displays: *mut CGDirectDisplayID,
        count: *mut u32,
    ) -> i32;
    pub fn CGEventGetIntegerValueField(event: CGEventRef, field: u32) -> i64;
    pub fn CGEventGetFlags(event: CGEventRef) -> u64;
    pub fn CGEventGetLocation(event: CGEventRef) -> CGPoint;
    pub fn CGEventCreate(source: *const c_void) -> CGEventRef;
}

#[link(name = "CoreText", kind = "framework")]
extern "C" {
    pub static kCTFontFamilyNameAttribute: CFStringRef;
    pub static kCTFontStyleNameAttribute: CFStringRef;
    pub static kCTFontSizeAttribute: CFStringRef;
    pub static kCTFontTraitsAttribute: CFStringRef;
    pub static kCTFontWeightTrait: CFStringRef;
    pub static kCTFontAttributeName: CFStringRef;
    pub static kCTForegroundColorFromContextAttributeName: CFStringRef;
    pub fn CTFontDescriptorCreateWithAttributes(attrs: CFDictionaryRef) -> CTFontDescriptorRef;
    pub fn CTFontDescriptorCreateCopyWithFeature(
        original: CTFontDescriptorRef,
        feature_type: CFTypeRef,
        feature_selector: CFTypeRef,
    ) -> CTFontDescriptorRef;
    pub fn CTFontDescriptorCreateCopyWithAttributes(
        original: CTFontDescriptorRef,
        attrs: CFDictionaryRef,
    ) -> CTFontDescriptorRef;
    pub fn CTFontCreateWithFontDescriptor(
        d: CTFontDescriptorRef,
        size: CGFloat,
        matrix: *const c_void,
    ) -> CTFontRef;
    pub fn CTFontCopyFontDescriptor(font: CTFontRef) -> CTFontDescriptorRef;
    pub fn CTFontCopyFamilyName(font: CTFontRef) -> CFStringRef;
    pub fn CTFontCreateUIFontForLanguage(
        ui_type: u32,
        size: CGFloat,
        language: CFStringRef,
    ) -> CTFontRef;
    pub fn CTLineCreateWithAttributedString(s: CFTypeRef) -> CTLineRef;
    pub fn CTLineGetTypographicBounds(
        line: CTLineRef,
        ascent: *mut CGFloat,
        descent: *mut CGFloat,
        leading: *mut CGFloat,
    ) -> f64;
    pub fn CTLineGetBoundsWithOptions(line: CTLineRef, options: usize) -> CGRect;
    pub fn CTLineDraw(line: CTLineRef, c: CGContextRef);
    pub fn CTFontManagerRegisterFontsForURL(url: CFTypeRef, scope: u32, error: *mut c_void)
        -> bool;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    pub fn CFAttributedStringCreate(
        alloc: *const c_void,
        s: CFStringRef,
        attrs: CFDictionaryRef,
    ) -> CFTypeRef;
    pub static kCFBooleanTrue: CFTypeRef;
    pub fn CFURLCreateFromFileSystemRepresentation(
        alloc: *const c_void,
        buffer: *const u8,
        len: CFIndex,
        is_dir: bool,
    ) -> CFTypeRef;
}

/// A drawing context the bar made (draw.rs's Canvas), valid while it draws.
#[derive(Clone, Copy)]
pub struct Ctx(CGContextRef);

impl Ctx {
    /// # Safety
    /// `c` must be a live CGContext for as long as the Ctx is used.
    pub unsafe fn from_raw(c: CGContextRef) -> Ctx {
        Ctx(c)
    }

    pub fn raw(self) -> CGContextRef {
        self.0
    }
}

/// An owned CF object (Create rule), released on drop.
pub struct Cf(CFTypeRef);

impl Cf {
    pub fn owned(r: CFTypeRef) -> Option<Cf> {
        // Not `then_some(Cf(r))`: it builds the Cf first and, for NULL, drops
        // it, and CFRelease(NULL) kills the process.
        if r.is_null() {
            return None;
        }
        Some(Cf(r))
    }

    pub fn ptr(&self) -> CFTypeRef {
        self.0
    }
}

impl Clone for Cf {
    fn clone(&self) -> Cf {
        // SAFETY: self.0 is a live CF object we hold a reference to.
        unsafe { CFRetain(self.0) };
        Cf(self.0)
    }
}

impl Drop for Cf {
    fn drop(&mut self) {
        // SAFETY: one reference, taken at creation or in clone.
        unsafe { CFRelease(self.0) }
    }
}

impl std::fmt::Debug for Cf {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Cf({:p})", self.0)
    }
}

// SAFETY: fonts, lines, images and strings are immutable CF objects, safe to
// release from any thread; the bar only touches them on the main thread.
unsafe impl Send for Cf {}

pub fn cfstr(s: &str) -> Cf {
    // SAFETY: valid UTF-8 bytes of the given length; the result is +1.
    let r = unsafe {
        CFStringCreateWithBytes(
            std::ptr::null(),
            s.as_ptr(),
            s.len() as CFIndex,
            kCFStringEncodingUTF8,
            0,
        )
    };
    Cf::owned(r as CFTypeRef).unwrap_or_else(|| cfstr("Warning: Malformed UTF-8 string"))
}

/// # Safety
/// `s` must be NULL or a live CFString.
pub unsafe fn string_of(s: CFStringRef) -> String {
    if s.is_null() {
        return String::new();
    }
    // SAFETY: s is a valid CFString; the buffer has the encoding maximum + NUL.
    unsafe {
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
            return String::new();
        }
        let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
        String::from_utf8_lossy(&buf[..end]).into_owned()
    }
}

pub fn cfnum_f32(v: f32) -> Cf {
    // SAFETY: reads one f32 from the pointer.
    Cf::owned(unsafe {
        CFNumberCreate(
            std::ptr::null(),
            kCFNumberFloat32Type,
            (&v as *const f32).cast(),
        )
    } as CFTypeRef)
    .expect("CFNumberCreate")
}

pub fn cfnum_i32(v: i32) -> Cf {
    // SAFETY: reads one i32 from the pointer.
    Cf::owned(unsafe {
        CFNumberCreate(
            std::ptr::null(),
            kCFNumberIntType,
            (&v as *const i32).cast(),
        )
    } as CFTypeRef)
    .expect("CFNumberCreate")
}

pub fn cfnum_f64(v: f64) -> Cf {
    const K_CF_NUMBER_FLOAT64_TYPE: core_foundation_sys::number::CFNumberType = 6;
    // SAFETY: reads one f64 from the pointer.
    Cf::owned(unsafe {
        CFNumberCreate(
            std::ptr::null(),
            K_CF_NUMBER_FLOAT64_TYPE,
            (&v as *const f64).cast(),
        )
    } as CFTypeRef)
    .expect("CFNumberCreate")
}

/// A CFDictionary of CF keys to CF values (both retained by the dictionary).
pub fn cfdict(pairs: &[(CFTypeRef, CFTypeRef)]) -> Cf {
    let keys: Vec<*const c_void> = pairs.iter().map(|p| p.0).collect();
    let values: Vec<*const c_void> = pairs.iter().map(|p| p.1).collect();
    // SAFETY: equal-length arrays of valid CF objects and the CFType callbacks.
    let d = unsafe {
        CFDictionaryCreate(
            std::ptr::null(),
            keys.as_ptr(),
            values.as_ptr(),
            pairs.len() as CFIndex,
            &kCFTypeDictionaryKeyCallBacks,
            &kCFTypeDictionaryValueCallBacks,
        )
    };
    Cf::owned(d as CFTypeRef).expect("CFDictionaryCreate")
}

pub fn file_url(path: &str) -> Option<Cf> {
    // SAFETY: the bytes are the path; the result is +1 or NULL.
    Cf::owned(unsafe {
        CFURLCreateFromFileSystemRepresentation(
            std::ptr::null(),
            path.as_ptr(),
            path.len() as CFIndex,
            false,
        )
    })
}

pub fn rect(x: f64, y: f64, w: f64, h: f64) -> CGRect {
    CGRect {
        origin: CGPoint { x, y },
        size: CGSize {
            width: w,
            height: h,
        },
    }
}

pub fn rect_inset(r: CGRect, dx: f64, dy: f64) -> CGRect {
    rect(
        r.origin.x + dx,
        r.origin.y + dy,
        r.size.width - 2.0 * dx,
        r.size.height - 2.0 * dy,
    )
}

pub fn rect_contains(r: CGRect, p: CGPoint) -> bool {
    p.x >= r.origin.x
        && p.x < r.origin.x + r.size.width
        && p.y >= r.origin.y
        && p.y < r.origin.y + r.size.height
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn null_is_none_and_never_released() {
        assert!(Cf::owned(std::ptr::null()).is_none());
    }
}
