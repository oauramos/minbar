//! The bar's state and the commands that change it: SketchyBar's
//! bar_manager.c and message.c. Everything here runs on the main thread; the
//! window side (ui.rs) reads the result after each change.

use std::time::Instant;

use crate::anim::{Animator, Target, Val};
use crate::ffi::*;
use crate::item::{set_env, Id, Item, Kind};
use crate::parse::{boolean, split1, to_int, to_u32, Rsp};
use crate::props::*;

/// What a command asks the outside world to do.
#[derive(Debug)]
pub enum Out {
    /// An event for an item's `mach_helper`.
    Event {
        item: Id,
        helper: String,
        port: u32,
        vars: Vec<(String, String)>,
    },
    /// An item's `script`/`click_script`, run with `sh -c`.
    Script {
        command: String,
        vars: Vec<(String, String)>,
    },
    /// `--reload [config]`.
    Reload(Option<String>),
    /// `--load-font <path>`.
    LoadFont(String),
    /// `--exit`.
    Exit,
    /// `--trigger` of a system event: the system side answers with the
    /// current value (`volume_change`, `wifi_change`, …).
    ForcedSystem(String),
}

/// The bar itself (`--bar`).
#[derive(Clone, Debug)]
pub struct BarSettings {
    pub position: u8,
    pub margin: i32,
    pub blur_radius: u32,
    pub shadow: bool,
    pub sticky: bool,
    pub topmost: bool,
    /// "window" or "all" (the level a topmost bar takes).
    pub topmost_level: &'static str,
    pub hidden: bool,
    pub font_smoothing: bool,
    pub show_in_fullscreen: bool,
    pub displays: u32,
    pub display_main: bool,
    pub notch_width: u32,
    pub notch_offset: u32,
    pub notch_display_height: u32,
    pub background: Background,
}

impl Default for BarSettings {
    fn default() -> BarSettings {
        let mut background = Background::default();
        background.bounds.size.height = 25.0;
        background.overrides_height = true;
        background.padding_left = 20;
        background.padding_right = 20;
        background.border_color.set_hex(0xffff0000);
        background.color.set_hex(0x44000000);
        BarSettings {
            position: POS_TOP,
            margin: 0,
            blur_radius: 0,
            shadow: false,
            sticky: true,
            topmost: false,
            topmost_level: "all",
            hidden: false,
            font_smoothing: false,
            show_in_fullscreen: false,
            displays: u32::MAX,
            display_main: false,
            notch_width: 200,
            notch_offset: 0,
            notch_display_height: 0,
            background,
        }
    }
}

impl BarSettings {
    pub fn height(&self) -> u32 {
        self.background.bounds.size.height as u32
    }
}

/// A display with a bar on it.
#[derive(Clone, Debug)]
pub struct Display {
    pub did: u32,
    /// Arrangement index, 1-based (SketchyBar's adid).
    pub adid: u32,
    /// Display bounds, global coordinates with a top-left origin.
    pub bounds: CGRect,
    pub builtin: bool,
    /// False on a fullscreen space (unless show_in_fullscreen).
    pub shown: bool,
    pub hidden: bool,
    /// The bar's frame, global top-left coordinates.
    pub frame: CGRect,
    pub mouse_over: bool,
    /// The visible menu bar's height on this display (0 when it autohides).
    pub menu_bar: f64,
}

pub const SYSTEM_EVENTS: [&str; 18] = [
    "front_app_switched",
    "space_change",
    "display_change",
    "system_woke",
    "mouse.entered",
    "mouse.exited",
    "mouse.clicked",
    "mouse.scrolled",
    "system_will_sleep",
    "mouse.entered.global",
    "mouse.exited.global",
    "mouse.scrolled.global",
    "volume_change",
    "brightness_change",
    "power_source_change",
    "wifi_change",
    "media_change",
    "space_windows_change",
];

pub struct Model {
    pub bar: BarSettings,
    pub default_item: Item,
    pub items: Vec<Item>,
    pub events: Vec<String>,
    pub displays: Vec<Display>,
    pub active_adid: u32,
    pub anim: Animator,
    pub out: Vec<Out>,
    /// The bar's own geometry or look changed (frames, background).
    pub bar_dirty: bool,
    /// Something needs to be laid out and drawn again.
    pub needs_refresh: bool,
    next_id: Id,
}

impl Default for Model {
    fn default() -> Model {
        Model::new()
    }
}

impl Model {
    pub fn new() -> Model {
        let mut default_item = Item::new(0);
        default_item.set_name("defaults");
        Model {
            bar: BarSettings::default(),
            default_item,
            items: Vec::new(),
            events: SYSTEM_EVENTS.iter().map(|s| s.to_string()).collect(),
            displays: Vec::new(),
            active_adid: 1,
            anim: Animator::default(),
            out: Vec::new(),
            bar_dirty: true,
            needs_refresh: true,
            next_id: 1,
        }
    }

    // ------------------------------------------------------------ lookup

    pub fn index_of(&self, name: &str) -> Option<usize> {
        self.items.iter().position(|i| i.name == name)
    }

