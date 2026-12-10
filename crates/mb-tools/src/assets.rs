//! clawd/tools/gen-readme-assets.py of 0.3.0: the README's pictures, drawn
//! from the widget's own sprite art (mb-clawd), so they can never drift from
//! the mascot the widget draws: run it again after changing the sprite.
//!
//!   cargo xtask readme-assets [--out DIR]     default: clawd/assets
//!
//!   clawd.png   the herd strip: one clawd per session, badges and all
//!   states.png  labelled reference: working / waiting / idle / error
//!   demo.gif    the same herd animated: a prompt lands, agents spawn, one asks
//!
//! Every image is drawn on an opaque dark card, so a near-white mascot stays
//! visible on GitHub's light theme as well as its dark one. Shapes and
//! compositing follow Pillow's (what the Python drew with); text is
//! rasterised by ab_glyph from the same font file.
use std::path::{Path, PathBuf};

use ab_glyph::{Font, FontVec, PxScale, ScaleFont};
use mb_clawd::frames;

// The palette the README documents as the example theme: orange at work, gray
// asleep, near-white when it needs you.
const WORK: &str = "ef7139";
const IDLE: &str = "888888";
const WAIT: &str = "f5f5f7";
const DEAD: &str = "7b7d7b";

type Rgba = [u8; 4];
const CLEAR: Rgba = [0, 0, 0, 0];
const CARD: Rgba = [28, 28, 30, 255]; // graphite card, ~ the bar's frosted box
const EDGE: Rgba = [72, 72, 74, 255]; // subtle gray border
const ALARM: Rgba = [217, 119, 87, 255]; // Claude orange: the "come back to me" border
const TEXT: Rgba = [245, 245, 247, 255];
const MUTED: Rgba = [152, 152, 157, 255];

// Sprite art is 72x48; every use upscales it by a whole number so the pixels
// stay square-edged instead of going soft.
const BIG: usize = 3; // 216x144 for the strip
const SMALL: usize = 2; // 144x96 for the state cards

/// The first of these that loads, as the Python looked them up.
fn font_paths() -> Vec<PathBuf> {
    let home = std::env::var("HOME").unwrap_or_default();
    vec![
        Path::new(&home).join("Library/Fonts/HackNerdFont-Bold.ttf"),
        "/System/Library/Fonts/SFNSMono.ttf".into(),
        "/System/Library/Fonts/Menlo.ttc".into(),
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono-Bold.ttf".into(),
    ]
}

fn load_font() -> Option<FontVec> {
    for p in font_paths() {
        if let Ok(data) = std::fs::read(&p) {
            if let Ok(f) = FontVec::try_from_vec_and_index(data, 0) {
                return Some(f);
            }
        }
    }
    None
}

/// An RGBA picture, straight (not premultiplied) alpha, as Pillow keeps one.
#[derive(Clone, PartialEq)]
struct Canvas {
    w: usize,
    h: usize,
    px: Vec<u8>,
}

/// Pillow's DIV255: a/255 rounded, in integers.
fn div255(a: u32) -> u8 {
    let t = a + 128;
    (((t >> 8) + t) >> 8) as u8
}

impl Canvas {
    fn new(w: usize, h: usize, fill: Rgba) -> Self {
        let mut px = Vec::with_capacity(w * h * 4);
        for _ in 0..w * h {
            px.extend_from_slice(&fill);
        }
        Canvas { w, h, px }
    }

    fn from_rgba(w: usize, h: usize, px: Vec<u8>) -> Self {
        Canvas { w, h, px }
    }

    fn put(&mut self, x: usize, y: usize, c: Rgba) {
        let i = (y * self.w + x) * 4;
        self.px[i..i + 4].copy_from_slice(&c);
    }

    /// Image.resize(…, NEAREST) by a whole factor.
    fn scaled(&self, k: usize) -> Canvas {
        let (w, h) = (self.w * k, self.h * k);
        let mut out = Canvas::new(w, h, CLEAR);
        for y in 0..h {
            for x in 0..w {
                let i = ((y / k) * self.w + x / k) * 4;
                let c = [self.px[i], self.px[i + 1], self.px[i + 2], self.px[i + 3]];
                out.put(x, y, c);
            }
        }
        out
    }

