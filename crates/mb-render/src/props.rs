//! An item's parts, ported from SketchyBar: color.c, shadow.c, font.c,
//! text.c, image.c and background.c. Same fields, same arithmetic (the
//! integer truncations included), so the bar lays out to the pixel.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::CString;

use crate::ffi::*;
use crate::parse::{boolean, split1, to_float, to_int, to_u32, Rsp};

pub const POS_LEFT: u8 = b'l';
pub const POS_RIGHT: u8 = b'r';
pub const POS_CENTER: u8 = b'c';
pub const POS_CENTER_LEFT: u8 = b'q';
pub const POS_CENTER_RIGHT: u8 = b'e';
pub const POS_POPUP: u8 = b'p';
pub const POS_TOP: u8 = b't';
pub const POS_BOTTOM: u8 = b'b';

// ------------------------------------------------------------------ color

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    pub hex: u32,
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    pub fn new(hex: u32) -> Color {
        let mut c = Color {
            hex: 0,
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 0.0,
        };
        c.set_hex(hex);
        c
    }

    fn update_hex(&mut self) -> bool {
        let prev = self.hex;
        self.hex = (((self.a * 255.0) as u32) << 24)
            .wrapping_add(((self.r * 255.0) as u32) << 16)
            .wrapping_add(((self.g * 255.0) as u32) << 8)
            .wrapping_add((self.b * 255.0) as u32);
        prev != self.hex
    }

    pub fn set_hex(&mut self, hex: u32) -> bool {
        self.a = (((hex >> 24) & 0xff) as f32 / 255.0).clamp(0.0, 1.0);
        self.r = (((hex >> 16) & 0xff) as f32 / 255.0).clamp(0.0, 1.0);
        self.g = (((hex >> 8) & 0xff) as f32 / 255.0).clamp(0.0, 1.0);
        self.b = ((hex & 0xff) as f32 / 255.0).clamp(0.0, 1.0);
        self.update_hex()
    }

    /// `color.alpha=…` and friends.
    pub fn parse_sub(&mut self, rsp: &mut Rsp, prop: &str, value: &str) -> bool {
        match prop {
            "hex" => self.set_hex(to_u32(value)),
            "alpha" => {
                self.a = to_float(value).clamp(0.0, 1.0);
                self.update_hex()
            }
            "red" => {
                self.r = to_float(value).clamp(0.0, 1.0);
                self.update_hex()
            }
            "green" => {
                self.g = to_float(value).clamp(0.0, 1.0);
                self.update_hex()
            }
            "blue" => {
                self.b = to_float(value).clamp(0.0, 1.0);
                self.update_hex()
            }
            _ => {
                rsp.say(format!("[?] Color: Invalid property '{prop}'\n"));
                false
            }
        }
    }

    pub fn fill(&self, c: Ctx) {
        // SAFETY: c is a live context.
        unsafe {
            CGContextSetRGBFillColor(
                c.raw(),
                self.r as f64,
                self.g as f64,
                self.b as f64,
                self.a as f64,
            )
        }
    }

    pub fn stroke(&self, c: Ctx) {
        // SAFETY: c is a live context.
        unsafe {
            CGContextSetRGBStrokeColor(
                c.raw(),
                self.r as f64,
                self.g as f64,
                self.b as f64,
                self.a as f64,
            )
        }
    }
}

// ------------------------------------------------------------------ shadow

#[derive(Clone, Debug)]
pub struct Shadow {
    pub enabled: bool,
    pub angle: u32,
    pub distance: u32,
    pub offset: CGPoint,
    pub color: Color,
}

impl Default for Shadow {
    fn default() -> Shadow {
        let mut s = Shadow {
            enabled: false,
            angle: 30,
            distance: 5,
            offset: CGPoint { x: 0.0, y: 0.0 },
            color: Color::new(0xff000000),
        };
        s.update_offset();
        s
    }
}

impl Shadow {
    fn update_offset(&mut self) {
        let rad = self.angle as f64 * std::f64::consts::PI / 180.0;
        self.offset.x = self.distance as f64 * rad.cos();
        self.offset.y = -(self.distance as f64) * rad.sin();
    }

    pub fn bounds(&self, r: CGRect) -> CGRect {
        rect(
            r.origin.x + self.offset.x,
            r.origin.y + self.offset.y,
            r.size.width,
            r.size.height,
        )
    }

