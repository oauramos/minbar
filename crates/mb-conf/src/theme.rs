//! bar/theme.sh: one palette, one face, the layout tokens.
//!
//! Every text on the bar is `font_text` (SF Pro Regular at MINBAR_FONT_SIZE);
//! glyphs are Hack Nerd Font a point bigger (the speaker four), brand logos
//! Simple Icons a point smaller. `icon_y` lifts the glyphs at the sizes where
//! SketchyBar's whole-point baseline puts them over half a pixel off.

/// Palette, 0xAARRGGBB as SketchyBar takes it.
pub const BAR_COLOR: &str = "0x00000000";
pub const BOX_BG: &str = "0xbf1c1c1e";
pub const BOX_BORDER: &str = "0xff48484a";
pub const FG: &str = "0xfff5f5f7";
pub const MUTED: &str = "0xff8e8e93";
pub const PREFIX: &str = "0xffaeaeb2";
pub const DIM: &str = "0xff5a5a5e";
pub const ACTIVE_BG: &str = "0xfff5f5f7";
pub const ACTIVE_FG: &str = "0xff1c1c1e";
pub const STAT_CPU: &str = "0xffff9f0a";
pub const STAT_RAM: &str = "0xffbf5af2";
pub const STAT_DISK: &str = FG;
pub const STAT_NET: &str = MUTED;
/// Status colours (battery): semantics, not palette.
pub const GREEN: &str = "0xff30d158";
/// Something left on that should not be (a VM running for days).
pub const WARN: &str = STAT_CPU;
pub const RED: &str = "0xffff453a";
pub const TRANSPARENT: &str = "0x00000000";

pub const FONT_FEATURES: &str = "tnum";
pub const BADGE_FONT: &str = "SF Pro:Regular:10.0";

/// Layout tokens (theme.sh "Layout").
pub const BOX_PAD_CLASSIC: i32 = 12;
pub const BOX_PAD_MINI: i32 = 10;
pub const ITEM_PAD: i32 = 4;
pub const PILL_INSET: i32 = 2;
pub const STAT_BAR_W: i32 = 4;
pub const STAT_BAR_GAP: i32 = 3;
pub const STAT_BAR_MAX: i32 = 16;
pub const STAT_BAR_MIN: i32 = 2;
pub const MENU_SLOTS: u32 = 15;

#[derive(Clone, Debug)]
pub struct Theme {
    pub font_size: u32,
    pub font_text: String,
    pub font_icon: String,
    pub font_icon_volume: String,
    pub font_brand: String,
    pub icon_y: i32,
}

impl Theme {
    /// `set_fonts SIZE`.
    pub fn new(font_size: u32) -> Theme {
        let s = font_size as i32;
        Theme {
            font_size,
            font_text: format!("SF Pro:Regular:{s}.0"),
            font_icon: format!("Hack Nerd Font:Regular:{}.0", s + 1),
            font_icon_volume: format!("Hack Nerd Font:Regular:{}.0", s + 4),
            font_brand: format!("Simple Icons:Regular:{}.0", s - 1),
            icon_y: if matches!(s, 11 | 14) { 1 } else { 0 },
        }
    }
}
