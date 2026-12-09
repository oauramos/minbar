//! `--query`: the JSON SketchyBar answers with (same keys and nesting; the
//! whitespace is serde_json's).

use serde_json::{json, Map, Value};

use crate::ffi::CGSize;
use crate::item::{Item, Kind};
use crate::model::Model;
use crate::parse::{format_bool, Rsp};
use crate::props::*;

fn align_name(a: u8) -> &'static str {
    match a {
        POS_LEFT => "left",
        POS_RIGHT => "right",
        POS_CENTER => "center",
        POS_BOTTOM => "bottom",
        POS_TOP => "top",
        _ => "invalid",
    }
}

fn hex(c: &Color) -> String {
    format!("0x{:x}", c.hex)
}

fn shadow(s: &Shadow) -> Value {
    json!({
        "drawing": format_bool(s.enabled),
        "color": hex(&s.color),
        "angle": s.angle,
        "distance": s.distance,
    })
}

fn image(i: &Image) -> Value {
    json!({
        "value": i.path.clone().unwrap_or_else(|| "(null)".into()),
        "drawing": format_bool(i.enabled),
        "scale": i.scale,
    })
}

fn background(b: &Background, detailed: bool) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("drawing".into(), format_bool(b.enabled).into());
    m.insert("color".into(), hex(&b.color).into());
    m.insert("border_color".into(), hex(&b.border_color).into());
    m.insert("border_width".into(), b.border_width.into());
    m.insert("height".into(), (b.bounds.size.height as u32).into());
    m.insert("corner_radius".into(), b.corner_radius.into());
    m.insert("padding_left".into(), b.padding_left.into());
    m.insert("padding_right".into(), b.padding_right.into());
    m.insert("x_offset".into(), b.x_offset.into());
    m.insert("y_offset".into(), b.y_offset.into());
    m.insert("clip".into(), json!(b.clip));
    if detailed {
        m.insert("image".into(), image(&b.image));
        m.insert("shadow".into(), shadow(&b.shadow));
    }
    m
}

fn text(t: &Text) -> Value {
    json!({
        "value": t.string,
        "drawing": format_bool(t.drawing),
        "highlight": format_bool(t.highlight),
        "color": hex(&t.color),
        "highlight_color": hex(&t.highlight_color),
        "padding_left": t.padding_left,
        "padding_right": t.padding_right,
        "y_offset": t.y_offset,
        "font": format!("{}:{}:{:.2}", t.font.family, t.font.style, t.font.size),
        "width": t.custom_width,
        "scroll_duration": t.scroll_duration,
        "align": align_name(t.align),
        "background": Value::Object(background(&t.background, true)),
        "shadow": shadow(&t.shadow),
    })
}

pub fn item(m: &Model, it: &Item) -> Value {
    let kind = match it.kind {
        Kind::Item => "item",
        Kind::Bracket => "bracket",
        Kind::Other(k) => k,
    };
    let position = match it.position {
        POS_LEFT => "left",
        POS_RIGHT => "right",
        POS_CENTER => "center",
        POS_CENTER_LEFT => "q",
        POS_CENTER_RIGHT => "e",
        POS_POPUP => "popup",
        _ => "invalid",
    };
    // Every display has a window for every item; one not drawn there sits
    // at SketchyBar's "nirvana" (-9999, -9999) with its last size.
    let mut rects = Map::new();
    for d in &m.displays {
        let k = d.adid as usize - 1;
        let (o, s) = match it.frames.get(k).copied().flatten() {
            Some(f) => ([f.origin.x, f.origin.y], [f.size.width, f.size.height]),
            None => {
                let s = it.last_sizes.get(k).copied().unwrap_or(CGSize {
                    width: 1.0,
                    height: 1.0,
                });
                ([-9999.0, -9999.0], [s.width, s.height])
            }
        };
        rects.insert(
            format!("display-{}", d.adid),
            json!({ "origin": o, "size": s }),
        );
    }
    let mut v = json!({
        "name": it.name,
        "type": kind,
        "geometry": {
            "drawing": format_bool(it.drawing),
            "position": position,
            "associated_space_mask": it.associated_space,
            "associated_display_mask": it.associated_display,
            "ignore_association": format_bool(it.ignore_association),
            "y_offset": it.y_offset,
            "padding_left": it.background.padding_left,
            "padding_right": it.background.padding_right,
            "scroll_texts": format_bool(it.scroll_texts),
            "width": if it.has_const_width { it.custom_width as i64 } else { -1 },
            "background": Value::Object(background(&it.background, true)),
        },
        "icon": text(&it.icon),
        "label": text(&it.label),
        "scripting": {
            "script": it.script.clone().unwrap_or_else(|| "(null)".into()),
            "click_script": it.click_script.clone().unwrap_or_else(|| "(null)".into()),
            "update_freq": it.update_frequency,
            "update_mask": it.update_mask,
            "updates": if it.updates_only_when_shown { "when_shown" } else { format_bool(it.updates) },
        },
        "bounding_rects": Value::Object(rects),
    });
    if !it.popup.items.is_empty() {
        let p = &it.popup;
        let names: Vec<String> = p
            .items
            .iter()
            .filter_map(|&id| m.by_id(id))
            .map(|i| i.name.clone())
            .collect();
        v["popup"] = json!({
            "drawing": format_bool(p.drawing),
            "horizontal": format_bool(p.horizontal),
            "height": if p.overrides_cell_size { p.cell_size } else { -1 },
            "blur_radius": p.blur_radius,
            "y_offset": p.y_offset,
            "align": align_name(p.align),
            "background": Value::Object(background(&p.background, true)),
            "items": names,
        });
    }
    if it.is_bracket() {
        let names: Vec<String> = it
            .members
            .iter()
            .filter_map(|&id| m.by_id(id))
            .map(|i| i.name.clone())
            .collect();
        v["bracket"] = json!(names);
    }
    v
}