    pub fn parse_sub(&mut self, rsp: &mut Rsp, prop: &str, value: &str) -> bool {
        match prop {
            "drawing" => {
                let v = boolean(value, self.enabled);
                let changed = v != self.enabled;
                self.enabled = v;
                changed
            }
            "angle" => {
                let v = to_u32(value);
                let changed = v != self.angle;
                self.angle = v;
                self.update_offset();
                changed
            }
            "distance" => {
                let v = to_u32(value);
                let changed = v != self.distance;
                self.distance = v;
                self.update_offset();
                changed
            }
            "color" => {
                let changed = !self.enabled;
                self.enabled = true;
                self.color.set_hex(to_u32(value)) || changed
            }
            _ => {
                if let Some(("color", entry)) = split1(prop, '.') {
                    return self.color.parse_sub(rsp, entry, value);
                }
                rsp.say(format!("[!] Shadow: Invalid property '{prop}'\n"));
                false
            }
        }
    }
}

// ------------------------------------------------------------------ font

#[derive(Clone, Debug)]
pub struct Font {
    pub family: String,
    pub style: String,
    pub size: f32,
    pub features: Option<String>,
    pub ct: Option<Cf>,
}

impl Default for Font {
    fn default() -> Font {
        let mut f = Font {
            family: "Hack Nerd Font".into(),
            style: "Bold".into(),
            size: 14.0,
            features: None,
            ct: None,
        };
        f.create();
        f
    }
}

thread_local! {
    static FONTS: RefCell<HashMap<(String, String, u32, String), Cf>> = RefCell::new(HashMap::new());
}

/// OpenType tags SketchyBar knows, as (TrueType feature, selector).
fn truetype_feature(tag: &str) -> Option<(i32, i32)> {
    Some(match tag {
        "liga" => (1, 2),
        "dlig" => (1, 4),
        "tnum" => (6, 0),
        "pnum" => (6, 1),
        "smcp" => (37, 1),
        "c2sc" => (38, 1),
        "onum" => (21, 0),
        "lnum" => (21, 1),
        "afrc" => (11, 1),
        "frac" => (11, 2),
        "subs" => (10, 2),
        "sups" => (10, 1),
        "zero" => (14, 4),
        "swsh" => (36, 2),
        "cswh" => (36, 4),
        "calt" => (36, 0),
        "salt" => (35, 2),
        _ => {
            let n: i32 = tag.strip_prefix("ss")?.parse().ok()?;
            if (1..=20).contains(&n) {
                (35, 2 * n)
            } else {
                return None;
            }
        }
    })
}

/// Weight trait for a style name, for the system font standing in for SF Pro.
fn style_weight(style: &str) -> f64 {
    match style.to_ascii_lowercase().replace([' ', '-'], "").as_str() {
        "ultralight" => -0.8,
        "thin" => -0.6,
        "light" => -0.4,
        "medium" => 0.23,
        "semibold" => 0.3,
        "bold" => 0.4,
        "heavy" => 0.56,
        "black" => 0.62,
        _ => 0.0,
    }
}

fn create_ctfont(family: &str, style: &str, size: f32, features: Option<&str>) -> Cf {
    let fam = cfstr(family);
    let sty = cfstr(style);
    let sz = cfnum_f32(size);
    // SAFETY: CoreText calls on valid CF objects; every Create result is
    // owned by a Cf and released.
    unsafe {
        let attrs = cfdict(&[
            (kCTFontFamilyNameAttribute as CFTypeRef, fam.ptr()),
            (kCTFontStyleNameAttribute as CFTypeRef, sty.ptr()),
            (kCTFontSizeAttribute as CFTypeRef, sz.ptr()),
        ]);
        let mut desc =
            Cf::owned(CTFontDescriptorCreateWithAttributes(attrs.ptr() as _) as CFTypeRef)
                .expect("CTFontDescriptorCreateWithAttributes");
        let font = Cf::owned(
            CTFontCreateWithFontDescriptor(desc.ptr(), 0.0, std::ptr::null()) as CFTypeRef,
        )
        .expect("CTFontCreateWithFontDescriptor");
        // A family that is not installed: SF Pro is the system font, which
        // every Mac has under another name. Others fall back as CoreText picks.
        let got = Cf::owned(CTFontCopyFamilyName(font.ptr()) as CFTypeRef)
            .map(|s| string_of(s.ptr() as _))
            .unwrap_or_default();
        let installed = got.eq_ignore_ascii_case(family);
        if !installed && family.to_ascii_lowercase().starts_with("sf pro") {
            let base = Cf::owned(CTFontCreateUIFontForLanguage(
                kCTFontUIFontSystem,
                size as f64,
                std::ptr::null(),
            ) as CFTypeRef);
            if let Some(base) = base {
                let bdesc = Cf::owned(CTFontCopyFontDescriptor(base.ptr()) as CFTypeRef)
                    .expect("descriptor");
                let w = cfnum_f64(style_weight(style));
                let traits = cfdict(&[(kCTFontWeightTrait as CFTypeRef, w.ptr())]);
                let tattrs = cfdict(&[(kCTFontTraitsAttribute as CFTypeRef, traits.ptr())]);
                desc = Cf::owned(CTFontDescriptorCreateCopyWithAttributes(
                    bdesc.ptr(),
                    tattrs.ptr() as _,
                ) as CFTypeRef)
                .unwrap_or(bdesc);
            }
        } else if features.is_none() {
            return font;
        }
        for feature in features.unwrap_or("").split(',').filter(|f| !f.is_empty()) {
            let pair = if let Some((a, b)) = feature.split_once(':') {
                match (a.trim().parse::<i32>(), b.trim().parse::<i32>()) {
                    (Ok(a), Ok(b)) => Some((a, b)),
                    _ => None,
                }
            } else if feature.len() == 4 {
                truetype_feature(feature)
            } else {
                None
            };
            if let Some((t, s)) = pair {
                let (t, s) = (cfnum_i32(t), cfnum_i32(s));
                if let Some(d) = Cf::owned(CTFontDescriptorCreateCopyWithFeature(
                    desc.ptr(),
                    t.ptr(),
                    s.ptr(),
                ) as CFTypeRef)
                {
                    desc = d;
                }
            }
        }
        Cf::owned(
            CTFontCreateWithFontDescriptor(desc.ptr(), size as f64, std::ptr::null()) as CFTypeRef,
        )
        .unwrap_or(font)
    }
}