    /// Image.alpha_composite(src, (x, y)): `src` over this picture.
    fn composite(&mut self, src: &Canvas, x: i64, y: i64) {
        for sy in 0..src.h {
            let dy = y + sy as i64;
            if dy < 0 || dy >= self.h as i64 {
                continue;
            }
            for sx in 0..src.w {
                let dx = x + sx as i64;
                if dx < 0 || dx >= self.w as i64 {
                    continue;
                }
                let si = (sy * src.w + sx) * 4;
                let di = (dy as usize * self.w + dx as usize) * 4;
                let s = &src.px[si..si + 4];
                let sa = s[3] as u32;
                if sa == 0 {
                    continue;
                }
                if sa == 255 {
                    self.px[di..di + 4].copy_from_slice(s);
                    continue;
                }
                // Pillow's ImagingAlphaComposite, in floats.
                let d = &self.px[di..di + 4];
                let (sa, da) = (sa as f32 / 255.0, d[3] as f32 / 255.0);
                let oa = sa + da * (1.0 - sa);
                let mut o = [0u8; 4];
                for c in 0..3 {
                    let v = (s[c] as f32 * sa + d[c] as f32 * da * (1.0 - sa)) / oa;
                    o[c] = v.round().clamp(0.0, 255.0) as u8;
                }
                o[3] = (oa * 255.0).round() as u8;
                self.px[di..di + 4].copy_from_slice(&o);
            }
        }
    }

    /// ImageDraw's ink through an antialiased mask (0..=255), per channel.
    fn blend(&mut self, x: i64, y: i64, mask: u8, ink: Rgba) {
        if mask == 0 || x < 0 || y < 0 || x >= self.w as i64 || y >= self.h as i64 {
            return;
        }
        let i = (y as usize * self.w + x as usize) * 4;
        if mask == 255 {
            self.px[i..i + 4].copy_from_slice(&ink);
            return;
        }
        let m = mask as u32;
        for (d, &k) in self.px[i..i + 4].iter_mut().zip(&ink) {
            *d = div255(*d as u32 * (255 - m) + k as u32 * m);
        }
    }
}

/// Pillow's quarter_* (libImaging/Draw.c): the top right quarter of an
/// ellipse with semi-axes `a`, `b`, as integer points on a grid of step 2.
struct Quarter {
    a2: i64,
    b2: i64,
    a2b2: i64,
    cx: i32,
    cy: i32,
    ex: i32,
    ey: i32,
    finished: bool,
}

impl Quarter {
    fn new(a: i32, b: i32) -> Self {
        let (a2, b2) = (a as i64 * a as i64, b as i64 * b as i64);
        Quarter {
            a2,
            b2,
            a2b2: a2 * b2,
            cx: a,
            cy: b % 2,
            ex: a % 2,
            ey: b,
            finished: a < 0 || b < 0,
        }
    }

    /// How far a point is off the curve: the ellipse equation, absolute.
    fn delta(&self, x: i64, y: i64) -> i64 {
        (self.a2 * y * y + self.b2 * x * x - self.a2b2).abs()
    }

    fn next(&mut self) -> Option<(i32, i32)> {
        if self.finished {
            return None;
        }
        let ret = (self.cx, self.cy);
        if self.cx == self.ex && self.cy == self.ey {
            self.finished = true;
        } else {
            let (mut nx, mut ny) = (self.cx, self.cy + 2);
            let mut nd = self.delta(nx as i64, ny as i64);
            if nx > 1 {
                let d = self.delta(self.cx as i64 - 2, self.cy as i64 + 2);
                if nd > d {
                    (nx, ny, nd) = (self.cx - 2, self.cy + 2, d);
                }
                let d = self.delta(self.cx as i64 - 2, self.cy as i64);
                if nd > d {
                    (nx, ny) = (self.cx - 2, self.cy);
                }
            }
            (self.cx, self.cy) = (nx, ny);
        }
        Some(ret)
    }
}