    pub fn index_of_id(&self, id: Id) -> Option<usize> {
        self.items.iter().position(|i| i.id == id)
    }

    pub fn by_id(&self, id: Id) -> Option<&Item> {
        self.items.iter().find(|i| i.id == id)
    }

    pub fn by_id_mut(&mut self, id: Id) -> Option<&mut Item> {
        self.items.iter_mut().find(|i| i.id == id)
    }

    pub fn event_flag(&self, name: &str) -> u64 {
        self.events
            .iter()
            .position(|e| e == name)
            .filter(|&i| i < 64)
            .map(|i| 1u64 << i)
            .unwrap_or(0)
    }

    /// `/regex/` (POSIX basic, unanchored) to the matching items' indices.
    fn regex_items(&self, rsp: &mut Rsp, token: &str) -> Vec<usize> {
        let pat = &token[1..token.len() - 1];
        let Ok(re) = regex_lite::Regex::new(&bre_to_regex(pat)) else {
            rsp.say(format!("[!] Regex: Could not compile regex '{token}'\n"));
            return Vec::new();
        };
        let v: Vec<usize> = (0..self.items.len())
            .filter(|&i| re.is_match(&self.items[i].name))
            .collect();
        if v.is_empty() {
            rsp.say(format!("[?] Regex: No match found for regex '{token}'\n"));
        }
        v
    }

    fn is_regex(token: &str) -> bool {
        token.len() > 1 && token.starts_with('/') && token.ends_with('/')
    }

    // ------------------------------------------------------------ messages