impl Font {
    /// `font_create_ctfont`, memoized: thirty items share three fonts.
    pub fn create(&mut self) {
        let key = (
            self.family.clone(),
            self.style.clone(),
            self.size.to_bits(),
            self.features.clone().unwrap_or_default(),
        );
        let ct = FONTS.with(|m| {
            m.borrow_mut()
                .entry(key)
                .or_insert_with(|| {
                    create_ctfont(
                        &self.family,
                        &self.style,
                        self.size,
                        self.features.as_deref(),
                    )
                })
                .clone()
        });
        self.ct = Some(ct);
    }

    /// `font_set`: "Family:Style:Size" (missing parts empty, size 10).
    pub fn set(&mut self, spec: &str) -> bool {
        let mut parts = spec.splitn(3, ':');
        let family = parts
            .next()
            .unwrap_or("")
            .chars()
            .take(254)
            .collect::<String>();
        let style = parts
            .next()
            .unwrap_or("")
            .chars()
            .take(254)
            .collect::<String>();
        let size = parts.next().map(to_float_prefix).unwrap_or(10.0);
        let mut change = self.family != family;
        self.family = family;
        change |= self.style != style;
        self.style = style;
        change |= self.size != size;
        self.size = size;
        change
    }

    pub fn parse_sub(&mut self, rsp: &mut Rsp, prop: &str, value: &str) -> bool {
        match prop {
            "size" => {
                let v = to_float(value);
                let c = self.size != v;
                self.size = v;
                c
            }
            "family" => {
                let c = self.family != value;
                self.family = value.into();
                c
            }
            "style" => {
                let c = self.style != value;
                self.style = value.into();
                c
            }
            "features" => {
                let c = self.features.as_deref() != Some(value);
                self.features = Some(value.into());
                c
            }
            _ => {
                rsp.say(format!("[!] Text: Invalid property '{prop}'\n"));
                false
            }
        }
    }
}

/// sscanf's `%f` after "Family:Style:": the float at the start, else 10.
fn to_float_prefix(s: &str) -> f32 {
    let t = s.trim_start();
    if t.is_empty()
        || !(t.as_bytes()[0].is_ascii_digit() || matches!(t.as_bytes()[0], b'.' | b'-' | b'+'))
    {
        return 10.0;
    }
    to_float(t)
}

// ------------------------------------------------------------------ text

#[derive(Clone, Debug)]
pub struct Line {
    pub ct: Cf,
    pub ascent: f64,
    pub descent: f64,
}

#[derive(Clone, Debug)]
pub struct Text {
    pub highlight: bool,
    pub drawing: bool,
    pub has_const_width: bool,
    pub align: u8,
    pub string: String,
    pub y_offset: i32,
    pub padding_left: i32,
    pub padding_right: i32,
    pub custom_width: u32,
    pub max_chars: u32,
    pub scroll_duration: u32,
    pub scroll: f32,
    pub width: f32,
    pub bounds: CGRect,
    pub font: Font,
    pub line: Option<Line>,
    pub color: Color,
    pub highlight_color: Color,
    pub shadow: Shadow,
    pub background: Background,
}

impl Default for Text {
    fn default() -> Text {
        let mut t = Text {
            highlight: false,
            drawing: true,
            has_const_width: false,
            align: POS_LEFT,
            string: String::new(),
            y_offset: 0,
            padding_left: 0,
            padding_right: 0,
            custom_width: 0,
            max_chars: 0,
            scroll_duration: 100,
            scroll: 0.0,
            width: 0.0,
            bounds: rect(0.0, 0.0, 0.0, 0.0),
            font: Font::default(),
            line: None,
            color: Color::new(0xffffffff),
            highlight_color: Color::new(0xff000000),
            shadow: Shadow::default(),
            background: Background::default(),
        };
        t.prepare_line();
        t
    }
}

