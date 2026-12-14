//! The windows: one borderless panel per display for the bar and one per open
//! popup, each item a Core Animation layer whose contents is the item's
//! bitmap. SketchyBar gives every item its own WindowServer window; here
//! they are layers of one window, composited by the GPU.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{
    define_class, msg_send, AllocAnyThread, DefinedClass, MainThreadMarker, MainThreadOnly,
};
use objc2_app_kit::{
    NSBackingStoreType, NSColor, NSEvent, NSPanel, NSScreen, NSTrackingArea, NSTrackingAreaOptions,
    NSView, NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
use objc2_quartz_core::{CALayer, CATransaction};

use crate::draw;
use crate::ffi::*;
use crate::item::Id;
use crate::model::{Display, Model};
use crate::props::POS_POPUP;
use crate::sky;

/// `CGEventRef` as objc2 encodes it (`^{__CGEvent=}`): what `-[NSEvent
/// CGEvent]` returns. A `*mut c_void` there fails objc2's check of the
/// return type, which debug builds make on every message (a panic on the
/// first real mouse event).
#[repr(C)]
struct CGEventRefOpaque {
    _private: [u8; 0],
}

// SAFETY: the encoding Apple's headers give CGEventRef.
unsafe impl objc2::encode::RefEncode for CGEventRefOpaque {
    const ENCODING_REF: objc2::encode::Encoding =
        objc2::encode::Encoding::Pointer(&objc2::encode::Encoding::Struct("__CGEvent", &[]));
}

/// The event's CGEvent, owned by the NSEvent; null for synthesized tracking
/// events.
fn cg_event(e: &NSEvent) -> *mut c_void {
    // SAFETY: a getter with no arguments, its return type declared as above.
    let cg: *mut CGEventRefOpaque = unsafe { msg_send![e, CGEvent] };
    cg.cast()
}

/// Which window a view belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    Bar(u32),
    Popup(Id),
}

pub struct ViewIvars {
    kind: Cell<u8>,
    key: Cell<u64>,
}

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "MinBarView"]
    #[ivars = ViewIvars]
    pub struct BarView;

    impl BarView {
        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _e: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            false
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, _e: &NSEvent) {}

        #[unsafe(method(rightMouseDown:))]
        fn right_mouse_down(&self, _e: &NSEvent) {}

        #[unsafe(method(otherMouseDown:))]
        fn other_mouse_down(&self, _e: &NSEvent) {}

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, e: &NSEvent) {
            self.pointer(e, Pointer::Up("left"));
        }

        #[unsafe(method(rightMouseUp:))]
        fn right_mouse_up(&self, e: &NSEvent) {
            self.pointer(e, Pointer::Up("right"));
        }

        #[unsafe(method(otherMouseUp:))]
        fn other_mouse_up(&self, e: &NSEvent) {
            self.pointer(e, Pointer::Up("other"));
        }

        #[unsafe(method(scrollWheel:))]
        fn scroll_wheel(&self, e: &NSEvent) {
            self.pointer(e, Pointer::Scroll);
        }

        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, e: &NSEvent) {
            self.pointer(e, Pointer::Moved);
        }

        #[unsafe(method(mouseEntered:))]
        fn mouse_entered(&self, e: &NSEvent) {
            self.pointer(e, Pointer::Entered);
        }

        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, e: &NSEvent) {
            self.pointer(e, Pointer::Exited);
        }
    }
);

#[derive(Clone, Copy, Debug)]
pub enum Pointer {
    Up(&'static str),
    Scroll,
    Moved,
    Entered,
    Exited,
}

/// A pointer event, in global top-left coordinates, for the app to act on.
#[derive(Clone, Copy, Debug)]
pub struct PointerEvent {
    pub owner: Owner,
    pub kind: Pointer,
    pub point: CGPoint,
    pub button_code: u32,
    pub modifiers: u64,
    pub scroll_delta: i64,
}

thread_local! {
    static HANDLER: Cell<Option<fn(PointerEvent)>> = const { Cell::new(None) };
}

/// Where pointer events go (set once by the app).
pub fn set_pointer_handler(f: fn(PointerEvent)) {
    HANDLER.with(|h| h.set(Some(f)));
}

impl BarView {
    fn new(mtm: MainThreadMarker, owner: Owner, frame: NSRect) -> Retained<BarView> {
        let (kind, key) = match owner {
            Owner::Bar(a) => (0u8, a as u64),
            Owner::Popup(id) => (1u8, id),
        };
        let this = BarView::alloc(mtm).set_ivars(ViewIvars {
            kind: Cell::new(kind),
            key: Cell::new(key),
        });
        // SAFETY: NSView's designated initializer.
        let view: Retained<BarView> = unsafe { msg_send![super(this), initWithFrame: frame] };
        let options = NSTrackingAreaOptions::MouseEnteredAndExited
            | NSTrackingAreaOptions::MouseMoved
            | NSTrackingAreaOptions::ActiveAlways
            | NSTrackingAreaOptions::InVisibleRect;
        // SAFETY: a tracking area owned by the view, covering its visible rect.
        let area = unsafe {
            NSTrackingArea::initWithRect_options_owner_userInfo(
                NSTrackingArea::alloc(),
                NSRect::ZERO,
                options,
                Some(&view),
                None,
            )
        };
        view.addTrackingArea(&area);
        view
    }