fn bar(m: &Model) -> Value {
    let b = &m.bar;
    let mut v = Map::new();
    v.insert(
        "position".into(),
        (if b.position == POS_BOTTOM {
            "bottom"
        } else {
            "top"
        })
        .into(),
    );
    v.insert("topmost".into(), format_bool(b.topmost).into());
    v.insert("sticky".into(), format_bool(b.sticky).into());
    v.insert("hidden".into(), format_bool(b.hidden).into());
    v.insert("shadow".into(), format_bool(b.shadow).into());
    v.insert(
        "font_smoothing".into(),
        format_bool(b.font_smoothing).into(),
    );
    v.insert(
        "show_in_fullscreen".into(),
        format_bool(b.show_in_fullscreen).into(),
    );
    v.insert("blur_radius".into(), b.blur_radius.into());
    v.insert("margin".into(), b.margin.into());
    v.extend(background(&b.background, false));
    v.insert(
        "items".into(),
        m.items
            .iter()
            .map(|i| Value::from(i.name.clone()))
            .collect(),
    );
    Value::Object(v)
}

fn displays(m: &Model) -> Value {
    m.displays
        .iter()
        .map(|d| {
            json!({
                "arrangement-id": d.adid,
                "DirectDisplayID": d.did,
                "frame": {
                    "x": d.bounds.origin.x,
                    "y": d.bounds.origin.y,
                    "w": d.bounds.size.width,
                    "h": d.bounds.size.height,
                },
            })
        })
        .collect()
}

impl Model {
    pub fn query(&mut self, rsp: &mut Rsp, what: &str, arg: &str) {
        let pretty = |v: &Value| serde_json::to_string_pretty(v).unwrap_or_default() + "\n";
        match what {
            "default_menu_items" => rsp.say("[]\n"),
            "item" => match self.index_of(arg) {
                Some(i) => rsp.say(pretty(&item(self, &self.items[i]))),
                None => rsp.say(format!("[!] Query: Item '{arg}' not found\n")),
            },
            "bar" => rsp.say(pretty(&bar(self))),
            "defaults" => rsp.say(pretty(&item(self, &self.default_item))),
            "events" => {
                let mut v = Map::new();
                for (i, e) in self.events.iter().enumerate() {
                    v.insert(
                        e.clone(),
                        json!({ "bit": 1u64.checked_shl(i as u32).unwrap_or(0) }),
                    );
                }
                rsp.say(pretty(&Value::Object(v)));
            }
            "displays" => rsp.say(pretty(&displays(self))),
            name => match self.index_of(name) {
                Some(i) => rsp.say(pretty(&item(self, &self.items[i]))),
                None => rsp.say(format!(
                    "[!] Query: Invalid query, or item '{name}' not found \n"
                )),
            },
        }
    }
}