fn make_line(font: &Cf, s: &str) -> Cf {
    let string = cfstr(s);
    // SAFETY: valid CF objects; results owned.
    unsafe {
        let attrs = cfdict(&[
            (kCTFontAttributeName as CFTypeRef, font.ptr()),
            (
                kCTForegroundColorFromContextAttributeName as CFTypeRef,
                kCFBooleanTrue,
            ),
        ]);
        let attr = Cf::owned(CFAttributedStringCreate(
            std::ptr::null(),
            string.ptr() as _,
            attrs.ptr() as _,
        ))
        .expect("CFAttributedStringCreate");
        Cf::owned(CTLineCreateWithAttributedString(attr.ptr()) as CFTypeRef)
            .expect("CTLineCreateWithAttributedString")
    }
}

impl Text {
    /// `text_prepare_line`: the CTLine and its rounded glyph bounds.
    pub fn prepare_line(&mut self) {
        if self.font.ct.is_none() {
            self.font.create();
        }
        let font = self.font.ct.clone().expect("font");
        let line = make_line(&font, &self.string);
        let (mut ascent, mut descent) = (0.0, 0.0);
        // SAFETY: line is a live CTLine.
        let b = unsafe {
            CTLineGetTypographicBounds(line.ptr(), &mut ascent, &mut descent, std::ptr::null_mut());
            CTLineGetBoundsWithOptions(line.ptr(), kCTLineBoundsUseGlyphPathBounds)
        };
        self.bounds.size.width = ((b.size.width + 1.5) as u32) as f64;
        self.bounds.size.height = ((b.size.height + 1.5) as u32) as f64;
        self.bounds.origin.x = ((b.origin.x + 0.5) as i32) as f64;
        self.bounds.origin.y = ((b.origin.y + 0.5) as i32) as f64;
        self.width = self.bounds.size.width as f32;
        self.line = Some(Line {
            ct: line,
            ascent,
            descent,
        });
        if self.max_chars > 0 {
            let cut: String = self.string.chars().take(self.max_chars as usize).collect();
            let l = make_line(&font, &cut);
            // SAFETY: as above.
            let b = unsafe { CTLineGetBoundsWithOptions(l.ptr(), kCTLineBoundsUseGlyphPathBounds) };
            self.width = ((b.size.width + 1.5) as u32) as f32;
        }
    }

    pub fn set_string(&mut self, s: &str, forced: bool) -> bool {
        if !forced && self.string == s {
            return false;
        }
        self.string = s.to_string();
        self.prepare_line();
        true
    }

    /// The parts a new item takes from `--default`: font family, style and
    /// size (not its features) and the string.
    pub fn copy_from(&mut self, src: &Text) {
        self.font.family = src.font.family.clone();
        self.font.style = src.font.style.clone();
        self.font.size = src.font.size;
        self.font.features = None;
        self.font.create();
        self.string = src.string.clone();
        self.prepare_line();
    }

    pub fn get_length(&self, override_: bool) -> u32 {
        if !self.drawing {
            return 0;
        }
        let len = (self.width + self.padding_left as f32 + self.padding_right as f32) as i32;
        if (!self.has_const_width || override_)
            && self.background.enabled
            && self.background.image.enabled
        {
            let w = self.background.image.get_size().width;
            if w > len as f64 {
                return w as u32;
            }
        }
        if self.has_const_width && !override_ {
            return self.custom_width;
        }
        len.max(0) as u32
    }

    pub fn get_height(&self) -> u32 {
        if self.drawing {
            self.bounds.size.height as u32
        } else {
            0
        }
    }

    pub fn calculate_bounds(&mut self, x: u32, y: u32) {
        self.bounds.origin.x = if self.align == POS_CENTER && self.has_const_width {
            (x as i32 + (self.custom_width as i32 - self.get_length(true) as i32) / 2) as f64
        } else if self.align == POS_RIGHT && self.has_const_width {
            (x as i32 + self.custom_width as i32 - self.get_length(true) as i32) as f64
        } else {
            x as f64
        };
        let (a, d) = self
            .line
            .as_ref()
            .map(|l| (l.ascent, l.descent))
            .unwrap_or((0.0, 0.0));
        self.bounds.origin.y = ((y as f64 - (a - d) / 2.0) as i64 as u32) as f64;
        if self.background.enabled {
            let h = if self.background.overrides_height {
                self.background.bounds.size.height as u32
            } else {
                self.bounds.size.height as u32
            };
            let len = self.get_length(false);
            self.background.calculate_bounds(x, y, len, h);
        }
    }

