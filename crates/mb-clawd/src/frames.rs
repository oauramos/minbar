//! The sprite, recoloured per state: clawd/tools/gen-clawd.py of 0.2 (now
//! `cargo xtask clawd-frames`, on this module), which the shell
//! widget ran through python3 at load. Same art, same PNG (system zlib at
//! level 9, as Python's zlib.compress(…, 9)), same cache dirs, so a cache the
//! Python generator filled is reused as is and python3 is no longer needed.
//!
//! The 18x5 body comes from the Claude Usage Stick firmware (CLAWD_ROWS): a
//! rounded head with two eyes (row-1 gaps at cols 5 and 12) and two pairs of
//! feet. Poses add a one-row prop band above it (18x6): the mallet travelling
//! top to bottom while working, a rising zzz asleep; "dead" is X eyes.

use std::ffi::c_ulong;
use std::path::{Path, PathBuf};

const ROW0: u32 = 0b000111111111111000;
const R1_OPEN: u32 = 0b000110111111011000;
const R1_SHUT: u32 = 0b000111111111111000;
const ROW2: u32 = 0b011111111111111110;
const ROW3: u32 = 0b000111111111111000;
const ROW4: u32 = 0b000010100001010000;
const EYE_COLS: [usize; 2] = [5, 12];
const W_BITS: usize = 18;
const GRID_H: usize = 6;
const BODY_Y: usize = 1;
const EYE_GRID_Y: usize = BODY_Y + 1;

/// Bump with the art (gen-clawd.py's CLAWD_ART_VER): it is in the cache dir name.
pub const ART_VER: &str = "5";
const SHIPPED_COLOR: &str = "ffffff";
const SHIPPED_DEAD: &str = "7b7d7b";

struct Pose {
    name: &'static str,
    shut: bool,
    dead: bool,
    dash: bool,
    props: &'static [(usize, usize)],
}

const POSES: [Pose; 7] = [
    Pose {
        name: "open",
        shut: false,
        dead: false,
        dash: false,
        props: &[],
    },
    Pose {
        name: "closed",
        shut: true,
        dead: false,
        dash: false,
        props: &[],
    },
    Pose {
        name: "dead",
        shut: true,
        dead: true,
        dash: false,
        props: &[],
    },
    // mallet head (2x2) high, handle down to the shoulder
    Pose {
        name: "hammer-up",
        shut: false,
        dead: false,
        dash: false,
        props: &[(15, 0), (16, 0), (15, 1), (16, 1), (15, 2)],
    },
    // mallet head down by the feet, a spark recoiling up high
    Pose {
        name: "hammer-down",
        shut: false,
        dead: false,
        dash: false,
        props: &[(15, 4), (16, 4), (15, 5), (16, 5), (16, 2)],
    },
    // waiting: an alert, open-eyed body; the widget adds the "?" badge
    Pose {
        name: "wait",
        shut: false,
        dead: false,
        dash: false,
        props: &[],
    },
    // "-_-" eyes and a rising zzz
    Pose {
        name: "sleep",
        shut: true,
        dead: false,
        dash: true,
        props: &[(14, 3), (15, 2), (16, 1), (17, 0)],
    },
];

/// The frames clawd ships (white, never recoloured): clawd/src/frames in the
/// install root, or clawd/frames where a layout keeps them there.
pub fn shipped_dir(root: &Path) -> PathBuf {
    for rel in ["clawd/src/frames", "clawd/frames"] {
        let p = root.join(rel);
        if p.join("clawd-open.png").is_file() {
            return p;
        }
    }
    root.join("clawd/src/frames")
}

/// Every pose's name, in the order the shipped set lists them.
pub const POSE_NAMES: [&str; 7] = [
    "open",
    "closed",
    "dead",
    "hammer-up",
    "hammer-down",
    "wait",
    "sleep",
];

/// The sprite grid in cells: 18 columns by 6 rows.
pub const GRID: (usize, usize) = (W_BITS, GRID_H);

/// `RRGGBB` (a leading `#` allowed) as Python's hex_rgb read it.
pub fn hex_rgb(s: &str) -> Option<[u8; 3]> {
    let s = s.trim_start_matches('#');
    let mut out = [0u8; 3];
    for (i, o) in out.iter_mut().enumerate() {
        let part = s.get(i * 2..(i * 2 + 2).min(s.len()))?;
        if part.is_empty() {
            return None;
        }
        *o = u8::from_str_radix(part, 16).ok()?;
    }
    Some(out)
}