    /// One client message (`sketchybar …` argv): apply it, return the
    /// response text (empty when all went well).
    pub fn handle(&mut self, args: &[String]) -> String {
        let mut rsp = Rsp::default();
        self.anim.curve = 0;
        self.anim.duration = 0;
        let mut i = 0;
        let line = |i: &mut usize| -> Vec<String> {
            let mut v = Vec::new();
            while *i < args.len() && !args[*i].starts_with('-') {
                v.push(args[*i].clone());
                *i += 1;
            }
            v
        };
        while i < args.len() {
            let cmd = args[i].clone();
            i += 1;
            match cmd.as_str() {
                "--set" => {
                    let name = args.get(i).cloned().unwrap_or_default();
                    i += 1;
                    let targets: Vec<usize> = if Self::is_regex(&name) {
                        self.regex_items(&mut rsp, &name)
                    } else if let Some(idx) = self.index_of(&name) {
                        vec![idx]
                    } else {
                        rsp.say(format!("[!] Set: Item not found '{name}'\n"));
                        Vec::new()
                    };
                    let props = line(&mut i);
                    if targets.is_empty() {
                        continue;
                    }
                    let ids: Vec<Id> = targets.iter().map(|&t| self.items[t].id).collect();
                    'props: for p in &props {
                        for &id in &ids {
                            let Some((k, v)) = p.split_once('=') else {
                                let n = self.by_id(id).map(|i| i.name.clone()).unwrap_or_default();
                                rsp.say(format!(
                                    "[!] Set ({n}): Expected <key>=<value> pair, but got: '{p}'\n"
                                ));
                                continue 'props;
                            };
                            self.set_prop(&mut rsp, Target::Item(id), k, v);
                        }
                    }
                }
                "--default" => {
                    for p in line(&mut i) {
                        let Some((k, v)) = p.split_once('=') else {
                            rsp.say(format!(
                                "[!] Set (default): Expected <key>=<value> pair, but got: '{p}'\n"
                            ));
                            break;
                        };
                        self.set_prop(&mut rsp, Target::Default, k, v);
                    }
                }
                "--animate" => {
                    let l = line(&mut i);
                    self.anim.curve = l.first().and_then(|s| s.bytes().next()).unwrap_or(0);
                    self.anim.duration = l.get(1).map(|s| to_u32(s)).unwrap_or(0);
                }
                "--bar" => {
                    for p in line(&mut i) {
                        let Some((k, v)) = p.split_once('=') else {
                            rsp.say(format!(
                                "[!] Bar: Expected <key>=<value> pair, but got: '{p}'\n"
                            ));
                            break;
                        };
                        self.set_prop(&mut rsp, Target::Bar, k, v);
                    }
                    self.bar_dirty = true;
                }
                "--add" => {
                    let l = line(&mut i);
                    self.add(&mut rsp, &l);
                }
                "--clone" => {
                    let l = line(&mut i);
                    self.clone_item(&mut rsp, &l);
                }
                "--subscribe" => {
                    let l = line(&mut i);
                    self.subscribe(&mut rsp, &l);
                }
                "--push" => {
                    let l = line(&mut i);
                    let n = l.first().cloned().unwrap_or_default();
                    if self.index_of(&n).is_none() {
                        rsp.say(format!("[!] Push: Item '{n}' not found\n"));
                    } else {
                        rsp.say(format!("[!] Push: Item '{n}' not a graph\n"));
                    }
                }
                "--update" => {
                    self.update(true);
                    self.bar_dirty = true;
                }
                "--trigger" => {
                    let l = line(&mut i);
                    self.trigger_cmd(&l);
                }
                "--query" => {
                    let l = line(&mut i);
                    let what = l.first().map(String::as_str).unwrap_or("");
                    self.query(&mut rsp, what, l.get(1).map(String::as_str).unwrap_or(""));
                }
                "--reorder" => {
                    let l = line(&mut i);
                    self.reorder(&mut rsp, &l);
                }
                "--move" => {
                    let l = line(&mut i);
                    self.move_cmd(&mut rsp, &l);
                }
                "--remove" => {
                    let l = line(&mut i);
                    self.remove_cmd(&mut rsp, l.first().map(String::as_str).unwrap_or(""));
                    self.bar_dirty = true;
                }
                "--rename" => {
                    let l = line(&mut i);
                    let (old, new) = (
                        l.first().cloned().unwrap_or_default(),
                        l.get(1).cloned().unwrap_or_default(),
                    );
                    match (self.index_of(&old), self.index_of(&new)) {
                        (Some(idx), None) if !new.is_empty() => {
                            self.items[idx].set_name(&new);
                        }
                        _ => rsp.say(format!(
                            "[!] Rename: Failed to rename item: {old} -> {new}\n"
                        )),
                    }
                }
                "--exit" => self.out.push(Out::Exit),
                "--hotload" => {
                    line(&mut i);
                }
                "--load-font" => {
                    let l = line(&mut i);
                    if let Some(p) = l.first() {
                        self.out.push(Out::LoadFont(p.clone()));
                    }
                }
                "--reload" => {
                    let l = line(&mut i);
                    self.out.push(Out::Reload(l.first().cloned()));
                }
                other => {
                    line(&mut i);
                    rsp.say(format!("[!] Unknown domain '{other}'\n"));
                }
            }
        }
        self.anim.lock(Instant::now());
        self.needs_refresh = true;
        rsp.0
    }

    // ------------------------------------------------------------ properties

    /// A property of an item, `--default` or the bar, through the animator
    /// when `--animate` is in effect.
    pub fn set_prop(&mut self, rsp: &mut Rsp, target: Target, key: &str, value: &str) {
        if self.anim.active() {
            if let Some(from) = self.numeric(target, key) {
                let to = from.parse_like(value);
                self.anim.add(target, key, from, to);
                return;
            }
        }
        self.anim.cancel(target, key);
        self.apply_prop(rsp, target, key, value);
    }

    /// The value now, for the properties `--animate` can move.
    fn numeric(&self, target: Target, key: &str) -> Option<Val> {
        let item = match target {
            Target::Item(id) => self.by_id(id)?,
            Target::Default => &self.default_item,
            Target::Bar => {
                let b = &self.bar;
                return Some(match key {
                    "height" => Val::Int(b.height() as i32),
                    "margin" => Val::Int(b.margin),
                    "y_offset" => Val::Int(b.background.y_offset),
                    "blur_radius" => Val::Int(b.blur_radius as i32),
                    "notch_width" => Val::Int(b.notch_width as i32),
                    "notch_offset" => Val::Int(b.notch_offset as i32),
                    _ => background_numeric(&b.background, key)?,
                });
            }
        };
        Some(match key {
            "y_offset" => Val::Int(item.y_offset),
            "padding_left" => Val::Int(item.background.padding_left),
            "padding_right" => Val::Int(item.background.padding_right),
            "blur_radius" => Val::Int(item.blur_radius as i32),
            "width" => Val::Int(
                item.get_length(false) as i32
                    + if item.has_const_width {
                        0
                    } else {
                        item.background.padding_left + item.background.padding_right
                    },
            ),
            _ => {
                let (sub, rest) = split1(key, '.')?;
                match sub {
                    "background" => background_numeric(&item.background, rest)?,
                    "icon" => text_numeric(&item.icon, rest)?,
                    "label" => text_numeric(&item.label, rest)?,
                    "popup" => match rest {
                        "y_offset" => Val::Int(item.popup.y_offset),
                        "height" => Val::Int(item.popup.cell_size),
                        _ => background_numeric(
                            &item.popup.background,
                            rest.strip_prefix("background.")?,
                        )?,
                    },
                    _ => return None,
                }
            }
        })
    }

    /// Apply one `key=value` now (bar_item_parse_set_message and friends).
    pub fn apply_prop(&mut self, rsp: &mut Rsp, target: Target, key: &str, value: &str) {
        match target {
            Target::Bar => self.bar_prop(rsp, key, value),
            Target::Default => {
                let mut it = std::mem::replace(&mut self.default_item, Item::new(0));
                self.item_prop(rsp, &mut it, key, value, true);
                self.default_item = it;
            }
            Target::Item(id) => {
                let Some(idx) = self.index_of_id(id) else {
                    return;
                };
                let mut it = std::mem::replace(&mut self.items[idx], Item::new(id));
                let changed = self.item_prop(rsp, &mut it, key, value, false);
                if changed {
                    it.needs_update = true;
                }
                self.items[idx] = it;
                self.needs_refresh = true;
            }
        }
    }

    /// An item property; the ones that reach other items (position into a
    /// popup, `mach_helper`) are handled here.
    fn item_prop(
        &mut self,
        rsp: &mut Rsp,
        it: &mut Item,
        key: &str,
        value: &str,
        is_default: bool,
    ) -> bool {
        if let Some(c) = it.parse_own(rsp, key, value) {
            return c;
        }
        match key {
            "position" => {
                let p = value.as_bytes().first().copied().unwrap_or(0);
                if !matches!(
                    p,
                    POS_LEFT
                        | POS_RIGHT
                        | POS_CENTER
                        | POS_CENTER_LEFT
                        | POS_CENTER_RIGHT
                        | POS_POPUP
                ) {
                    return true;
                }
                if let Some(parent) = it.parent.take() {
                    if let Some(host) = self.by_id_mut(parent) {
                        host.popup.items.retain(|&x| x != it.id);
                    }
                }
                it.position = p;
                if p != POS_POPUP {
                    it.align = p;
                }
                if let Some((k, host)) = split1(value, '.') {
                    if k.as_bytes().first() == Some(&POS_POPUP) {
                        match self.index_of(host) {
                            Some(h) if !is_default => {
                                if !self.items[h].popup.items.contains(&it.id) {
                                    self.items[h].popup.items.push(it.id);
                                }
                                it.parent = Some(self.items[h].id);
                            }
                            _ => {
                                rsp.say(format!(
                                    "[!] Item Position ({}): Item '{host}' is not a valid popup host\n",
                                    it.name
                                ));
                                return false;
                            }
                        }
                    }
                }
                true
            }
            "mach_helper" => {
                if !value.is_empty() {
                    let port = sbar::lookup_port(value).unwrap_or(0);
                    it.event_port = Some((value.to_string(), port));
                }
                false
            }
            "reset" if is_default => {
                *it = Item::new(0);
                it.set_name("defaults");
                false
            }
            _ => {
                rsp.say(format!(
                    "[!] Item ({}): Invalid property '{key}' \n",
                    it.name
                ));
                false
            }
        }
    }

    fn bar_prop(&mut self, rsp: &mut Rsp, key: &str, value: &str) {
        let b = &mut self.bar;
        match key {
            "margin" => b.margin = to_int(value),
            "y_offset" => b.background.y_offset = to_int(value),
            "blur_radius" => b.blur_radius = to_int(value) as u32,
            "font_smoothing" => b.font_smoothing = boolean(value, b.font_smoothing),
            "shadow" => b.shadow = boolean(value, b.shadow),
            "notch_width" => b.notch_width = to_int(value) as u32,
            "notch_offset" => b.notch_offset = to_int(value) as u32,
            "notch_display_height" => b.notch_display_height = to_int(value) as u32,
            "hidden" => {
                if value == "current" {
                    let adid = self.active_adid;
                    if let Some(d) = self.displays.iter_mut().find(|d| d.adid == adid) {
                        d.hidden = !d.hidden;
                    }
                } else {
                    b.hidden = boolean(value, b.hidden);
                    for d in &mut self.displays {
                        d.hidden = b.hidden;
                    }
                }
            }
            "topmost" => {
                if value == "window" {
                    b.topmost = true;
                    b.topmost_level = "window";
                } else {
                    b.topmost = boolean(value, b.topmost);
                    b.topmost_level = "all";
                }
            }
            "sticky" => b.sticky = boolean(value, b.sticky),
            "display" => {
                let mut pattern = 0u32;
                b.display_main = false;
                for d in value.split(',').filter(|s| !s.is_empty()) {
                    match d {
                        "all" => pattern = u32::MAX,
                        "main" => {
                            b.display_main = true;
                            pattern = 0;
                        }
                        n => pattern |= 1u32.wrapping_shl(to_u32(n).wrapping_sub(1)),
                    }
                }
                b.displays = pattern;
            }
            "position" => {
                if let Some(&p) = value.as_bytes().first() {
                    b.position = p;
                }
            }
            "clip" => rsp.say("[!] Bar: Invalid property 'clip'\n"),
            "height" => {
                b.background.set_height(to_int(value) as u32);
            }
            "show_in_fullscreen" => b.show_in_fullscreen = boolean(value, b.show_in_fullscreen),
            _ => {
                b.background.parse_sub(rsp, key, value);
            }
        }
        self.bar_dirty = true;
        self.needs_refresh = true;
        for it in &mut self.items {
            it.needs_update = true;
        }
    }

    // ------------------------------------------------------------ domains

    fn new_item(&mut self) -> Item {
        let id = self.next_id;
        self.next_id += 1;
        Item::inherit(id, &self.default_item)
    }

    fn add(&mut self, rsp: &mut Rsp, l: &[String]) {
        let command = l.first().map(String::as_str).unwrap_or("");
        if command == "event" {
            if let Some(ev) = l.get(1) {
                if self.event_flag(ev) == 0 {
                    self.events.push(ev.clone());
                }
            }
            return;
        }
        let name = l.get(1).cloned().unwrap_or_default();
        let position = l.get(2).cloned().unwrap_or_default();
        if self.index_of(&name).is_some() {
            rsp.say(format!("[?] Add: Item '{name}' already exists\n"));
            return;
        }
        let mut it = self.new_item();
        it.kind = match command {
            "item" => Kind::Item,
            "bracket" => Kind::Bracket,
            "space" => Kind::Other("space"),
            "alias" => Kind::Other("alias"),
            "graph" => Kind::Other("graph"),
            "slider" => Kind::Other("slider"),
            other => {
                rsp.say(format!(
                    "[?] Add {name}: Invalid type '{other}', assuming 'item'\n"
                ));
                Kind::Item
            }
        };
        if !it.is_bracket() {
            let p = position.as_bytes().first().copied().unwrap_or(0);
            if !matches!(
                p,
                POS_LEFT | POS_RIGHT | POS_CENTER | POS_CENTER_LEFT | POS_CENTER_RIGHT | POS_POPUP
            ) {
                rsp.say(format!("[!] Add {name}: Illegal position '{position}'\n"));
                return;
            }
            it.position = p;
            if p != POS_POPUP {
                it.align = p;
            }
        }
        if !it.set_name(&name) {
            rsp.say(format!("[!] Add: Illegal name '{name}'\n"));
            return;
        }
        let id = it.id;
        if it.is_bracket() {
            let mut members: Vec<Id> = Vec::new();
            let mut first = true;
            let mut popup_host: Option<Id> = None;
            for m in &l[2..] {
                let found: Vec<usize> = if Self::is_regex(m) {
                    self.regex_items(rsp, m)
                } else if let Some(idx) = self.index_of(m) {
                    vec![idx]
                } else {
                    rsp.say(format!(
                        "[?] Add (Group) {name}: Failed to add member '{m}', item not found\n"
                    ));
                    Vec::new()
                };
                if found.is_empty() {
                    if first {
                        return;
                    }
                    continue;
                }
                for idx in found {
                    if first {
                        if self.items[idx].position == POS_POPUP {
                            popup_host = self.items[idx].parent;
                        }
                        first = false;
                    }
                    // A bracket among the members brings its own members.
                    let mid = self.items[idx].id;
                    let add: Vec<Id> = if self.items[idx].is_bracket() {
                        self.items[idx].members.clone()
                    } else {
                        vec![mid]
                    };
                    for a in add {
                        if !members.contains(&a) {
                            members.push(a);
                        }
                    }
                }
            }
            for &m in &members {
                if let Some(x) = self.by_id_mut(m) {
                    x.group = Some(id);
                }
            }
            it.members = members;
            if let Some(h) = popup_host {
                it.position = POS_POPUP;
                it.parent = Some(h);
                if let Some(host) = self.by_id_mut(h) {
                    host.popup.items.push(id);
                }
            }
        }
        if position.as_bytes().first() == Some(&POS_POPUP) {
            if let Some((_, host)) = split1(&position, '.') {
                match self.index_of(host) {
                    Some(h) => {
                        let hid = self.items[h].id;
                        self.items[h].popup.items.push(id);
                        it.parent = Some(hid);
                    }
                    None => {
                        rsp.say(format!(
                            "[!] Add (Popup) {name}: Item '{host}' is not a valid popup host\n"
                        ));
                        return;
                    }
                }
            }
        }
        it.needs_update = true;
        self.items.push(it);
        self.needs_refresh = true;
    }

    fn clone_item(&mut self, rsp: &mut Rsp, l: &[String]) {
        let (name, parent) = (
            l.first().cloned().unwrap_or_default(),
            l.get(1).cloned().unwrap_or_default(),
        );
        let Some(p) = self.index_of(&parent) else {
            rsp.say(format!("[!] Clone: Parent Item '{parent}' not found\n"));
            return;
        };
        if self.index_of(&name).is_some() {
            rsp.say(format!("[?] Clone: Item '{name}' already exists\n"));
            return;
        }
        let id = self.next_id;
        self.next_id += 1;
        let mut it = Item::inherit(id, &self.items[p]);
        it.set_name(&name);
        let pid = self.items[p].id;
        self.items.push(it);
        match l.get(2).map(String::as_str) {
            Some("before") => self.move_item(id, pid, true),
            Some("after") => self.move_item(id, pid, false),
            _ => {}
        }
    }

    fn subscribe(&mut self, rsp: &mut Rsp, l: &[String]) {
        let name = l.first().cloned().unwrap_or_default();
        let Some(idx) = self.index_of(&name) else {
            rsp.say(format!("[!] Subscribe: Item not found '{name}'\n"));
            return;
        };
        for ev in &l[1..] {
            let flag = self.event_flag(ev);
            if flag == 0 {
                rsp.say(format!("[?] Event: '{ev}' not found\n"));
            }
            self.items[idx].update_mask |= flag;
        }
    }

    fn move_item(&mut self, item: Id, reference: Id, before: bool) {
        let Some(from) = self.index_of_id(item) else {
            return;
        };
        let it = self.items.remove(from);
        let Some(r) = self.index_of_id(reference) else {
            self.items.insert(from, it);
            return;
        };
        let at = if before { r } else { r + 1 };
        self.items.insert(at, it);
        self.needs_refresh = true;
    }

    fn move_cmd(&mut self, rsp: &mut Rsp, l: &[String]) {
        let (name, dir, reference) = (
            l.first().cloned().unwrap_or_default(),
            l.get(1).cloned().unwrap_or_default(),
            l.get(2).cloned().unwrap_or_default(),
        );
        match (self.index_of(&name), self.index_of(&reference)) {
            (Some(a), Some(b)) => {
                let (ia, ib) = (self.items[a].id, self.items[b].id);
                if ia != ib {
                    self.move_item(ia, ib, dir == "before");
                }
                if let Some(x) = self.by_id_mut(ia) {
                    x.needs_update = true;
                }
            }
            _ => rsp.say(format!(
                "[!] Move: Item '{name}' or '{reference}' not found\n"
            )),
        }
    }

    fn reorder(&mut self, rsp: &mut Rsp, l: &[String]) {
        let mut ordering: Vec<Id> = Vec::new();
        for n in l {
            match self.index_of(n) {
                Some(i) => ordering.push(self.items[i].id),
                None => rsp.say(format!("[!] Order: Item '{n}' not found\n")),
            }
        }
        // bar_manager_sort: the listed items take, in the listed order, the
        // slots the listed items occupied.
        let mut next = 0;
        for i in 0..self.items.len() {
            if next >= ordering.len() {
                break;
            }
            if ordering.contains(&self.items[i].id) {
                let want = ordering[next];
                if self.items[i].id != want {
                    let j = self.index_of_id(want).expect("ordered item");
                    self.items.swap(i, j);
                }
                next += 1;
            }
        }
        self.needs_refresh = true;
    }

    fn remove_cmd(&mut self, rsp: &mut Rsp, name: &str) {
        let targets: Vec<Id> = if Self::is_regex(name) {
            self.regex_items(rsp, name)
                .into_iter()
                .map(|i| self.items[i].id)
                .collect()
        } else if let Some(i) = self.index_of(name) {
            vec![self.items[i].id]
        } else {
            rsp.say(format!("[!] Remove: Item '{name}' not found\n"));
            return;
        };
        for id in targets {
            self.remove_item(id);
        }
    }

    /// `bar_manager_remove_item`: with its popup's items, out of any bracket
    /// and any popup.
    pub fn remove_item(&mut self, id: Id) {
        let Some(idx) = self.index_of_id(id) else {
            return;
        };
        let it = self.items.remove(idx);
        self.anim.cancel_target(Target::Item(id));
        for other in &mut self.items {
            other.popup.items.retain(|&x| x != id);
            other.members.retain(|&x| x != id);
            if other.group == Some(id) {
                other.group = None;
            }
        }
        for child in it.popup.items {
            self.remove_item(child);
        }
        self.needs_refresh = true;
        self.bar_dirty = true;
    }

    // ------------------------------------------------------------ events

    fn trigger_cmd(&mut self, l: &[String]) {
        let Some(event) = l.first() else { return };
        let mut vars = Vec::new();
        for t in &l[1..] {
            if let Some((k, v)) = t.split_once('=') {
                set_env(&mut vars, k, v);
            }
        }
        match event.as_str() {
            "space_change"
            | "display_change"
            | "space_windows_change"
            | "volume_change"
            | "media_change"
            | "wifi_change"
            | "power_source_change"
            | "brightness_change" => {
                self.out.push(Out::ForcedSystem(event.clone()));
            }
            _ => self.trigger(event, Some(vars)),
        }
    }

    /// `bar_manager_custom_events_trigger`.
    pub fn trigger(&mut self, event: &str, vars: Option<Vec<(String, String)>>) {
        let flag = self.event_flag(event);
        if flag == 0 {
            return;
        }
        for i in 0..self.items.len() {
            if self.items[i].update_mask & flag != 0 {
                self.item_update(i, Some(event), false, vars.clone());
            }
        }
    }

    /// `bar_item_update`: run the item's script / send to its helper when
    /// the event (or the routine clock) calls for it.
    pub fn item_update(
        &mut self,
        i: usize,
        sender: Option<&str>,
        forced: bool,
        vars: Option<Vec<(String, String)>>,
    ) {
        let it = &mut self.items[i];
        let shown = it.is_shown();
        it.counter = it.counter.wrapping_add(1);
        if (!it.updates || (it.update_frequency == 0 && sender.is_none())) && !forced {
            return;
        }
        let scheduled = it.update_frequency <= it.counter;
        let should = if it.updates_only_when_shown {
            shown
        } else {
            true
        };
        if !(((scheduled || sender.is_some()) && should) || forced) {
            return;
        }
        it.counter = 0;
        let has_script = it.script.as_deref().is_some_and(|s| !s.is_empty());
        if !has_script && it.event_port.is_none() {
            return;
        }
        let mut env = match vars {
            None => it.env.clone(),
            Some(mut v) => {
                for (k, val) in &it.env {
                    set_env(&mut v, k, val);
                }
                set_env(&mut v, "NAME", &it.name);
                v
            }
        };
        let s = sender.unwrap_or(if forced { "forced" } else { "routine" });
        set_env(&mut env, "SENDER", s);
        if has_script {
            self.out.push(Out::Script {
                command: it.script.clone().unwrap_or_default(),
                vars: env.clone(),
            });
        }
        if let Some((helper, port)) = &it.event_port {
            self.out.push(Out::Event {
                item: it.id,
                helper: helper.clone(),
                port: *port,
                vars: env,
            });
        }
    }

    /// The one-second clock (and `--update`, forced).
    pub fn update(&mut self, forced: bool) {
        if forced {
            self.out.push(Out::ForcedSystem("--update".into()));
        }
        for i in 0..self.items.len() {
            self.item_update(i, None, forced, None);
        }
    }

    /// A click (mouse up) on an item.
    pub fn on_click(&mut self, id: Id, button: &str, button_code: u32, modifiers: u64) {
        let Some(i) = self.index_of_id(id) else {
            return;
        };
        let modifier = modifier_description(modifiers);
        let info = format!(
            "{{\n\t\"button\": \"{button}\",\n\t\"button_code\": {button_code},\n\t\"modifier\": \"{modifier}\",\n\t\"modfier_code\": {modifiers}\n}}\n",
            modifiers = modifiers as u32
        );
        let mut vars = vec![
            ("INFO".to_string(), info),
            ("BUTTON".to_string(), button.to_string()),
            ("MODIFIER".to_string(), modifier.clone()),
        ];
        let it = &self.items[i];
        if let Some(cs) = it.click_script.as_deref().filter(|s| !s.is_empty()) {
            let mut v = vars.clone();
            for (k, val) in &it.env {
                set_env(&mut v, k, val);
            }
            self.out.push(Out::Script {
                command: cs.to_string(),
                vars: v,
            });
        }
        if it.update_mask & self.event_flag("mouse.clicked") != 0 {
            let v = std::mem::take(&mut vars);
            self.item_update(i, Some("mouse.clicked"), true, Some(v));
        }
    }

    pub fn on_scroll(&mut self, id: Id, delta: i64, modifiers: u64) {
        let Some(i) = self.index_of_id(id) else {
            return;
        };
        let modifier = modifier_description(modifiers);
        let info = format!(
            "{{\n\t\"delta\": {delta},\n\t\"modifier\": \"{modifier}\",\n\t\"modfier_code\": {}\n}}\n",
            modifiers as u32
        );
        let vars = vec![
            ("INFO".to_string(), info),
            ("SCROLL_DELTA".to_string(), delta.to_string()),
            ("MODIFIER".to_string(), modifier),
        ];
        if self.items[i].update_mask & self.event_flag("mouse.scrolled") != 0 {
            self.item_update(i, Some("mouse.scrolled"), true, Some(vars));
        }
    }

    pub fn on_scroll_global(&mut self, delta: i64, adid: u32, modifiers: u64) {
        let modifier = modifier_description(modifiers);
        let info = format!(
            "{{\n\t\"delta\": {delta},\n\t\"modifier\": \"{modifier}\",\n\t\"modfier_code\": {}\n}}\n",
            modifiers as u32
        );
        let vars = vec![
            ("SCROLL_DELTA".to_string(), delta.to_string()),
            ("INFO".to_string(), info),
            ("DID".to_string(), adid.to_string()),
            ("MODIFIER".to_string(), modifier),
        ];
        self.trigger("mouse.scrolled.global", Some(vars));
    }

    pub fn mouse_entered(&mut self, id: Id) {
        let flag = self.event_flag("mouse.entered");
        let Some(i) = self.index_of_id(id) else {
            return;
        };
        if self.items[i].update_mask & flag != 0 && !self.items[i].mouse_over {
            self.item_update(i, Some("mouse.entered"), true, None);
        }
        self.items[i].mouse_over = true;
    }

    /// One item, or every item when `id` is None (the mouse left the bar).
    pub fn mouse_exited(&mut self, id: Option<Id>) {
        let flag = self.event_flag("mouse.exited");
        let targets: Vec<usize> = match id {
            Some(id) => self.index_of_id(id).into_iter().collect(),
            None => (0..self.items.len()).collect(),
        };
        for i in targets {
            if self.items[i].update_mask & flag != 0 {
                self.item_update(i, Some("mouse.exited"), true, None);
            }
            self.items[i].mouse_over = false;
        }
    }

    pub fn mouse_entered_global(&mut self) {
        self.trigger("mouse.entered.global", None);
    }

    pub fn mouse_exited_global(&mut self) {
        self.trigger("mouse.exited.global", None);
        self.mouse_exited(None);
    }

    /// One animation frame. True while animations remain.
    pub fn animate(&mut self, now: Instant) -> bool {
        let steps = self.anim.step(now);
        let mut rsp = Rsp::default();
        for (target, key, value) in steps {
            self.apply_prop(&mut rsp, target, &key, &value);
            if target == Target::Bar {
                self.bar_dirty = true;
            }
        }
        self.needs_refresh = true;
        !self.anim.list.is_empty()
    }

    /// `--reload`: back to a fresh bar.
    pub fn reset(&mut self) {
        let displays = std::mem::take(&mut self.displays);
        let active = self.active_adid;
        *self = Model::new();
        self.displays = displays;
        self.active_adid = active;
    }
}

