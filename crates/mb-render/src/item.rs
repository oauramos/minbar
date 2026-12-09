//! A bar item (bar_item.c) and its popup (popup.c): properties, lengths,
//! bounds and drawing. Brackets (SketchyBar's groups) are items whose
//! `members` list the items they enclose.

use crate::ffi::*;
use crate::parse::{boolean, split1, to_int, to_u32, Rsp};
use crate::props::*;

pub type Id = u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Item,
    Bracket,
    /// Space, alias, graph and slider are SketchyBar components MinBar never
    /// used; they are kept as plain items so the commands still parse.
    Other(&'static str),
}

#[derive(Clone, Debug)]
pub struct Popup {
    pub drawing: bool,
    pub horizontal: bool,
    pub mouse_over: bool,
    pub overrides_cell_size: bool,
    pub anchor: CGPoint,
    pub y_offset: i32,
    /// Display (1-based) the popup is shown on; 0 when not placed.
    pub adid: u32,
    pub align: u8,
    pub blur_radius: u32,
    pub topmost: bool,
    pub items: Vec<Id>,
    pub cell_size: i32,
    pub background: Background,
    /// The popup window's frame (global, top-left origin).
    pub frame: CGRect,
}

impl Default for Popup {
    fn default() -> Popup {
        let mut background = Background::default();
        background.border_color.set_hex(0xffff0000);
        background.color.set_hex(0x44000000);
        Popup {
            drawing: false,
            horizontal: false,
            mouse_over: false,
            overrides_cell_size: false,
            anchor: CGPoint { x: 0.0, y: 0.0 },
            y_offset: 0,
            adid: 0,
            align: POS_LEFT,
            blur_radius: 0,
            topmost: true,
            items: Vec::new(),
            cell_size: 30,
            background,
            frame: rect(0.0, 0.0, 0.0, 0.0),
        }
    }
}

impl Popup {
    pub fn parse_sub(&mut self, rsp: &mut Rsp, prop: &str, value: &str) -> bool {
        match prop {
            "y_offset" => set(&mut self.y_offset, to_int(value)),
            "drawing" => {
                let d = boolean(value, self.drawing);
                if d == self.drawing {
                    return false;
                }
                self.drawing = d;
                self.adid = 0;
                true
            }
            "horizontal" => {
                self.horizontal = boolean(value, self.horizontal);
                true
            }
            "align" => {
                self.align = value.as_bytes().first().copied().unwrap_or(0);
                true
            }
            "height" => {
                let v = to_int(value);
                if self.cell_size == v && self.overrides_cell_size {
                    return false;
                }
                self.overrides_cell_size = true;
                self.cell_size = v;
                true
            }
            "blur_radius" => {
                self.blur_radius = to_int(value) as u32;
                false
            }
            "topmost" => {
                let t = boolean(value, self.topmost);
                let c = t != self.topmost;
                self.topmost = t;
                c
            }
            _ => match split1(prop, '.') {
                Some(("background", e)) => self.background.parse_sub(rsp, e, value),
                Some((sub, _)) => {
                    rsp.say(format!("[!] Popup: Invalid subdomain '{sub}'\n"));
                    false
                }
                None => {
                    rsp.say(format!("[!] Popup: Invalid property '{prop}'\n"));
                    false
                }
            },
        }
    }
}

#[derive(Clone, Debug)]
pub struct Item {
    pub id: Id,
    pub name: String,
    pub kind: Kind,
    pub needs_update: bool,
    pub drawing: bool,
    pub updates: bool,
    pub updates_only_when_shown: bool,
    pub ignore_association: bool,
    pub counter: u32,
    pub update_frequency: u32,
    pub position: u8,
    pub align: u8,
    pub associated_display: u32,
    pub associated_space: u32,
    pub associated_to_active_display: bool,
    /// Displays (bit adid-1) the item was drawn on in the last pass.
    pub associated_bar: u32,
    pub blur_radius: u32,
    /// `mach_helper`: the bootstrap name events go to, and its port.
    pub event_port: Option<(String, u32)>,
    pub shadow: bool,
    pub scroll_texts: bool,
    pub mouse_over: bool,
    pub has_const_width: bool,
    pub custom_width: u32,
    pub y_offset: i32,
    pub script: Option<String>,
    pub click_script: Option<String>,
    pub icon: Text,
    pub label: Text,
    pub background: Background,
    pub popup: Popup,
    /// Brackets: the enclosed items, in order.
    pub members: Vec<Id>,
    /// The bracket this item is in (the last one that took it).
    pub group: Option<Id>,
    /// The item whose popup holds this one.
    pub parent: Option<Id>,
    pub update_mask: u64,
    /// The item's own variables (NAME), sent with every event.
    pub env: Vec<(String, String)>,
    /// Window frame per display (index adid-1), global top-left coordinates.
    pub frames: Vec<Option<CGRect>>,
    /// The last size drawn per display: a hidden item's window keeps it
    /// (SketchyBar moves the window away without resizing it).
    pub last_sizes: Vec<CGSize>,
}