/// The widget's `_frames_for`: a dir holding every pose in `color`. The
/// shipped frames for the shipped colours; otherwise a cached set under the
/// state dir, keyed by colour, dead colour and art version, rendered once
/// (`.complete` marks a finished set). Falls back to the shipped frames when
/// rendering fails, so clawd never goes blank.
pub fn frames_for(color: &str, dead: &str, state_dir: &Path, shipped: &Path) -> PathBuf {
    let col = color.to_lowercase();
    let dead = dead.to_lowercase();
    if col == SHIPPED_COLOR && dead == SHIPPED_DEAD {
        return shipped.to_path_buf();
    }
    let dir = state_dir.join(format!("frames-{col}-{dead}-v{ART_VER}"));
    if !dir.join(".complete").is_file() {
        if let (Some(c), Some(d)) = (hex_rgb(&col), hex_rgb(&dead)) {
            if render_all(&dir, c, d, 4, 8).is_ok() {
                let _ = std::fs::write(dir.join(".complete"), b"");
            }
        }
    }
    if dir.join(".complete").is_file() {
        dir
    } else {
        shipped.to_path_buf()
    }
}

/// Every pose as `clawd-<pose>.png` in `out` (gen-clawd.py's defaults: 4x8
/// pixel cells, 72x48).
pub fn render_all(
    out: &Path,
    color: [u8; 3],
    dead: [u8; 3],
    cell_w: usize,
    cell_h: usize,
) -> std::io::Result<()> {
    std::fs::create_dir_all(out)?;
    for pose in &POSES {
        let png = render(pose, color, dead, cell_w, cell_h);
        std::fs::write(out.join(format!("clawd-{}.png", pose.name)), png)?;
    }
    Ok(())
}

fn render(
    pose: &Pose,
    color: [u8; 3],
    dead_color: [u8; 3],
    cell_w: usize,
    cell_h: usize,
) -> Vec<u8> {
    let (w, h, px) = pixels(pose, color, dead_color, cell_w, cell_h);
    png(w, h, &px)
}

/// One pose by name as straight RGBA, `(width, height, pixels)`; None for a
/// name that is no pose.
pub fn rgba(
    name: &str,
    color: [u8; 3],
    dead_color: [u8; 3],
    cell_w: usize,
    cell_h: usize,
) -> Option<(usize, usize, Vec<u8>)> {
    let pose = POSES.iter().find(|p| p.name == name)?;
    Some(pixels(pose, color, dead_color, cell_w, cell_h))
}

/// One pose by name as the PNG gen-clawd.py wrote.
pub fn png_of(
    name: &str,
    color: [u8; 3],
    dead_color: [u8; 3],
    cell_w: usize,
    cell_h: usize,
) -> Option<Vec<u8>> {
    let pose = POSES.iter().find(|p| p.name == name)?;
    Some(render(pose, color, dead_color, cell_w, cell_h))
}

fn pixels(
    pose: &Pose,
    color: [u8; 3],
    dead_color: [u8; 3],
    cell_w: usize,
    cell_h: usize,
) -> (usize, usize, Vec<u8>) {
    let col = if pose.dead { dead_color } else { color };
    let (w, h) = (W_BITS * cell_w, GRID_H * cell_h);
    let mut px = vec![0u8; w * h * 4];
    let mut put = |cx: usize, cy: usize| {
        for dy in 0..cell_h {
            for dx in 0..cell_w {
                let i = ((cy * cell_h + dy) * w + (cx * cell_w + dx)) * 4;
                px[i..i + 4].copy_from_slice(&[col[0], col[1], col[2], 255]);
            }
        }
    };
    let rows = [
        ROW0,
        if pose.shut { R1_SHUT } else { R1_OPEN },
        ROW2,
        ROW3,
        ROW4,
    ];
    for (r, bits) in rows.iter().enumerate() {
        for c in 0..W_BITS {
            if bits & (1 << (W_BITS - 1 - c)) != 0 {
                put(c, BODY_Y + r);
            }
        }
    }
    for &(cx, cy) in pose.props {
        put(cx, cy);
    }
    if pose.dead {
        // an X carved into each eye cell
        for ec in EYE_COLS {
            let (x0, y0) = (ec * cell_w, EYE_GRID_Y * cell_h);
            for k in 0..cell_w.min(cell_h) {
                px[((y0 + k) * w + (x0 + k)) * 4 + 3] = 0;
                px[((y0 + k) * w + (x0 + cell_w - 1 - k)) * 4 + 3] = 0;
            }
        }
    }
    if pose.dash {
        // a horizontal slit in each eye cell: sleepy -_-
        let dash_h = (cell_h / 3).max(1);
        let y0 = EYE_GRID_Y * cell_h + (cell_h - dash_h) / 2;
        for ec in EYE_COLS {
            let x0 = ec * cell_w;
            for dy in 0..dash_h {
                for dx in 0..cell_w {
                    px[((y0 + dy) * w + (x0 + dx)) * 4 + 3] = 0;
                }
            }
        }
    }
    (w, h, px)
}