    fn owner(&self) -> Owner {
        let iv = self.ivars();
        if iv.kind.get() == 0 {
            Owner::Bar(iv.key.get() as u32)
        } else {
            Owner::Popup(iv.key.get())
        }
    }

    fn pointer(&self, e: &NSEvent, kind: Pointer) {
        let cg = cg_event(e);
        let point = if cg.is_null() {
            ns_to_cg(NSEvent::mouseLocation())
        } else {
            // SAFETY: cg is a live CGEvent.
            unsafe { CGEventGetLocation(cg) }
        };
        let (button_code, modifiers, scroll_delta) = if cg.is_null() {
            (0, 0, 0)
        } else {
            // SAFETY: as above.
            unsafe {
                (
                    CGEventGetIntegerValueField(cg, kCGMouseEventButtonNumber) as u32,
                    CGEventGetFlags(cg),
                    CGEventGetIntegerValueField(cg, kCGScrollWheelEventDeltaAxis1),
                )
            }
        };
        let ev = PointerEvent {
            owner: self.owner(),
            kind,
            point,
            button_code,
            modifiers,
            scroll_delta,
        };
        if let Some(h) = HANDLER.with(|h| h.get()) {
            h(ev);
        }
    }
}

/// Height of the primary screen: the flip between Cocoa (bottom-left) and
/// CoreGraphics (top-left) global coordinates.
fn primary_height() -> f64 {
    // SAFETY: plain CoreGraphics query.
    unsafe { CGDisplayBounds(CGMainDisplayID()).size.height }
}

pub fn ns_to_cg(p: NSPoint) -> CGPoint {
    CGPoint {
        x: p.x,
        y: primary_height() - p.y,
    }
}

fn cg_rect_to_ns(r: CGRect) -> NSRect {
    NSRect::new(
        NSPoint::new(r.origin.x, primary_height() - r.origin.y - r.size.height),
        NSSize::new(r.size.width.max(1.0), r.size.height.max(1.0)),
    )
}

/// A layer showing a bitmap at its natural size, no implicit animations.
fn new_layer() -> Retained<CALayer> {
    let l = CALayer::new();
    l.setContentsScale(draw::SCALE);
    l.setContentsGravity(&NSString::from_str("bottomLeft"));
    l.setAnchorPoint(CGPoint { x: 0.0, y: 0.0 });
    l
}

fn set_contents(l: &CALayer, img: Option<&Cf>) {
    // SAFETY: a CGImage is a valid Objective-C object (toll-free bridged).
    let obj: Option<&AnyObject> = img.map(|i| unsafe { &*(i.ptr() as *const AnyObject) });
    // SAFETY: CALayer.contents accepts a CGImage.
    unsafe { l.setContents(obj) };
}

struct Win {
    panel: Retained<NSPanel>,
    _view: Retained<BarView>,
    root: Retained<CALayer>,
    bg: Retained<CALayer>,
    brackets: Retained<CALayer>,
    items: Retained<CALayer>,
    layers: HashMap<Id, Retained<CALayer>>,
    /// The bitmap each layer shows (pointer), so an unchanged one is not set again.
    contents: HashMap<Id, usize>,
    /// The layers' order last time (later on top).
    order: Vec<Id>,
    frame: CGRect,
    blur: Option<u32>,
    level: isize,
    shadow: Option<bool>,
    behavior: Option<NSWindowCollectionBehavior>,
    bg_key: Option<(u64, u64)>,
}

impl Win {
    fn new(mtm: MainThreadMarker, owner: Owner, frame: CGRect) -> Win {
        let ns = cg_rect_to_ns(frame);
        // SAFETY: NSWindow's designated initializer on a fresh NSPanel.
        let panel: Retained<NSPanel> = unsafe {
            msg_send![
                NSPanel::alloc(mtm),
                initWithContentRect: ns,
                styleMask: NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel,
                backing: NSBackingStoreType::Buffered,
                defer: false
            ]
        };
        // SAFETY: plain property setters on a window we own.
        unsafe { panel.setReleasedWhenClosed(false) };
        panel.setOpaque(false);
        panel.setBackgroundColor(Some(&NSColor::clearColor()));
        panel.setHasShadow(false);
        panel.setHidesOnDeactivate(false);
        panel.setIgnoresMouseEvents(false);
        panel.setAcceptsMouseMovedEvents(true);
        let bounds = NSRect::new(NSPoint::new(0.0, 0.0), ns.size);
        let view = BarView::new(mtm, owner, bounds);
        let root = CALayer::new();
        root.setGeometryFlipped(false);
        let bg = new_layer();
        let brackets = CALayer::new();
        let items = CALayer::new();
        root.addSublayer(&bg);
        root.addSublayer(&brackets);
        root.addSublayer(&items);
        view.setLayer(Some(&root));
        view.setWantsLayer(true);
        panel.setContentView(Some(&view));
        Win {
            panel,
            _view: view,
            root,
            bg,
            brackets,
            items,
            layers: HashMap::new(),
            contents: HashMap::new(),
            order: Vec::new(),
            frame: rect(f64::NAN, 0.0, 0.0, 0.0),
            blur: None,
            level: i32::MIN as isize,
            shadow: None,
            behavior: None,
            bg_key: None,
        }
    }