    pub fn draw(&self, c: Ctx) {
        if !self.drawing {
            return;
        }
        if self.background.enabled {
            self.background.draw(c);
        }
        let Some(line) = &self.line else { return };
        // SAFETY: c is a live context, line a live CTLine.
        unsafe {
            CGContextSaveGState(c.raw());
            if self.max_chars > 0 {
                let p = CGPathCreateMutable();
                let mut b = self.bounds;
                b.size.width = self.width as f64;
                b.origin.x += self.padding_left as f64;
                b.origin.y = -9999.0;
                b.size.height = 2.0 * 9999.0;
                CGPathAddRect(p, std::ptr::null(), b);
                CGContextAddPath(c.raw(), p);
                CGContextClip(c.raw());
                CGPathRelease(p);
            }
            if self.shadow.enabled {
                self.shadow.color.fill(c);
                let b = self.shadow.bounds(self.bounds);
                CGContextSetTextPosition(
                    c.raw(),
                    b.origin.x + self.padding_left as f64,
                    b.origin.y + self.y_offset as f64,
                );
                CTLineDraw(line.ct.ptr(), c.raw());
            }
            let color = if self.highlight {
                self.highlight_color
            } else {
                self.color
            };
            color.fill(c);
            CGContextSetTextPosition(
                c.raw(),
                self.bounds.origin.x + self.padding_left as f64 - self.scroll as f64,
                self.bounds.origin.y + self.y_offset as f64,
            );
            CTLineDraw(line.ct.ptr(), c.raw());
            CGContextRestoreGState(c.raw());
        }
    }

    /// `text_parse_sub_domain` (animations are routed before this).
    pub fn parse_sub(&mut self, rsp: &mut Rsp, prop: &str, value: &str) -> bool {
        match prop {
            "color" => self.color.set_hex(to_u32(value)),
            "highlight" => {
                let h = boolean(value, self.highlight);
                let c = h != self.highlight;
                self.highlight = h;
                c
            }
            "font" => {
                let c = self.font.set(value);
                self.font.create();
                self.prepare_line();
                c
            }
            "highlight_color" => self.highlight_color.set_hex(to_u32(value)),
            "padding_left" => set(&mut self.padding_left, to_int(value)),
            "padding_right" => set(&mut self.padding_right, to_int(value)),
            "y_offset" => set(&mut self.y_offset, to_int(value)),
            "scroll_duration" => {
                let d = to_int(value);
                if d >= 0 {
                    self.scroll_duration = d as u32;
                }
                false
            }
            "width" => {
                if value == "dynamic" {
                    let c = self.has_const_width;
                    self.has_const_width = false;
                    c
                } else {
                    self.set_width(to_int(value))
                }
            }
            "drawing" => {
                let d = boolean(value, self.drawing);
                let c = d != self.drawing;
                self.drawing = d;
                c
            }
            "align" => {
                let a = value.as_bytes().first().copied().unwrap_or(0);
                let c = a != self.align;
                self.align = a;
                c
            }
            "string" => self.set_string(value, false),
            "max_chars" => {
                let m = to_u32(value);
                if m == self.max_chars {
                    return false;
                }
                self.max_chars = m;
                self.prepare_line();
                self.string.chars().count() as u32 > m
            }
            _ => {
                let Some((sub, entry)) = split1(prop, '.') else {
                    rsp.say(format!("[!] Text: Invalid property '{prop}'\n"));
                    return false;
                };
                match sub {
                    "background" => self.background.parse_sub(rsp, entry, value),
                    "shadow" => self.shadow.parse_sub(rsp, entry, value),
                    "font" => {
                        let c = self.font.parse_sub(rsp, entry, value);
                        if c {
                            self.font.create();
                            self.prepare_line();
                        }
                        c
                    }
                    "color" => self.color.parse_sub(rsp, entry, value),
                    "highlight_color" => self.highlight_color.parse_sub(rsp, entry, value),
                    _ => {
                        rsp.say(format!("[!] Text: Invalid subdomain '{sub}' \n"));
                        false
                    }
                }
            }
        }
    }

    pub fn set_width(&mut self, width: i32) -> bool {
        if width < 0 {
            let prev = self.has_const_width;
            self.has_const_width = false;
            return prev;
        }
        if self.custom_width == width as u32 && self.has_const_width {
            return false;
        }
        self.custom_width = width as u32;
        self.has_const_width = true;
        true
    }
}

pub fn set<T: PartialEq>(field: &mut T, v: T) -> bool {
    if *field == v {
        return false;
    }
    *field = v;
    true
}

// ------------------------------------------------------------------ image