fn background_numeric(b: &Background, key: &str) -> Option<Val> {
    Some(match key {
        "height" => Val::Int(b.bounds.size.height as i32),
        "corner_radius" => Val::Int(b.corner_radius as i32),
        "border_width" => Val::Int(b.border_width as i32),
        "color" => Val::Bytes(b.color.hex),
        "border_color" => Val::Bytes(b.border_color.hex),
        "padding_left" => Val::Int(b.padding_left),
        "padding_right" => Val::Int(b.padding_right),
        "x_offset" => Val::Int(b.x_offset),
        "y_offset" => Val::Int(b.y_offset),
        "clip" => Val::Float(b.clip),
        "image.scale" => Val::Float(b.image.scale),
        "image.corner_radius" => Val::Int(b.image.corner_radius as i32),
        "image.padding_left" => Val::Int(b.image.padding_left),
        "image.padding_right" => Val::Int(b.image.padding_right),
        "image.y_offset" => Val::Int(b.image.y_offset),
        "image.border_width" => Val::Float(b.image.border_width),
        "image.border_color" => Val::Bytes(b.image.border_color.hex),
        _ => return None,
    })
}

fn text_numeric(t: &Text, key: &str) -> Option<Val> {
    Some(match key {
        "color" => Val::Bytes(t.color.hex),
        "highlight_color" => Val::Bytes(t.highlight_color.hex),
        "padding_left" => Val::Int(t.padding_left),
        "padding_right" => Val::Int(t.padding_right),
        "y_offset" => Val::Int(t.y_offset),
        "width" => Val::Int(t.get_length(false) as i32),
        "font.size" => Val::Float(t.font.size),
        _ => background_numeric(&t.background, key.strip_prefix("background.")?)?,
    })
}