    fn place(&mut self, frame: CGRect) {
        if self.frame.origin.x == frame.origin.x
            && self.frame.origin.y == frame.origin.y
            && self.frame.size.width == frame.size.width
            && self.frame.size.height == frame.size.height
        {
            return;
        }
        self.frame = frame;
        self.panel.setFrame_display(cg_rect_to_ns(frame), false);
        let size = CGSize {
            width: frame.size.width,
            height: frame.size.height,
        };
        let b = rect(0.0, 0.0, size.width, size.height);
        self.root.setFrame(b);
        self.bg.setFrame(b);
        self.brackets.setFrame(b);
        self.items.setFrame(b);
    }

    fn style(
        &mut self,
        level: isize,
        blur: u32,
        shadow: bool,
        behavior: NSWindowCollectionBehavior,
    ) {
        if self.level != level {
            self.level = level;
            self.panel.setLevel(level);
        }
        if self.shadow != Some(shadow) {
            self.shadow = Some(shadow);
            self.panel.setHasShadow(shadow);
        }
        if self.behavior != Some(behavior) {
            self.behavior = Some(behavior);
            self.panel.setCollectionBehavior(behavior);
        }
        if self.blur != Some(blur) {
            self.blur = Some(blur);
            sky::set_blur(self.panel.windowNumber() as u32, blur);
        }
    }

    /// An item's layer: frame relative to the window, bottom-left origin.
    fn item_layer(&mut self, id: Id, bracket: bool, f: CGRect) -> &Retained<CALayer> {
        let parent = if bracket { &self.brackets } else { &self.items };
        let l = self.layers.entry(id).or_insert_with(|| {
            let l = new_layer();
            parent.addSublayer(&l);
            l
        });
        let x = f.origin.x - self.frame.origin.x;
        let y = self.frame.size.height - (f.origin.y - self.frame.origin.y) - f.size.height;
        let want = rect(x, y, f.size.width, f.size.height);
        let have = l.frame();
        if have.origin.x != want.origin.x
            || have.origin.y != want.origin.y
            || have.size.width != want.size.width
            || have.size.height != want.size.height
        {
            l.setFrame(want);
        }
        if l.isHidden() {
            l.setHidden(false);
        }
        l
    }

    /// Show `img` in an item's layer, unless it already does.
    fn show(&mut self, id: Id, img: Option<&Cf>) {
        let ptr = img.map(|i| i.ptr() as usize).unwrap_or(0);
        if self.contents.get(&id) == Some(&ptr) {
            return;
        }
        if let Some(l) = self.layers.get(&id) {
            set_contents(l, img);
            self.contents.insert(id, ptr);
        }
    }