thread_local! {
    /// Decoded images by path, checked against the file's size and mtime:
    /// clawd swaps sprite frames many times a second.
    static IMAGES: RefCell<HashMap<String, (i64, i64, Cf)>> = RefCell::new(HashMap::new());
}

fn load_image_file(path: &str) -> Option<Cf> {
    let meta = std::fs::metadata(path).ok()?;
    if meta.is_dir() {
        return None;
    }
    use std::os::unix::fs::MetadataExt;
    let (size, mtime) = (
        meta.len() as i64,
        meta.mtime() * 1_000_000_000 + meta.mtime_nsec(),
    );
    if let Some(img) = IMAGES.with(|m| {
        m.borrow()
            .get(path)
            .filter(|(s, t, _)| *s == size && *t == mtime)
            .map(|(_, _, i)| i.clone())
    }) {
        return Some(img);
    }
    let cpath = CString::new(path).ok()?;
    // SAFETY: CoreGraphics decoders over a file data provider; results owned.
    let img = unsafe {
        let dp = CGDataProviderCreateWithFilename(cpath.as_ptr());
        if dp.is_null() {
            return None;
        }
        let i = if path.ends_with(".png") {
            CGImageCreateWithPNGDataProvider(dp, std::ptr::null(), false, kCGRenderingIntentDefault)
        } else {
            CGImageCreateWithJPEGDataProvider(
                dp,
                std::ptr::null(),
                false,
                kCGRenderingIntentDefault,
            )
        };
        CGDataProviderRelease(dp);
        Cf::owned(i as CFTypeRef)?
    };
    IMAGES.with(|m| {
        let mut m = m.borrow_mut();
        if m.len() > 512 {
            m.clear();
        }
        m.insert(path.to_string(), (size, mtime, img.clone()));
    });
    Some(img)
}

pub fn resolve_path(p: &str) -> String {
    if let Some(rest) = p.strip_prefix('~') {
        format!("{}{}", std::env::var("HOME").unwrap_or_default(), rest)
    } else {
        p.to_string()
    }
}

#[derive(Clone, Debug)]
pub struct Image {
    pub enabled: bool,
    pub image: Option<Cf>,
    pub bounds: CGRect,
    pub size: CGSize,
    pub scale: f32,
    pub path: Option<String>,
    pub corner_radius: u32,
    pub border_width: f32,
    pub border_color: Color,
    pub y_offset: i32,
    pub padding_left: i32,
    pub padding_right: i32,
    pub shadow: Shadow,
}

impl Default for Image {
    fn default() -> Image {
        Image {
            enabled: false,
            image: None,
            bounds: rect(0.0, 0.0, 0.0, 0.0),
            size: CGSize {
                width: 0.0,
                height: 0.0,
            },
            scale: 1.0,
            path: None,
            corner_radius: 0,
            border_width: 0.0,
            border_color: Color::new(0xcccccccc),
            y_offset: 0,
            padding_left: 0,
            padding_right: 0,
            shadow: Shadow::default(),
        }
    }
}

impl Image {
    /// `image_load`: a PNG or JPEG file. App icons, space captures and media
    /// artwork (`app.…`, `space.…`, `media.artwork`) are not supported.
    pub fn load(&mut self, rsp: &mut Rsp, path: &str) -> bool {
        self.path = Some(path.to_string());
        let res = resolve_path(path);
        if res.is_empty() {
            self.image = None;
            return false;
        }
        if path.starts_with("app.") || path.starts_with("space.") || path == "media.artwork" {
            rsp.say(format!(
                "[!] Image: '{path}' is not supported by this bar\n"
            ));
            return false;
        }
        if !std::path::Path::new(&res).exists() {
            rsp.say(format!("[!] Image: File '{res}' not found\n"));
            return false;
        }
        let Some(img) = load_image_file(&res) else {
            rsp.say(format!("Could not open image file at: {res}\n"));
            return true;
        };
        // SAFETY: img is a live CGImage.
        let (w, h) = unsafe {
            (
                CGImageGetWidth(img.ptr() as _) as f64,
                CGImageGetHeight(img.ptr() as _) as f64,
            )
        };
        let same = self.image.as_ref().map(|i| i.ptr()) == Some(img.ptr())
            && self.size.width == w
            && self.size.height == h;
        self.size = CGSize {
            width: w,
            height: h,
        };
        self.bounds.size = CGSize {
            width: w * self.scale as f64,
            height: h * self.scale as f64,
        };
        self.image = Some(img);
        let was = self.enabled;
        self.enabled = true;
        !same || !was
    }

    pub fn set_scale(&mut self, scale: f32) -> bool {
        if scale == self.scale {
            return false;
        }
        self.scale = scale;
        self.bounds.size = CGSize {
            width: self.size.width * scale as f64,
            height: self.size.height * scale as f64,
        };
        true
    }

