//! Where everything goes: bar.c's bar_calculate_bounds_top_bottom,
//! group.c's bracket bounds and popup.c's popup bounds. Frames are global,
//! top-left origin, as SketchyBar's windows.

use crate::ffi::*;
use crate::item::Id;
use crate::model::{Display, Model};
use crate::props::*;

impl Model {
    /// The bar's frame on a display (bar_get_frame, top and bottom bars).
    pub fn bar_frame(&self, d: &Display) -> CGRect {
        let b = &self.bar;
        let notch_offset = if d.builtin {
            b.notch_offset as f64
        } else {
            0.0
        };
        let mut bounds = d.bounds;
        bounds.size.width -= 2.0 * b.margin as f64;
        let mut origin = bounds.origin;
        origin.x += b.margin as f64;
        origin.y += b.background.y_offset as f64 + notch_offset;
        if b.position == POS_BOTTOM {
            origin.y = bounds.origin.y + bounds.size.height
                - b.background.bounds.size.height
                - 2.0 * b.background.y_offset as f64
                - notch_offset;
        } else if d.menu_bar > 0.0 && !b.topmost {
            origin.y += d.menu_bar;
        }
        let h = if d.builtin && b.notch_display_height > 0 {
            b.notch_display_height as f64
        } else {
            b.background.bounds.size.height
        };
        rect(origin.x, origin.y, bounds.size.width, h)
    }

    /// `bar_draws_item`.
    pub fn draws_item(&self, d: &Display, i: usize) -> bool {
        let it = &self.items[i];
        if !it.drawing || !d.shown || d.hidden {
            return false;
        }
        if ((it.associated_display > 0 && it.associated_display & (1 << d.adid) == 0)
            || (it.associated_to_active_display && d.adid != self.active_adid))
            && !it.ignore_association
        {
            return false;
        }
        if it.position == POS_POPUP {
            let Some(parent) = it.parent.and_then(|p| self.by_id(p)) else {
                return false;
            };
            if !parent.popup.drawing || d.adid != self.active_adid {
                return false;
            }
        }
        true
    }

    fn frame_of(&self, i: usize, adid: u32) -> Option<CGRect> {
        self.items[i]
            .frames
            .get(adid as usize - 1)
            .copied()
            .flatten()
    }

    fn set_frame(&mut self, i: usize, adid: u32, f: Option<CGRect>) {
        let it = &mut self.items[i];
        let k = adid as usize - 1;
        if it.frames.len() <= k {
            it.frames.resize(k + 1, None);
        }
        it.frames[k] = f;
        if let Some(f) = f {
            if it.last_sizes.len() <= k {
                it.last_sizes.resize(
                    k + 1,
                    CGSize {
                        width: 1.0,
                        height: 1.0,
                    },
                );
            }
            it.last_sizes[k] = f.size;
        }
    }

    fn length_for_side(&self, d: &Display, side: u8) -> u32 {
        let mut total: u32 = 0;
        for i in 0..self.items.len() {
            let it = &self.items[i];
            if it.position == side && !it.is_bracket() && self.draws_item(d, i) {
                let len = it.get_length(false);
                let pads = if it.has_const_width {
                    0
                } else {
                    (it.background.padding_left + it.background.padding_right) as u32
                };
                total = total.wrapping_add(len.wrapping_add(pads));
            }
        }
        total
    }