    fn close(&self) {
        self.panel.orderOut(None);
        self.panel.close();
    }
}

/// Each item's last bitmap and what it was drawn for.
struct Bitmap {
    image: Cf,
    size: CGSize,
}

pub struct Ui {
    mtm: MainThreadMarker,
    bars: HashMap<u32, Win>,
    popups: HashMap<Id, Win>,
    bitmaps: HashMap<Id, Bitmap>,
    /// Windows ordered front once (a new window waits for its first sync).
    shown: HashSet<(u8, u64)>,
}

/// CGWindowLevel keys: kCGBackstopMenuLevel, kCGFloatingWindowLevel,
/// kCGStatusWindowLevel, kCGPopUpMenuWindowLevel.
const LEVEL_BACKSTOP: isize = -20;
const LEVEL_FLOATING: isize = 3;
const LEVEL_STATUS: isize = 25;
const LEVEL_POPUP: isize = 101;

impl Ui {
    pub fn new(mtm: MainThreadMarker) -> Ui {
        Ui {
            mtm,
            bars: HashMap::new(),
            popups: HashMap::new(),
            bitmaps: HashMap::new(),
            shown: HashSet::new(),
        }
    }

    /// The displays as the model numbers them: the primary first, then the
    /// others in NSScreen order.
    pub fn displays(&self, previous: &[Display]) -> Vec<Display> {
        let screens = NSScreen::screens(self.mtm);
        let autohide = sky::menu_bar_autohides();
        let mut out = Vec::new();
        for (i, s) in screens.iter().enumerate() {
            let did = screen_id(&s);
            // SAFETY: plain CoreGraphics queries.
            let (bounds, builtin) = unsafe { (CGDisplayBounds(did), CGDisplayIsBuiltin(did) != 0) };
            let notch = s.safeAreaInsets().top;
            let menu_bar = if autohide {
                0.0
            } else if notch > 0.0 {
                notch + 6.0
            } else {
                24.0
            };
            let adid = i as u32 + 1;
            let prev = previous.iter().find(|d| d.adid == adid);
            out.push(Display {
                did,
                adid,
                bounds,
                builtin,
                shown: !sky::fullscreen_space(did),
                hidden: prev.map(|d| d.hidden).unwrap_or(false),
                frame: rect(0.0, 0.0, 0.0, 0.0),
                mouse_over: prev.map(|d| d.mouse_over).unwrap_or(false),
                menu_bar,
            });
        }
        out
    }

    pub fn active_adid(&self, displays: &[Display]) -> u32 {
        let Some(main) = NSScreen::mainScreen(self.mtm) else {
            return 1;
        };
        let did = screen_id(&main);
        displays
            .iter()
            .find(|d| d.did == did)
            .map(|d| d.adid)
            .unwrap_or(1)
    }

