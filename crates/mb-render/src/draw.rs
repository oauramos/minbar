//! Each item drawn into its own bitmap, with the same CoreGraphics and
//! CoreText calls SketchyBar makes into the item's window. The window side
//! shows the bitmap as a layer's contents: an item that does not change is
//! never drawn again, moving it is free.

use crate::ffi::*;
use crate::item::Item;
use crate::props::Background;

/// Backing scale SketchyBar draws at (SLSSetWindowResolution 2.0), whatever
/// the display: text and sprites look the same on a 1x screen as before.
pub const SCALE: f64 = 2.0;

pub struct Canvas {
    ctx: CGContextRef,
}

impl Canvas {
    /// A transparent bitmap of `w`×`h` points at SCALE, flipped as a window:
    /// origin bottom-left, y up.
    pub fn new(w: f64, h: f64, smoothing: bool) -> Option<Canvas> {
        let pw = (w * SCALE).ceil().max(1.0) as usize;
        let ph = (h * SCALE).ceil().max(1.0) as usize;
        // SAFETY: a fresh bitmap context; the colour space is released
        // after the context retains it.
        unsafe {
            let cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
            let ctx = CGBitmapContextCreate(
                std::ptr::null_mut(),
                pw,
                ph,
                8,
                0,
                cs,
                kCGImageAlphaPremultipliedFirst | kCGBitmapByteOrder32Little,
            );
            CGColorSpaceRelease(cs);
            if ctx.is_null() {
                return None;
            }
            CGContextScaleCTM(ctx, SCALE, SCALE);
            CGContextSetInterpolationQuality(ctx, kCGInterpolationNone);
            CGContextSetAllowsFontSmoothing(ctx, smoothing);
            CGContextSetShouldSmoothFonts(ctx, smoothing);
            Some(Canvas { ctx })
        }
    }

    pub fn ctx(&self) -> Ctx {
        // SAFETY: the context lives as long as the canvas.
        unsafe { Ctx::from_raw(self.ctx) }
    }

    pub fn image(self) -> Option<Cf> {
        // SAFETY: the context is live; the image is +1.
        Cf::owned(unsafe { CGBitmapContextCreateImage(self.ctx) } as CFTypeRef)
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        // SAFETY: we created the context.
        unsafe { CGContextRelease(self.ctx) }
    }
}

/// An item's window contents (bar_item_draw).
pub fn item(it: &Item, size: CGSize, smoothing: bool) -> Option<Cf> {
    let c = Canvas::new(size.width, size.height, smoothing)?;
    it.draw(c.ctx());
    c.image()
}

/// A background filling a window of `size` (the bar's, a popup's), its
/// shadow left out as SketchyBar does for those.
pub fn background(bg: &Background, size: CGSize, smoothing: bool) -> Option<Cf> {
    let mut b = bg.clone();
    b.shadow.enabled = false;
    b.enabled = true;
    let c = Canvas::new(size.width, size.height, smoothing)?;
    b.draw(c.ctx());
    c.image()
}