/// Pillow's ellipse_*: horizontal spans `(x0, y, x1)` (grid of step 2, centre
/// at 0) of an ellipse `w` thick, all four quarters.
struct Ellipse {
    o: Quarter,
    i: Quarter,
    py: i32,
    pl: i32,
    pr: i32,
    buf: Vec<(i32, i32, i32)>,
    finished: bool,
    leftmost: i32,
}

impl Ellipse {
    fn new(a: i32, b: i32, w: i32) -> Self {
        let mut o = Quarter::new(a, b);
        let first = if w < 1 { None } else { o.next() };
        let (pr, py) = first.unwrap_or((0, 0));
        Ellipse {
            o,
            i: Quarter::new(a - 2 * (w - 1), b - 2 * (w - 1)),
            py,
            pl: a % 2,
            pr,
            buf: Vec::new(),
            finished: first.is_none(),
            leftmost: a % 2,
        }
    }
}

impl Iterator for Ellipse {
    type Item = (i32, i32, i32);

    fn next(&mut self) -> Option<Self::Item> {
        if self.buf.is_empty() {
            if self.finished {
                return None;
            }
            let (y, mut l, r) = (self.py, self.pl, self.pr);
            let mut next = self.o.next();
            while matches!(next, Some((_, cy)) if cy <= y) {
                next = self.o.next();
            }
            match next {
                None => self.finished = true,
                Some((cx, cy)) => (self.pr, self.py) = (cx, cy),
            }
            let mut next = self.i.next();
            while let Some((cx, cy)) = next {
                if cy > y {
                    break;
                }
                l = cx;
                next = self.i.next();
            }
            self.pl = match next {
                None => self.leftmost,
                Some((cx, _)) => cx,
            };
            // Pushed in this order, handed out last first, as the C buffer.
            if (l > 0 || l < r) && y > 0 {
                self.buf.push((if l == 0 { 2 } else { l }, y, r));
            }
            if y > 0 {
                self.buf.push((-r, y, -l));
            }
            if l > 0 || l < r {
                self.buf.push((if l == 0 { 2 } else { l }, -y, r));
            }
            self.buf.push((-r, -y, -l));
        }
        self.buf.pop()
    }
}

/// One corner of ImageDraw.rounded_rectangle: the pieslice (`w` = None,
/// filled) or the arc `w` thick in the box (`x0`, `y0`)-(`x0`+`d`, `y0`+`d`),
/// clipped to the quarter (`sx`, `sy`): -1 or 1 per axis, the axes included,
/// as Pillow's clip tree takes a quarter.
fn corner(
    im: &mut Canvas,
    (x0, y0): (i32, i32),
    d: i32,
    (sx, sy): (i32, i32),
    w: Option<i32>,
    ink: Rgba,
) {
    let w = w.unwrap_or(2 * d);
    for (a, y, b) in Ellipse::new(d, d, w) {
        if y * sy < 0 {
            continue;
        }
        let (a, b) = if sx < 0 { (a, b.min(0)) } else { (a.max(0), b) };
        if a > b {
            continue;
        }
        let py = y0 + (y + d) / 2;
        rect(im, x0 + (a + d) / 2, py, x0 + (b + d) / 2, py, ink);
    }
}

/// ImageDraw's draw_rectangle(…, fill): every pixel of the box, inclusive.
fn rect(im: &mut Canvas, x0: i32, y0: i32, x1: i32, y1: i32, ink: Rgba) {
    for y in y0.max(0)..=y1.min(im.h as i32 - 1) {
        for x in x0.max(0)..=x1.min(im.w as i32 - 1) {
            im.put(x as usize, y as usize, ink);
        }
    }
}