    /// Lay out one display's bar: every item's window frame, the brackets
    /// around them and the open popups.
    pub fn calculate_bounds(&mut self, di: usize) {
        let d = self.displays[di].clone();
        let frame = d.frame;
        let width = frame.size.width as u32;
        let height = frame.size.height as u32;
        let notch_width = if d.builtin { self.bar.notch_width } else { 0 };
        let border = self.bar.background.border_width;

        let center_length = self.length_for_side(&d, POS_CENTER);
        let mut left = self.bar.background.padding_left.max(0) as u32;
        let mut right = width.wrapping_sub(self.bar.background.padding_right.max(0) as u32);
        let mut center = width.wrapping_sub(center_length) / 2;
        let mut center_right = (width + notch_width) / 2;
        let mut center_left = width.wrapping_sub(notch_width) / 2;
        let y = height / 2;

        for i in 0..self.items.len() {
            let drawn = self.draws_item(&d, i);
            let it = &self.items[i];
            if !drawn || it.is_bracket() || it.position == POS_POPUP {
                if !drawn {
                    self.set_frame(i, d.adid, None);
                }
                continue;
            }
            let display_length = it.get_length(true);
            let (pos, rtl) = match it.position {
                POS_LEFT => (&mut left, false),
                POS_CENTER => (&mut center, false),
                POS_RIGHT => (&mut right, true),
                POS_CENTER_RIGHT => (&mut center_right, false),
                POS_CENTER_LEFT => (&mut center_left, true),
                _ => continue,
            };
            let (pl, pr) = (it.background.padding_left, it.background.padding_right);
            if rtl {
                let a = pos.wrapping_sub(display_length).wrapping_sub(pr as u32);
                let b = width.wrapping_sub(display_length);
                *pos = a.min(b);
            } else {
                *pos = (*pos as i64 + (-(*pos as i64)).max(pl as i64)) as u32;
            }
            let next = *pos;
            let shadow = it.shadow_offsets();
            let sx = shadow.x.max(0.0);
            let has_const = it.has_const_width;
            let custom = it.custom_width;
            let item_length = self.items[i].calculate_bounds(
                height.wrapping_sub(border + 1),
                border,
                sx as u32,
                y,
            );
            let f = rect(
                frame.origin.x + next as f64 - sx,
                frame.origin.y,
                display_length as f64 + shadow.x + shadow.y,
                frame.size.height,
            );
            self.set_frame(i, d.adid, Some(f));
            let pos = match self.items[i].position {
                POS_LEFT => &mut left,
                POS_CENTER => &mut center,
                POS_RIGHT => &mut right,
                POS_CENTER_RIGHT => &mut center_right,
                _ => &mut center_left,
            };
            if rtl {
                *pos = if has_const {
                    pos.wrapping_add(display_length)
                        .wrapping_add(pr as u32)
                        .wrapping_sub(custom)
                } else {
                    pos.wrapping_sub(pl as u32)
                };
            } else {
                *pos = if has_const {
                    pos.wrapping_add(custom).wrapping_sub(pl as u32)
                } else {
                    pos.wrapping_add(item_length).wrapping_add(pr as u32)
                };
            }
        }

        for i in 0..self.items.len() {
            if !self.items[i].is_bracket() || self.items[i].position == POS_POPUP {
                continue;
            }
            if !self.draws_item(&d, i) {
                self.set_frame(i, d.adid, None);
                continue;
            }
            let f = self.bracket_bounds(i, d.adid, y);
            self.set_frame(i, d.adid, f);
        }

        // Popups after the bar: their anchors need the hosts' frames.
        if d.adid == self.active_adid {
            for i in 0..self.items.len() {
                if self.items[i].popup.drawing
                    && self.items[i].position != POS_POPUP
                    && self.draws_item(&d, i)
                    && self.frame_of(i, d.adid).is_some()
                {
                    self.popup_anchor(i, d.adid);
                }
            }
        }
    }

    /// `group_calculate_bounds`: from the leftmost drawn member to the
    /// rightmost, with their outer paddings.
    fn bracket_bounds(&mut self, i: usize, adid: u32, y: u32) -> Option<CGRect> {
        let members = self.items[i].members.clone();
        let mut first: Option<(usize, CGRect)> = None;
        let mut last: Option<(usize, CGRect)> = None;
        let mut min = i32::MAX as f64;
        let mut max = i32::MIN as f64;
        for m in members {
            let Some(mi) = self.index_of_id(m) else {
                continue;
            };
            let Some(f) = self.frame_of(mi, adid) else {
                continue;
            };
            if f.origin.x < min {
                min = f.origin.x;
                first = Some((mi, f));
            }
            if f.origin.x + f.size.width > max {
                max = f.origin.x + f.size.width;
                last = Some((mi, f));
            }
        }
        let ((fi, ff), (li, lf)) = (first?, last?);
        let len = (lf.origin.x
            + lf.size.width
            + self.items[li].background.padding_right as f64
            + self.items[fi].background.padding_left as f64
            - ff.origin.x) as i64;
        let len = len.max(0) as u32;
        let shadow = self.items[i].shadow_offsets();
        let bounds = rect(
            ff.origin.x - self.items[fi].background.padding_left as f64,
            ff.origin.y,
            len as f64 + shadow.x + shadow.y,
            ff.size.height,
        );
        let it = &mut self.items[i];
        let h = it.background.bounds.size.height as u32;
        let cy = (y as i64 + it.y_offset as i64) as u32;
        it.background
            .calculate_bounds(shadow.x.max(0.0) as u32, cy, len, h);
        Some(bounds)
    }

    /// `bar_calculate_popup_anchor_for_bar_item`.
    fn popup_anchor(&mut self, i: usize, adid: u32) {
        let Some(win) = self.frame_of(i, adid) else {
            return;
        };
        let bottom = self.bar.position == POS_BOTTOM;
        if !self.items[i].popup.overrides_cell_size {
            self.items[i].popup.cell_size = win.size.height as i32;
        }
        self.popup_bounds(i, adid, false);
        let p = &self.items[i].popup;
        let (pw, ph) = (
            p.background.bounds.size.width,
            p.background.bounds.size.height,
        );
        let mut anchor = win.origin;
        match p.align {
            POS_CENTER => anchor.x += (win.size.width - pw) / 2.0,
            POS_LEFT => anchor.x -= self.items[i].background.padding_left as f64,
            _ => anchor.x += win.size.width - pw,
        }
        anchor.y += if bottom { -ph } else { win.size.height };
        let p = &mut self.items[i].popup;
        p.anchor = anchor;
        p.anchor.y += p.y_offset as f64;
        p.adid = adid;
        self.popup_bounds(i, adid, true);
    }