impl Item {
    pub fn new(id: Id) -> Item {
        Item {
            id,
            name: String::new(),
            kind: Kind::Item,
            needs_update: true,
            drawing: true,
            updates: true,
            updates_only_when_shown: false,
            ignore_association: false,
            counter: 0,
            update_frequency: 0,
            position: POS_LEFT,
            align: POS_LEFT,
            associated_display: 0,
            associated_space: 0,
            associated_to_active_display: false,
            associated_bar: 0,
            blur_radius: 0,
            event_port: None,
            shadow: false,
            scroll_texts: false,
            mouse_over: false,
            has_const_width: false,
            custom_width: 0,
            y_offset: 0,
            script: None,
            click_script: None,
            icon: Text::default(),
            label: Text::default(),
            background: Background::default(),
            popup: Popup::default(),
            members: Vec::new(),
            group: None,
            parent: None,
            update_mask: 0,
            env: Vec::new(),
            frames: Vec::new(),
            last_sizes: Vec::new(),
        }
    }

    /// `bar_item_inherit_from_item`: a copy of `--default`, keeping identity.
    pub fn inherit(id: Id, ancestor: &Item) -> Item {
        let mut it = ancestor.clone();
        it.id = id;
        it.name = String::new();
        it.script = ancestor.script.clone();
        it.click_script = ancestor.click_script.clone();
        it.icon.copy_from(&ancestor.icon);
        it.label.copy_from(&ancestor.label);
        it.popup.items.clear();
        it.popup.adid = 0;
        it.members.clear();
        it.group = None;
        it.parent = None;
        it.env.clear();
        it.frames.clear();
        it.last_sizes.clear();
        it.associated_bar = 0;
        it.mouse_over = false;
        it.needs_update = true;
        it
    }

    pub fn set_name(&mut self, name: &str) -> bool {
        if name.is_empty() {
            return false;
        }
        self.name = name.to_string();
        set_env(&mut self.env, "NAME", name);
        true
    }

    pub fn is_shown(&self) -> bool {
        self.associated_bar != 0
    }

    pub fn is_bracket(&self) -> bool {
        self.kind == Kind::Bracket
    }

    fn content_length(&self) -> u32 {
        (self.icon.get_length(false) as i64 + self.label.get_length(false) as i64).max(0) as u32
    }

    /// `bar_item_get_length`.
    pub fn get_length(&self, ignore_override: bool) -> u32 {
        let mut content = self.content_length();
        if self.background.enabled && self.background.image.enabled {
            let w = self.background.image.get_size().width;
            if w > content as f64 {
                content = w as u32;
            }
        }
        if self.has_const_width && (!ignore_override || self.custom_width > content) {
            return self.custom_width;
        }
        content
    }

    pub fn get_height(&self) -> u32 {
        let text = self.label.get_height().max(self.icon.get_height());
        let mut bg = 0;
        if self.background.enabled {
            let img = if self.background.image.enabled {
                self.background.image.get_size().height as u32
            } else {
                0
            };
            bg = img.max(self.background.bounds.size.height as u32);
        }
        text.max(bg)
    }

    pub fn shadow_offsets(&self) -> CGPoint {
        let neg = |s: &Shadow| {
            if s.enabled {
                (-s.offset.x).max(0.0)
            } else {
                0.0
            }
        };
        let pos = |s: &Shadow| if s.enabled { s.offset.x.max(0.0) } else { 0.0 };
        let bx = if self.background.enabled {
            (-self.background.x_offset).max(0) as f64
        } else {
            0.0
        };
        let px = if self.background.enabled {
            self.background.x_offset.max(0) as f64
        } else {
            0.0
        };
        let x = neg(&self.background.shadow)
            + neg(&self.icon.shadow)
            + neg(&self.icon.background.shadow)
            + neg(&self.label.background.shadow)
            + neg(&self.label.shadow)
            + bx;
        let y = pos(&self.background.shadow)
            + pos(&self.icon.shadow)
            + pos(&self.icon.background.shadow)
            + pos(&self.label.background.shadow)
            + pos(&self.label.shadow)
            + px;
        CGPoint {
            x: (x as i32) as f64,
            y: (y as i32) as f64,
        }
    }