/// ImageDraw.rounded_rectangle([0, 0, w-1, h-1], radius, fill=CARD,
/// outline=border, width), step for step: the bar's bracket, blown up.
fn card(w: usize, h: usize, radius: usize, border: Rgba, width: usize) -> Canvas {
    let mut im = Canvas::new(w, h, CLEAR);
    let (x0, y0, x1, y1) = (0i32, 0i32, w as i32 - 1, h as i32 - 1);
    let (d, r, wd) = (2 * radius as i32, radius as i32, width as i32);
    // (box origin, quarter), in Pillow's order: top left, top right, bottom
    // right, bottom left.
    let corners = [
        (x0, y0, -1, -1),
        (x1 - d, y0, 1, -1),
        (x1 - d, y1 - d, 1, 1),
        (x0, y1 - d, -1, 1),
    ];
    for &(bx, by, sx, sy) in &corners {
        corner(&mut im, (bx, by), d, (sx, sy), None, CARD);
    }
    if x1 - r - 1 > x0 + r + 1 {
        rect(&mut im, x0 + r + 1, y0, x1 - r - 1, y1, CARD);
    }
    rect(&mut im, x0, y0 + r + 1, x0 + r, y1 - r - 1, CARD);
    rect(&mut im, x1 - r, y0 + r + 1, x1, y1 - r - 1, CARD);
    for &(bx, by, sx, sy) in &corners {
        corner(&mut im, (bx, by), d, (sx, sy), Some(wd), border);
    }
    rect(&mut im, x0 + r + 1, y0, x1 - r - 1, y0 + wd - 1, border);
    rect(&mut im, x0 + r + 1, y1 - wd + 1, x1 - r - 1, y1, border);
    rect(&mut im, x0, y0 + r + 1, x0 + wd - 1, y1 - r - 1, border);
    rect(&mut im, x1 - wd + 1, y0 + r + 1, x1, y1 - r - 1, border);
    im
}

/// The font at `size` pixels to the em, as ImageFont.truetype(path, size).
struct Face<'a> {
    font: &'a FontVec,
    scale: PxScale,
    size: f32,
}

impl<'a> Face<'a> {
    fn new(font: &'a FontVec, size: f32) -> Self {
        let upem = font.units_per_em().unwrap_or(1000.0);
        let k = font.height_unscaled() / upem;
        Face {
            font,
            scale: PxScale::from(size * k),
            size,
        }
    }

    fn ascent(&self) -> f32 {
        let upem = self.font.units_per_em().unwrap_or(1000.0);
        (self.font.ascent_unscaled() * self.size / upem).ceil()
    }

    /// Each glyph's pen position: whole pixels, as hinted advances are.
    fn layout(&self, text: &str) -> (Vec<(ab_glyph::GlyphId, f32)>, f32) {
        let sf = self.font.as_scaled(self.scale);
        let mut pen = 0.0f32;
        let mut out = Vec::new();
        for ch in text.chars() {
            let id = self.font.glyph_id(ch);
            out.push((id, pen));
            pen += sf.h_advance(id).round();
        }
        (out, pen)
    }

    /// textbbox((0, 0), text)[2]: the right edge, ink or advance.
    fn width(&self, text: &str) -> i64 {
        let (glyphs, pen) = self.layout(text);
        let mut right = pen;
        for (id, x) in glyphs {
            let g = id.with_scale_and_position(self.scale, ab_glyph::point(x, self.ascent()));
            if let Some(o) = self.font.outline_glyph(g) {
                right = right.max(o.px_bounds().max.x);
            }
        }
        right.ceil() as i64
    }

    /// ImageDraw.text((x, y), text, fill): `y` is the ascender line.
    fn draw(&self, im: &mut Canvas, x: i64, y: i64, text: &str, ink: Rgba) {
        let base = y as f32 + self.ascent();
        let (glyphs, _) = self.layout(text);
        for (id, gx) in glyphs {
            let g = id.with_scale_and_position(self.scale, ab_glyph::point(x as f32 + gx, base));
            let Some(o) = self.font.outline_glyph(g) else {
                continue;
            };
            let b = o.px_bounds();
            o.draw(|px, py, cov| {
                let m = (cov.clamp(0.0, 1.0) * 255.0).round() as u8;
                im.blend(
                    b.min.x as i64 + px as i64,
                    b.min.y as i64 + py as i64,
                    m,
                    ink,
                );
            });
        }
    }
}