    pub fn get_size(&self) -> CGSize {
        CGSize {
            width: self.bounds.size.width
                + self.padding_left as f64
                + self.padding_right as f64
                + if self.shadow.enabled {
                    self.shadow.offset.x
                } else {
                    0.0
                },
            height: self.bounds.size.height + 2.0 * self.y_offset.unsigned_abs() as f64,
        }
    }

    pub fn calculate_bounds(&mut self, x: u32, y: u32) {
        self.bounds.origin.x = (x as i64 + self.padding_left as i64) as u32 as f64;
        self.bounds.origin.y = y as f64 - self.bounds.size.height / 2.0 + self.y_offset as f64;
    }

    pub fn draw(&self, c: Ctx) {
        let Some(img) = &self.image else { return };
        let cr = self.corner_radius as f64;
        // SAFETY: c is a live context, img a live CGImage.
        unsafe {
            if self.shadow.enabled {
                CGContextSaveGState(c.raw());
                let sb = self.shadow.bounds(self.bounds);
                self.shadow.color.fill(c);
                let p = CGPathCreateMutable();
                CGPathAddRoundedRect(p, std::ptr::null(), sb, cr, cr);
                CGContextAddPath(c.raw(), p);
                CGContextDrawPath(c.raw(), kCGPathFillStroke);
                CGPathRelease(p);
                CGContextRestoreGState(c.raw());
            }
            CGContextSaveGState(c.raw());
            let rounded = self.bounds.size.height > 2.0 * cr && self.bounds.size.width > 2.0 * cr;
            if rounded {
                let p = CGPathCreateMutable();
                CGPathAddRoundedRect(p, std::ptr::null(), self.bounds, cr, cr);
                CGContextAddPath(c.raw(), p);
                CGContextClip(c.raw());
                CGPathRelease(p);
            }
            CGContextDrawImage(c.raw(), self.bounds, img.ptr() as _);
            if rounded {
                CGContextSetLineWidth(c.raw(), 2.0 * self.border_width as f64);
                self.border_color.stroke(c);
                CGContextSetRGBFillColor(c.raw(), 0.0, 0.0, 0.0, 0.0);
                let p = CGPathCreateMutable();
                CGPathAddRoundedRect(p, std::ptr::null(), self.bounds, cr, cr);
                CGContextAddPath(c.raw(), p);
                CGContextDrawPath(c.raw(), kCGPathFillStroke);
                CGPathRelease(p);
            }
            CGContextRestoreGState(c.raw());
        }
    }

    pub fn parse_sub(&mut self, rsp: &mut Rsp, prop: &str, value: &str) -> bool {
        match prop {
            "string" => self.load(rsp, value),
            "drawing" => {
                let e = boolean(value, self.enabled);
                let c = e != self.enabled;
                self.enabled = e;
                c
            }
            "scale" => self.set_scale(to_float(value)),
            "corner_radius" => set(&mut self.corner_radius, to_u32(value)),
            "padding_left" => set(&mut self.padding_left, to_int(value)),
            "padding_right" => set(&mut self.padding_right, to_int(value)),
            "y_offset" => set(&mut self.y_offset, to_int(value)),
            "border_width" => set(&mut self.border_width, to_float(value)),
            "border_color" => self.border_color.set_hex(to_u32(value)),
            _ => match split1(prop, '.') {
                Some(("border_color", e)) => self.border_color.parse_sub(rsp, e, value),
                Some(("shadow", e)) => self.shadow.parse_sub(rsp, e, value),
                Some(_) => {
                    rsp.say(format!("[?] Image: Invalid subdomain: {prop} \n"));
                    false
                }
                None => {
                    rsp.say(format!("[?] Image: Unknown property: {prop} \n"));
                    false
                }
            },
        }
    }
}

// ------------------------------------------------------------------ background

#[derive(Clone, Debug)]
pub struct Background {
    pub enabled: bool,
    pub clip: f32,
    pub overrides_height: bool,
    pub padding_left: i32,
    pub padding_right: i32,
    pub x_offset: i32,
    pub y_offset: i32,
    pub border_width: u32,
    pub corner_radius: u32,
    pub bounds: CGRect,
    pub image: Image,
    pub shadow: Shadow,
    pub color: Color,
    pub border_color: Color,
}

impl Default for Background {
    fn default() -> Background {
        Background {
            enabled: false,
            clip: 0.0,
            overrides_height: false,
            padding_left: 0,
            padding_right: 0,
            x_offset: 0,
            y_offset: 0,
            border_width: 0,
            corner_radius: 0,
            bounds: rect(0.0, 0.0, 0.0, 0.0),
            image: Image::default(),
            shadow: Shadow::default(),
            color: Color::new(0),
            border_color: Color::new(0),
        }
    }
}