#[link(name = "z")]
extern "C" {
    fn compress2(
        dest: *mut u8,
        dest_len: *mut c_ulong,
        source: *const u8,
        source_len: c_ulong,
        level: i32,
    ) -> i32;
    fn compressBound(source_len: c_ulong) -> c_ulong;
    fn crc32(crc: c_ulong, buf: *const u8, len: u32) -> c_ulong;
}

fn zlib9(data: &[u8]) -> Vec<u8> {
    // SAFETY: compressBound is a pure size computation.
    let mut len = unsafe { compressBound(data.len() as c_ulong) };
    let mut out = vec![0u8; len as usize];
    // SAFETY: out holds compressBound(len) bytes, the most compress2 writes.
    let r = unsafe {
        compress2(
            out.as_mut_ptr(),
            &mut len,
            data.as_ptr(),
            data.len() as c_ulong,
            9,
        )
    };
    assert_eq!(r, 0, "compress2");
    out.truncate(len as usize);
    out
}

fn chunk(out: &mut Vec<u8>, tag: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let mut crc_in = tag.to_vec();
    crc_in.extend_from_slice(data);
    // SAFETY: crc32 reads crc_in.len() bytes from a live buffer.
    let crc = unsafe { crc32(0, crc_in.as_ptr(), crc_in.len() as u32) } as u32;
    out.extend_from_slice(&crc_in);
    out.extend_from_slice(&crc.to_be_bytes());
}

/// An RGBA PNG, one filter-0 scanline per row, as gen-clawd.py wrote it.
pub fn png(w: usize, h: usize, rgba: &[u8]) -> Vec<u8> {
    let mut raw = Vec::with_capacity(h * (w * 4 + 1));
    for y in 0..h {
        raw.push(0);
        raw.extend_from_slice(&rgba[y * w * 4..(y + 1) * w * 4]);
    }
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&(w as u32).to_be_bytes());
    ihdr.extend_from_slice(&(h as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &zlib9(&raw));
    chunk(&mut out, b"IEND", b"");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_like_python() {
        assert_eq!(hex_rgb("ef7139"), Some([0xef, 0x71, 0x39]));
        assert_eq!(hex_rgb("#F5F5F7"), Some([0xf5, 0xf5, 0xf7]));
        assert_eq!(hex_rgb("zz0000"), None);
        assert_eq!(hex_rgb("ff"), None);
    }

    #[test]
    fn png_shape() {
        let p = render(&POSES[0], [255, 255, 255], [0x7b, 0x7d, 0x7b], 4, 8);
        assert_eq!(&p[..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(&p[12..16], b"IHDR");
        assert_eq!(u32::from_be_bytes([p[16], p[17], p[18], p[19]]), 72);
        assert_eq!(u32::from_be_bytes([p[20], p[21], p[22], p[23]]), 48);
    }

    /// The shipped white frames came out of gen-clawd.py: rendering them again
    /// must give the same bytes.
    #[test]
    fn matches_shipped_frames() {
        let shipped = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../clawd/src/frames");
        if !shipped.is_dir() {
            return;
        }
        for pose in &POSES {
            let want = std::fs::read(shipped.join(format!("clawd-{}.png", pose.name))).unwrap();
            let got = render(pose, [0xff, 0xff, 0xff], [0x7b, 0x7d, 0x7b], 4, 8);
            assert_eq!(got, want, "pose {}", pose.name);
        }
    }
}