    /// Bring the windows in line with the model: bars, items, popups. Items
    /// whose properties changed are drawn again; the others only move.
    pub fn sync(&mut self, m: &mut Model) {
        CATransaction::begin();
        CATransaction::setDisableActions(true);

        let smoothing = m.bar.font_smoothing;
        // Bitmaps first: one per item, shared by every display.
        let mut live: HashSet<Id> = HashSet::new();
        for it in &mut m.items {
            live.insert(it.id);
            let Some(f) = it.frames.iter().flatten().next().copied() else {
                continue;
            };
            let size = f.size;
            let stale = match self.bitmaps.get(&it.id) {
                Some(b) => {
                    it.needs_update || b.size.width != size.width || b.size.height != size.height
                }
                None => true,
            };
            if stale {
                if let Some(img) = draw::item(it, size, smoothing) {
                    self.bitmaps.insert(it.id, Bitmap { image: img, size });
                }
            }
            it.needs_update = false;
        }
        self.bitmaps.retain(|id, _| live.contains(id));

        // Bars.
        let b = &m.bar;
        let level = if b.topmost {
            if b.topmost_level == "window" {
                LEVEL_FLOATING
            } else {
                LEVEL_STATUS
            }
        } else {
            LEVEL_BACKSTOP
        };
        let mut behavior = NSWindowCollectionBehavior::IgnoresCycle;
        if b.sticky {
            behavior |= NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::Stationary;
        }
        if b.show_in_fullscreen {
            behavior |= NSWindowCollectionBehavior::FullScreenAuxiliary;
        }
        let wanted: HashSet<u32> = m
            .displays
            .iter()
            .filter(|d| {
                if b.display_main {
                    d.adid == 1
                } else {
                    b.displays & (1u32.wrapping_shl(d.adid - 1)) != 0
                }
            })
            .map(|d| d.adid)
            .collect();
        self.bars.retain(|adid, w| {
            let keep = wanted.contains(adid);
            if !keep {
                w.close();
            }
            keep
        });
        let shadow = b.shadow && b.background.color.a > 0.0;
        for d in m.displays.clone() {
            if !wanted.contains(&d.adid) {
                continue;
            }
            let mtm = self.mtm;
            let w = self
                .bars
                .entry(d.adid)
                .or_insert_with(|| Win::new(mtm, Owner::Bar(d.adid), d.frame));
            w.place(d.frame);
            // WindowServer blurs only behind what a SketchyBar window draws:
            // a transparent bar shows the desktop as it is.
            let blur = if b.background.color.a > 0.0 {
                b.blur_radius
            } else {
                0
            };
            w.style(level, blur, shadow, behavior);
            // The bar's own background.
            let key = (
                bg_key(&b.background),
                (d.frame.size.width.to_bits()) ^ d.frame.size.height.to_bits(),
            );
            if w.bg_key != Some(key) || m.bar_dirty {
                let mut bg = b.background.clone();
                bg.bounds = rect(
                    0.0,
                    -(bg.y_offset as f64),
                    d.frame.size.width,
                    d.frame.size.height,
                );
                let img = if bg.color.a > 0.0 || (bg.border_width > 0 && bg.border_color.a > 0.0) {
                    draw::background(&bg, d.frame.size, smoothing)
                } else {
                    None
                };
                w.bg.setFrame(rect(0.0, 0.0, d.frame.size.width, d.frame.size.height));
                set_contents(&w.bg, img.as_ref());
                w.bg_key = Some(key);
            }
            let hidden = d.hidden || !d.shown;
            let mut seen: HashSet<Id> = HashSet::new();
            for it in &m.items {
                if it.position == POS_POPUP {
                    continue;
                }
                let Some(Some(f)) = it.frames.get(d.adid as usize - 1) else {
                    continue;
                };
                seen.insert(it.id);
                let img = self.bitmaps.get(&it.id).map(|b| b.image.clone());
                w.item_layer(it.id, it.is_bracket(), *f);
                w.show(it.id, img.as_ref());
            }
            // Keep the layers in the model's order (later items on top),
            // touching the tree only when the order changed.
            let order: Vec<Id> = m
                .items
                .iter()
                .filter(|i| seen.contains(&i.id))
                .map(|i| i.id)
                .collect();
            if order != w.order {
                for &id in &order {
                    if let Some(l) = w.layers.get(&id) {
                        let parent = if m.by_id(id).is_some_and(|i| i.is_bracket()) {
                            &w.brackets
                        } else {
                            &w.items
                        };
                        parent.addSublayer(l);
                    }
                }
                w.order = order;
            }
            let contents = &mut w.contents;
            w.layers.retain(|id, l| {
                if seen.contains(id) {
                    true
                } else {
                    l.removeFromSuperlayer();
                    contents.remove(id);
                    false
                }
            });
            let key = (0u8, d.adid as u64);
            if hidden {
                w.panel.orderOut(None);
                self.shown.remove(&key);
            } else if !self.shown.contains(&key) {
                w.panel.orderFrontRegardless();
                self.shown.insert(key);
            }
        }

        // Popups.
        let open: Vec<Id> = m
            .items
            .iter()
            .filter(|i| {
                i.popup.drawing && i.popup.adid > 0 && !i.popup.items.is_empty() && i.drawing
            })
            .filter(|i| i.frames.iter().flatten().next().is_some())
            .map(|i| i.id)
            .collect();
        let shown = &mut self.shown;
        self.popups.retain(|id, w| {
            let keep = open.contains(id);
            if !keep {
                w.close();
                shown.remove(&(1, *id));
            }
            keep
        });
        for host in open {
            let Some(h) = m.by_id(host) else { continue };
            let p = h.popup.clone();
            let mtm = self.mtm;
            let w = self
                .popups
                .entry(host)
                .or_insert_with(|| Win::new(mtm, Owner::Popup(host), p.frame));
            w.place(p.frame);
            let level = if p.topmost {
                LEVEL_POPUP
            } else {
                LEVEL_BACKSTOP + 1
            };
            w.style(level, p.blur_radius, p.background.shadow.enabled, behavior);
            let key = (
                bg_key(&p.background),
                p.frame.size.width.to_bits() ^ p.frame.size.height.to_bits(),
            );
            if w.bg_key != Some(key) {
                let mut bg = p.background.clone();
                bg.bounds.origin = CGPoint { x: 0.0, y: 0.0 };
                let img = if p.background.enabled {
                    draw::background(&bg, p.frame.size, smoothing)
                } else {
                    None
                };
                w.bg.setFrame(rect(0.0, 0.0, p.frame.size.width, p.frame.size.height));
                set_contents(&w.bg, img.as_ref());
                w.bg_key = Some(key);
            }
            let mut seen: HashSet<Id> = HashSet::new();
            for &row in &p.items {
                let Some(it) = m.by_id(row) else { continue };
                let Some(f) = it.frames.get(p.adid as usize - 1).copied().flatten() else {
                    continue;
                };
                seen.insert(row);
                let img = self.bitmaps.get(&row).map(|b| b.image.clone());
                w.item_layer(row, it.is_bracket(), f);
                w.show(row, img.as_ref());
            }
            let contents = &mut w.contents;
            w.layers.retain(|id, l| {
                if seen.contains(id) {
                    true
                } else {
                    l.removeFromSuperlayer();
                    contents.remove(id);
                    false
                }
            });
            let key = (1u8, host);
            if !self.shown.contains(&key) {
                w.panel.orderFrontRegardless();
                self.shown.insert(key);
            }
        }
        m.bar_dirty = false;
        CATransaction::commit();
    }