impl Background {
    pub fn set_height(&mut self, h: u32) -> bool {
        if self.bounds.size.height == h as f64 {
            return false;
        }
        self.bounds.size.height = h as f64;
        self.overrides_height = h != 0;
        true
    }

    pub fn set_color(&mut self, hex: u32) -> bool {
        let changed = !self.enabled;
        self.enabled = true;
        self.color.set_hex(hex) || changed
    }

    /// Steady state of `background_calculate_bounds` (SketchyBar centres with
    /// the height of the previous pass, which equals this one after the first).
    pub fn calculate_bounds(&mut self, x: u32, y: u32, width: u32, height: u32) {
        self.bounds.origin.x = x as f64;
        self.bounds.origin.y = y as f64 - height as f64 / 2.0;
        self.bounds.size.width = width as f64;
        self.bounds.size.height = height as f64;
        if self.image.enabled {
            self.image.calculate_bounds(x, y);
        }
    }

    pub fn draw(&self, c: Ctx) {
        if !self.enabled {
            return;
        }
        if (self.border_color.a == 0.0 || self.border_width == 0)
            && self.color.a == 0.0
            && !self.shadow.enabled
            && !self.image.enabled
        {
            return;
        }
        let mut b = self.bounds;
        b.origin.x += self.x_offset as f64;
        b.origin.y += self.y_offset as f64;
        if self.shadow.enabled {
            let sb = self.shadow.bounds(b);
            draw_rect(
                c,
                sb,
                &self.shadow.color,
                self.corner_radius,
                self.border_width,
                Some(&self.shadow.color),
            );
        }
        draw_rect(
            c,
            b,
            &self.color,
            self.corner_radius,
            self.border_width,
            Some(&self.border_color),
        );
        if self.image.enabled {
            self.image.draw(c);
        }
    }

    pub fn parse_sub(&mut self, rsp: &mut Rsp, prop: &str, value: &str) -> bool {
        match prop {
            "drawing" => {
                let e = boolean(value, self.enabled);
                let c = e != self.enabled;
                self.enabled = e;
                c
            }
            "clip" => {
                let v = to_float(value);
                let c = v != self.clip;
                self.clip = v;
                if v > 0.0 {
                    self.enabled = true;
                }
                c
            }
            "height" => self.set_height(to_int(value) as u32),
            "corner_radius" => set(&mut self.corner_radius, to_int(value) as u32),
            "border_width" => set(&mut self.border_width, to_int(value) as u32),
            "color" => self.set_color(to_u32(value)),
            "border_color" => self.border_color.set_hex(to_u32(value)),
            "padding_left" => set(&mut self.padding_left, to_int(value)),
            "padding_right" => set(&mut self.padding_right, to_int(value)),
            "x_offset" => set(&mut self.x_offset, to_int(value)),
            "y_offset" => set(&mut self.y_offset, to_int(value)),
            "image" => self.image.load(rsp, value),
            _ => match split1(prop, '.') {
                Some(("shadow", e)) => self.shadow.parse_sub(rsp, e, value),
                Some(("image", e)) => self.image.parse_sub(rsp, e, value),
                Some(("color", e)) => self.color.parse_sub(rsp, e, value),
                Some(("border_color", e)) => self.border_color.parse_sub(rsp, e, value),
                Some((sub, _)) => {
                    rsp.say(format!("[!] Background: Invalid subdomain '{sub}'\n"));
                    false
                }
                None => {
                    rsp.say(format!("[!] Background: Invalid property '{prop}'\n"));
                    false
                }
            },
        }
    }
}

fn draw_rect(
    c: Ctx,
    region: CGRect,
    fill: &Color,
    corner_radius: u32,
    line_width: u32,
    stroke: Option<&Color>,
) {
    // SAFETY: c is a live context; the path is created and released here.
    unsafe {
        CGContextSetLineWidth(c.raw(), line_width as f64);
        if let Some(s) = stroke {
            s.stroke(c);
        }
        fill.fill(c);
        let p = CGPathCreateMutable();
        let inset = rect_inset(region, line_width as f64 / 2.0, line_width as f64 / 2.0);
        let mut cr = corner_radius as f64;
        if cr > inset.size.height / 2.0 || cr > inset.size.width / 2.0 {
            cr = if inset.size.height > inset.size.width {
                inset.size.width / 2.0
            } else {
                inset.size.height / 2.0
            };
            // corner_radius is a uint32_t in SketchyBar: the half is truncated.
            cr = (cr as u32) as f64;
        }
        CGPathAddRoundedRect(p, std::ptr::null(), inset, cr, cr);
        CGContextAddPath(c.raw(), p);
        CGContextDrawPath(c.raw(), kCGPathFillStroke);
        CGPathRelease(p);
    }
}