struct Sprites {
    by: Vec<((&'static str, &'static str), Canvas)>,
}

impl Sprites {
    /// Every pose in each palette colour, 72x48 (4x8-pixel cells).
    fn new() -> Self {
        let dead = frames::hex_rgb(DEAD).unwrap_or([0x7b, 0x7d, 0x7b]);
        let mut by = Vec::new();
        for color in [WORK, IDLE, WAIT] {
            let rgb = frames::hex_rgb(color).unwrap_or([255, 255, 255]);
            for pose in frames::POSE_NAMES {
                if let Some((w, h, px)) = frames::rgba(pose, rgb, dead, 4, 8) {
                    by.push(((color, pose), Canvas::from_rgba(w, h, px)));
                }
            }
        }
        Sprites { by }
    }

    fn get(&self, color: &str, pose: &str) -> &Canvas {
        &self
            .by
            .iter()
            .find(|((c, p), _)| *c == color && *p == pose)
            .expect("every pose in every palette colour")
            .1
    }
}

#[derive(Clone, Copy)]
struct Spec {
    color: &'static str,
    pose: &'static str,
    agents: u32,
    ask: bool,
}

const fn spec(color: &'static str, pose: &'static str) -> Spec {
    Spec {
        color,
        pose,
        agents: 0,
        ask: false,
    }
}

/// Drop one clawd centred on (cx, cy), wearing the badges it has earned: the
/// running-agent count on the left, the "needs you" mark on the right, both
/// hung over its head as the widget does.
fn paste_clawd(im: &mut Canvas, font: &FontVec, sprite: &Canvas, cx: i64, cy: i64, s: Spec) {
    let (x, y) = (cx - sprite.w as i64 / 2, cy - sprite.h as i64 / 2);
    im.composite(sprite, x, y);
    if s.agents == 0 && !s.ask {
        return;
    }
    let f = Face::new(font, 14.max((sprite.h as f64 * 0.34) as i64) as f32);
    let top = y - (sprite.h as f64 * 0.04) as i64;
    if s.agents > 0 {
        let label = if s.agents <= 9 {
            s.agents.to_string()
        } else {
            "9+".into()
        };
        f.draw(im, x + (sprite.w as f64 * 0.06) as i64, top, &label, TEXT);
    }
    if s.ask {
        f.draw(im, x + (sprite.w as f64 * 0.80) as i64, top, "?", TEXT);
    }
}

/// The widget itself: a card holding one clawd per session.
fn herd_strip(
    sp: &Sprites,
    font: &FontVec,
    specs: &[Spec],
    w: usize,
    h: usize,
    alarm: bool,
) -> Canvas {
    let mut im = Canvas::new(w, h, CLEAR);
    im.composite(&card(w, h, 54, if alarm { ALARM } else { EDGE }, 6), 0, 0);
    let n = specs.len();
    for (i, s) in specs.iter().enumerate() {
        let cx = (w as f64 * (i as f64 + 0.5) / n as f64) as i64;
        let sprite = sp.get(s.color, s.pose).scaled(BIG);
        // low enough to leave the badges room
        paste_clawd(&mut im, font, &sprite, cx, h as i64 / 2 + 22, *s);
    }
    im
}

/// clawd.png: four sessions, four moods, at a glance.
fn hero(sp: &Sprites, font: &FontVec) -> Canvas {
    let specs = [
        spec(WORK, "hammer-down"),
        Spec {
            agents: 3,
            ..spec(WORK, "hammer-up")
        },
        spec(IDLE, "sleep"),
        Spec {
            ask: true,
            ..spec(WAIT, "wait")
        },
    ];
    herd_strip(sp, font, &specs, 1120, 270, true)
}