    /// Everything gone (`--reload`).
    pub fn clear(&mut self) {
        for w in self.popups.values() {
            w.close();
        }
        self.popups.clear();
        for w in self.bars.values_mut() {
            for l in w.layers.values() {
                l.removeFromSuperlayer();
            }
            w.layers.clear();
            w.contents.clear();
            w.order.clear();
        }
        self.bitmaps.clear();
    }

    /// The popup (host id) whose window contains a global point.
    pub fn popup_at(&self, p: CGPoint) -> Option<Id> {
        self.popups
            .iter()
            .find(|(_, w)| rect_contains(w.frame, p))
            .map(|(id, _)| *id)
    }

    pub fn bar_at(&self, p: CGPoint) -> Option<u32> {
        self.bars
            .iter()
            .find(|(_, w)| rect_contains(w.frame, p))
            .map(|(a, _)| *a)
    }

    pub fn bar_frame(&self, adid: u32) -> Option<CGRect> {
        self.bars.get(&adid).map(|w| w.frame)
    }

    pub fn popup_frame(&self, host: Id) -> Option<CGRect> {
        self.popups.get(&host).map(|w| w.frame)
    }
}

fn bg_key(b: &crate::props::Background) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    use std::hash::{Hash, Hasher};
    (
        b.enabled,
        b.color.hex,
        b.border_color.hex,
        b.border_width,
        b.corner_radius,
        b.y_offset,
        b.x_offset,
    )
        .hash(&mut h);
    (
        b.bounds.size.height as u64,
        b.image.path.clone(),
        b.image.enabled,
    )
        .hash(&mut h);
    h.finish()
}

fn screen_id(s: &NSScreen) -> u32 {
    let desc = s.deviceDescription();
    let key = NSString::from_str("NSScreenNumber");
    // SAFETY: deviceDescription maps NSScreenNumber to an NSNumber.
    unsafe {
        let n: *mut AnyObject = msg_send![&*desc, objectForKey: &*key];
        if n.is_null() {
            return 0;
        }
        let v: u32 = msg_send![n, unsignedIntValue];
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A real NSEvent through the same message the views send: debug builds
    /// check its return type (the panic `cg_event` fixed).
    #[test]
    fn a_mouse_event_gives_its_cg_event() {
        let point = NSPoint::new(10.0, 20.0);
        // SAFETY: NSEvent's class constructor, its arguments typed as declared
        // (NSEventTypeMouseMoved is 5; no window, no graphics context).
        let e: Option<Retained<NSEvent>> = unsafe {
            msg_send![
                <NSEvent as objc2::ClassType>::class(),
                mouseEventWithType: 5usize,
                location: point,
                modifierFlags: 0usize,
                timestamp: 0.0f64,
                windowNumber: 0isize,
                context: std::ptr::null_mut::<AnyObject>(),
                eventNumber: 0isize,
                clickCount: 0isize,
                pressure: 0.0f32
            ]
        };
        let e = e.expect("an NSEvent");
        assert!(!cg_event(&e).is_null());
    }
}