pub fn modifier_description(m: u64) -> String {
    let mut v = Vec::new();
    if m & kCGEventFlagMaskShift != 0 {
        v.push("shift");
    }
    if m & kCGEventFlagMaskControl != 0 {
        v.push("ctrl");
    }
    if m & kCGEventFlagMaskAlternate != 0 {
        v.push("alt");
    }
    if m & kCGEventFlagMaskCommand != 0 {
        v.push("cmd");
    }
    if m & kCGEventFlagMaskSecondaryFn != 0 {
        v.push("fn");
    }
    if v.is_empty() {
        "none".into()
    } else {
        v.join(",")
    }
}

/// A POSIX basic regular expression in the syntax regex-lite reads: `\(`,
/// `\)`, `\{`, `\}` are the operators and `+ ? | ( ) { }` plain characters.
pub fn bre_to_regex(p: &str) -> String {
    let mut out = String::new();
    let mut chars = p.chars().peekable();
    let mut in_class = false;
    while let Some(c) = chars.next() {
        if in_class {
            if c == ']' {
                in_class = false;
            }
            if c == '\\' || (c == '[' && chars.peek() != Some(&':')) {
                out.push('\\');
            }
            out.push(c);
            continue;
        }
        match c {
            '\\' => match chars.next() {
                Some(n @ ('(' | ')' | '{' | '}')) => out.push(n),
                Some(n) if n.is_ascii_digit() => {
                    out.push('\\');
                    out.push(n);
                }
                Some(n) => out.push_str(&regex_lite::escape(&n.to_string())),
                None => out.push_str("\\\\"),
            },
            '+' | '?' | '|' | '(' | ')' | '{' | '}' => {
                out.push('\\');
                out.push(c);
            }
            '[' => {
                in_class = true;
                out.push(c);
                if chars.peek() == Some(&'^') {
                    out.push(chars.next().unwrap());
                }
                if chars.peek() == Some(&']') {
                    chars.next();
                    out.push_str("\\]");
                }
            }
            _ => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bre() {
        let m = |p: &str, s: &str| {
            regex_lite::Regex::new(&bre_to_regex(p))
                .unwrap()
                .is_match(s)
        };
        assert!(m("menu\\..*", "menu.1"));
        assert!(!m("menu\\..*", "menux"));
        assert!(m("space\\..*", "space.10"));
        assert!(m("mic_cam.*", "mic_cam.sep"));
        assert!(m("wifi\\.row\\..*", "wifi.row.2"));
        assert!(m("a+", "a+"));
        assert!(!m("a+", "aa"));
        assert!(m("^clawd\\.s[0-9]*$", "clawd.s12"));
    }

    #[test]
    fn modifiers() {
        assert_eq!(modifier_description(0), "none");
        assert_eq!(
            modifier_description(kCGEventFlagMaskShift | kCGEventFlagMaskCommand),
            "shift,cmd"
        );
    }
}