/// states.png: the same four, captioned for a first-time reader.
fn states(sp: &Sprites, font: &FontVec) -> Canvas {
    let cells: [(&str, &str, &str, &str, u32, bool); 5] = [
        (WORK, "hammer-down", "working", "you hit enter", 0, false),
        (WORK, "hammer-up", "+ agents", "3 subagents", 3, false),
        (WAIT, "wait", "waiting", "it needs you", 0, true),
        (IDLE, "sleep", "idle", "turn finished", 0, false),
        (IDLE, "dead", "error", "the turn failed", 0, false),
    ];
    let (cw, ch, gap) = (300usize, 330usize, 20usize);
    let w = cw * cells.len() + gap * (cells.len() - 1);
    let mut im = Canvas::new(w, ch, CLEAR);
    let (title, sub) = (Face::new(font, 38.0), Face::new(font, 28.0));
    for (i, (color, pose, name, note, agents, ask)) in cells.iter().enumerate() {
        let x = (i * (cw + gap)) as i64;
        im.composite(&card(cw, ch, 40, EDGE, 4), x, 0);
        let sprite = sp.get(color, pose).scaled(SMALL);
        let s = Spec {
            color,
            pose,
            agents: *agents,
            ask: *ask,
        };
        paste_clawd(&mut im, font, &sprite, x + cw as i64 / 2, 130, s);
        for (text, f, y, fill) in [(*name, &title, 214, TEXT), (*note, &sub, 264, MUTED)] {
            let tw = f.width(text);
            f.draw(&mut im, x + (cw as i64 - tw).div_euclid(2), y, text, fill);
        }
    }
    im
}

/// demo.gif's frames and their delays (ms): a turn, start to finish, in about
/// four seconds.
fn demo(sp: &Sprites, font: &FontVec) -> Vec<(Canvas, u32)> {
    let (w, h) = (1120usize, 270usize);
    let frame = |specs: &[Spec], alarm: bool| {
        let mut im = Canvas::new(w, h, [18, 18, 20, 255]);
        im.composite(&herd_strip(sp, font, specs, w, h, alarm), 0, 0);
        im
    };
    let sleep = spec(IDLE, "sleep");
    let mut beats: Vec<(Canvas, u32)> = Vec::new();
    let mut beat = |specs: &[Spec], ms: u32, alarm: bool| beats.push((frame(specs, alarm), ms));

    // everyone asleep -> a prompt lands on the first one -> it hammers
    beat(&[sleep, sleep, sleep], 900, false);
    for _ in 0..3 {
        for pose in ["hammer-up", "hammer-down"] {
            beat(&[spec(WORK, pose), sleep, sleep], 170, false);
        }
    }
    // it fans out to subagents: the badge counts up while it keeps working
    for n in 1..=3 {
        for pose in ["hammer-up", "hammer-down"] {
            let s = Spec {
                agents: n,
                ..spec(WORK, pose)
            };
            beat(&[s, sleep, sleep], 260, false);
        }
    }
    // a second session hits a permission prompt: "?" + the box goes orange
    let asking = Spec {
        ask: true,
        ..spec(WAIT, "wait")
    };
    for _ in 0..2 {
        for pose in ["hammer-up", "hammer-down"] {
            let s = Spec {
                agents: 3,
                ..spec(WORK, pose)
            };
            beat(&[s, asking, sleep], 300, true);
        }
    }
    let s = Spec {
        agents: 3,
        ..spec(WORK, "hammer-down")
    };
    beat(&[s, asking, sleep], 1100, true);
    // answered, agents done, back to sleep
    beat(&[sleep, sleep, sleep], 1200, false);

    // A frame the same as the one before is no new frame: its time goes to
    // that one (Pillow's GIF writer did the same).
    let mut out: Vec<(Canvas, u32)> = Vec::new();
    for (im, ms) in beats {
        match out.last_mut() {
            Some((prev, d)) if *prev == im => *d += ms,
            _ => out.push((im, ms)),
        }
    }
    out
}

fn write_png(path: &Path, im: &Canvas) -> std::io::Result<()> {
    std::fs::write(path, frames::png(im.w, im.h, &im.px))
}