    /// `bar_item_calculate_bounds`: places icon, label and background inside
    /// the item's window; returns the item's length.
    pub fn calculate_bounds(
        &mut self,
        bar_height: u32,
        bar_border_width: u32,
        x: u32,
        y: u32,
    ) -> u32 {
        let mut content_x = x;
        let content_y = y;
        let length = self.get_length(false);
        let content_length = self.content_length();
        if length > content_length {
            if self.align == POS_CENTER {
                content_x += (length - content_length) / 2;
            } else if self.align == POS_RIGHT {
                content_x += length - content_length;
            }
        }
        let icon_x = content_x;
        let label_x = icon_x + self.icon.get_length(false);
        let cy = (content_y as i64 + self.y_offset as i64) as u32;
        self.icon.calculate_bounds(icon_x, cy);
        self.label.calculate_bounds(label_x, cy);
        if self.background.enabled {
            let h = if self.background.overrides_height {
                self.background.bounds.size.height as u32
            } else {
                bar_height.wrapping_sub(bar_border_width + 1)
            };
            self.background.calculate_bounds(x, cy, length, h);
        }
        length
    }

    pub fn draw(&self, c: Ctx) {
        self.background.draw(c);
        if self.is_bracket() {
            return;
        }
        self.icon.draw(c);
        self.label.draw(c);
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

    /// The part of `bar_item_parse_set_message` that touches only this item.
    /// Returns None for the properties the model handles (position,
    /// mach_helper, …), else whether the item needs a redraw.
    pub fn parse_own(&mut self, rsp: &mut Rsp, prop: &str, value: &str) -> Option<bool> {
        if let Some((sub, entry)) = split1(prop, '.') {
            return Some(match sub {
                "icon" => self.icon.parse_sub(rsp, entry, value),
                "label" => self.label.parse_sub(rsp, entry, value),
                "background" => self.background.parse_sub(rsp, entry, value),
                "popup" => self.popup.parse_sub(rsp, entry, value),
                "graph" | "alias" | "slider" => {
                    rsp.say(format!(
                        "[!] Item ({}): Trying to set a {sub} property on a non-{sub} item\n",
                        self.name
                    ));
                    false
                }
                _ => {
                    rsp.say(format!(
                        "[!] Item ({}): Invalid subdomain '{sub}'\n",
                        self.name
                    ));
                    false
                }
            });
        }
        Some(match prop {
            "icon" => self.icon.parse_sub(rsp, "string", value),
            "label" => self.label.parse_sub(rsp, "string", value),
            "updates" => {
                if value == "when_shown" {
                    self.updates = true;
                    self.updates_only_when_shown = true;
                } else {
                    self.updates = boolean(value, self.updates);
                    self.updates_only_when_shown = false;
                }
                false
            }
            "drawing" => {
                let d = boolean(value, self.drawing);
                let c = d != self.drawing;
                self.drawing = d;
                c
            }
            "scroll_texts" => {
                self.scroll_texts = boolean(value, self.scroll_texts);
                false
            }
            "width" => {
                if value == "dynamic" {
                    self.set_width(-1)
                } else {
                    self.set_width(to_int(value))
                }
            }
            "script" => {
                self.script = Some(resolve_path(value));
                false
            }
            "click_script" => {
                self.click_script = Some(resolve_path(value));
                false
            }
            "update_freq" => {
                self.update_frequency = to_u32(value);
                false
            }
            "align" => {
                let a = value.as_bytes().first().copied().unwrap_or(0);
                set(&mut self.align, a)
            }
            "associated_space" | "space" => {
                let prev = self.associated_space;
                self.associated_space = 0;
                for s in value.split(',').filter(|s| !s.is_empty()) {
                    self.associated_space |= 1u32.wrapping_shl(to_u32(s));
                }
                prev != self.associated_space
            }
            "associated_display" | "display" => {
                let prev = self.associated_display;
                self.associated_display = 0;
                self.associated_to_active_display = false;
                for s in value.split(',').filter(|s| !s.is_empty()) {
                    if s == "active" {
                        self.associated_to_active_display = true;
                    } else {
                        self.associated_display |= 1u32.wrapping_shl(to_u32(s));
                    }
                }
                prev != self.associated_display
            }
            "y_offset" => set(&mut self.y_offset, to_int(value)),
            "padding_left" => set(&mut self.background.padding_left, to_int(value)),
            "padding_right" => set(&mut self.background.padding_right, to_int(value)),
            "blur_radius" => set(&mut self.blur_radius, to_int(value) as u32),
            "shadow" => {
                let s = boolean(value, self.shadow);
                let c = s != self.shadow;
                self.shadow = s;
                c
            }
            "ignore_association" => {
                self.ignore_association = boolean(value, self.ignore_association);
                true
            }
            _ => return None,
        })
    }
}

pub fn set_env(env: &mut Vec<(String, String)>, k: &str, v: &str) {
    if let Some(e) = env.iter_mut().find(|(key, _)| key == k) {
        e.1 = v.to_string();
    } else {
        env.push((k.to_string(), v.to_string()));
    }
}