    /// `popup_calculate_bounds` (vertical and horizontal popups).
    fn popup_bounds(&mut self, host: usize, adid: u32, place: bool) {
        let p = self.items[host].popup.clone();
        let bw = p.background.border_width;
        let mut y: u32 = bw;
        let mut x: u32 = 0;
        let mut total: u32 = 0;
        let mut width: u32 = 0;
        let mut height: u32 = 0;
        let image = p.background.enabled && p.background.image.enabled;
        if image {
            width = p.background.image.get_size().width as u32 + 2 * bw;
        }
        let rows: Vec<usize> = p
            .items
            .iter()
            .filter_map(|&id| self.index_of_id(id))
            .collect();
        if p.horizontal {
            for &r in &rows {
                let it = &self.items[r];
                if !it.drawing || it.is_bracket() {
                    continue;
                }
                let cell = it.get_height().max(p.cell_size.max(0) as u32);
                total += (it.background.padding_right + it.background.padding_left) as u32
                    + it.get_length(false);
                height = height.max(cell);
            }
            if image {
                height = height.max(p.background.image.get_size().height as u32);
                x = width.wrapping_sub(total) / 2;
            }
        }
        let border = self.bar.background.border_width;
        for &r in &rows {
            if !self.items[r].drawing || self.items[r].is_bracket() {
                continue;
            }
            let cell = self.items[r].get_height().max(p.cell_size.max(0) as u32);
            let item_x = (x as i64 + self.items[r].background.padding_left as i64).max(0) as u32;
            let item_height = if p.horizontal { height } else { cell };
            let item_y = item_height / 2;
            let pads = (self.items[r].background.padding_right
                + self.items[r].background.padding_left) as u32;
            let item_width = pads.wrapping_add(self.items[r].calculate_bounds(
                item_height.wrapping_sub(border + 1),
                border,
                0,
                item_y,
            ));
            let display_length = self.items[r].get_length(true);
            if place {
                let f = rect(
                    p.anchor.x + item_x as f64,
                    p.anchor.y + y as f64,
                    display_length as f64,
                    item_height as f64,
                );
                self.set_frame(r, adid, Some(f));
            }
            if item_width > width && !p.horizontal {
                width = item_width;
            }
            if p.horizontal {
                x += item_width;
            } else {
                y += cell;
            }
        }
        if place {
            for &r in &rows {
                if !self.items[r].drawing || !self.items[r].is_bracket() {
                    continue;
                }
                let first_member = self.items[r]
                    .members
                    .first()
                    .and_then(|&m| self.index_of_id(m));
                let mut cell = p.cell_size.max(0) as u32;
                if self.items[r].members.len() > 1 {
                    if let Some(fm) = first_member {
                        cell = self.items[fm].get_height().max(cell);
                    }
                }
                let item_height = if p.horizontal { height } else { cell };
                let f = self.bracket_bounds(r, adid, item_height / 2);
                self.set_frame(r, adid, f);
            }
        }
        if p.horizontal {
            if !image {
                width = x + bw;
            }
            y += height;
        } else if !image {
            width += bw;
        }
        y += bw;
        let hp = &mut self.items[host].popup;
        hp.background.bounds.size.width = width as f64;
        hp.background.bounds.size.height = y as f64;
        let ih = hp.background.image.bounds.size.height;
        hp.background
            .image
            .calculate_bounds(bw, (bw as f64 + ih / 2.0) as u32);
        if place {
            hp.frame = rect(hp.anchor.x, hp.anchor.y, width as f64, y as f64);
        }
    }

    /// Every display: frames, brackets, popups. Items on no display lose
    /// their frame there; `associated_bar` records where each is drawn.
    pub fn layout(&mut self) {
        for di in 0..self.displays.len() {
            let f = self.bar_frame(&self.displays[di].clone());
            self.displays[di].frame = f;
        }
        for it in &mut self.items {
            it.associated_bar = 0;
            if !it.popup.drawing {
                it.popup.adid = 0;
            }
        }
        for di in 0..self.displays.len() {
            self.calculate_bounds(di);
            let adid = self.displays[di].adid;
            for i in 0..self.items.len() {
                let drawn =
                    self.draws_item(&self.displays[di], i) && self.frame_of(i, adid).is_some();
                if drawn {
                    self.items[i].associated_bar |= 1 << (adid - 1);
                } else {
                    self.set_frame(i, adid, None);
                }
            }
        }
        // Frames of displays that went away.
        let n = self.displays.iter().map(|d| d.adid).max().unwrap_or(0) as usize;
        for it in &mut self.items {
            it.frames.truncate(n);
        }
    }

    /// The topmost item under a global point (items above brackets), as the
    /// click and hover targets.
    pub fn item_at(&self, p: CGPoint, adid: u32) -> Option<Id> {
        let hit = |i: usize| self.frame_of(i, adid).is_some_and(|f| rect_contains(f, p));
        (0..self.items.len())
            .rev()
            .find(|&i| !self.items[i].is_bracket() && self.items[i].drawing && hit(i))
            .or_else(|| {
                (0..self.items.len())
                    .find(|&i| self.items[i].is_bracket() && self.items[i].drawing && hit(i))
            })
            .map(|i| self.items[i].id)
    }
}