/// One palette per frame: every colour exactly when there are 256 or fewer,
/// else NeuQuant's 256.
fn gif_frame(im: &Canvas, delay_ms: u32) -> gif::Frame<'static> {
    let mut colors: Vec<[u8; 3]> = Vec::new();
    let mut index = std::collections::HashMap::new();
    let mut buf = Vec::with_capacity(im.w * im.h);
    let mut exact = true;
    // Pixel by pixel (RGBA, four bytes), by index: the workspace builds
    // with Rust 1.82, which has no as_chunks.
    for i in (0..im.px.len()).step_by(4) {
        let c = [im.px[i], im.px[i + 1], im.px[i + 2]];
        let i = *index.entry(c).or_insert_with(|| {
            colors.push(c);
            colors.len() - 1
        });
        if colors.len() > 256 {
            exact = false;
            break;
        }
        buf.push(i as u8);
    }
    let mut frame = if exact {
        let palette: Vec<u8> = colors.iter().flatten().copied().collect();
        gif::Frame {
            width: im.w as u16,
            height: im.h as u16,
            buffer: std::borrow::Cow::Owned(buf),
            palette: Some(palette),
            ..gif::Frame::default()
        }
    } else {
        let mut px = im.px.clone();
        gif::Frame::from_rgba_speed(im.w as u16, im.h as u16, &mut px, 10)
    };
    frame.delay = (delay_ms / 10) as u16;
    frame.dispose = gif::DisposalMethod::Background;
    frame
}

fn write_gif(path: &Path, frames_ms: &[(Canvas, u32)]) -> Result<(), String> {
    let (w, h) = frames_ms
        .first()
        .map(|(c, _)| (c.w as u16, c.h as u16))
        .ok_or("no frames")?;
    let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut enc = gif::Encoder::new(file, w, h, &[]).map_err(|e| e.to_string())?;
    enc.set_repeat(gif::Repeat::Infinite)
        .map_err(|e| e.to_string())?;
    for (im, ms) in frames_ms {
        enc.write_frame(&gif_frame(im, *ms))
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn usage(prog: &str) -> String {
    format!("usage: {prog} [-h] [--out OUT]\n")
}

pub fn main(args: &[String]) -> i32 {
    const PROG: &str = "xtask readme-assets";
    let mut out = crate::util::repo().join("clawd/assets");
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "-h" || (a.len() > 2 && "--help".starts_with(a.as_str())) {
            print!(
                "{}\nclawd's README pictures, from the widget's own sprite art.\n\n\
                 options:\n  -h, --help  show this help message and exit\n  --out OUT\n",
                usage(PROG)
            );
            return 0;
        }
        let value = if let Some(v) = a.strip_prefix("--out=") {
            Some(v.to_string())
        } else if a.len() > 2 && "--out".starts_with(a.as_str()) {
            match it.next() {
                Some(v) if !v.starts_with("--") => Some(v.clone()),
                _ => {
                    eprint!("{}", usage(PROG));
                    eprintln!("{PROG}: error: argument --out: expected one argument");
                    return 2;
                }
            }
        } else {
            None
        };
        match value {
            Some(v) => out = PathBuf::from(v),
            None => {
                eprint!("{}", usage(PROG));
                eprintln!("{PROG}: error: unrecognized arguments: {}", args.join(" "));
                return 2;
            }
        }
    }
    if let Err(e) = std::fs::create_dir_all(&out) {
        eprintln!("{PROG}: {}: {e}", out.display());
        return 1;
    }
    let Some(font) = load_font() else {
        eprintln!("{PROG}: no font: install Hack Nerd Font, or Menlo is missing");
        return 1;
    };
    let sp = Sprites::new();
    let written = write_png(&out.join("clawd.png"), &hero(&sp, &font))
        .map_err(|e| e.to_string())
        .and_then(|_| {
            write_png(&out.join("states.png"), &states(&sp, &font)).map_err(|e| e.to_string())
        })
        .and_then(|_| write_gif(&out.join("demo.gif"), &demo(&sp, &font)));
    if let Err(e) = written {
        eprintln!("{PROG}: {}: {e}", out.display());
        return 1;
    }
    for name in ["clawd.png", "states.png", "demo.gif"] {
        let size = std::fs::metadata(out.join(name))
            .map(|m| m.len())
            .unwrap_or(0);
        println!("  {name:12} {:6.0} KB", size as f64 / 1024.0);
    }
    0
}
