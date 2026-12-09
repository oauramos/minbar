//! MinBar's bar, natively: SketchyBar's item model, commands and layout
//! (ported from its C sources, same arithmetic) drawn with AppKit, Core
//! Animation and CoreText. Clients speak SketchyBar's Mach protocol to it,
//! so the daemon and the CLI talk to it as they talked to SketchyBar.

pub mod anim;
pub mod app;
pub mod draw;
pub mod ffi;
pub mod fonts;
pub mod item;
pub mod layout;
pub mod model;
pub mod parse;
pub mod props;
pub mod query;
pub mod sky;
pub mod system;
pub mod ui;

pub use app::{run, Options};
pub use model::Model;
