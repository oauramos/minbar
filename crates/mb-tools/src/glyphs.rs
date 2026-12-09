//! minbar-glyphs: Simple Icons' simple-icons.json to the `slug<TAB>glyph`
//! table mb-conf's si_glyph reads (fonts/simple-icons.tsv). Codepoints move
//! between releases, hence a table built with the font instead of literals.
//!
//!   minbar-glyphs path/to/simple-icons.json > fonts/simple-icons.tsv
use std::io::Write;

fn main() {
    let Some(path) = std::env::args().nth(1) else {
        eprintln!("usage: minbar-glyphs simple-icons.json");
        std::process::exit(64);
    };
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| {
        eprintln!("minbar-glyphs: {path}: {e}");
        std::process::exit(1)
    });
    let icons: Vec<serde_json::Value> = serde_json::from_str(&text).unwrap_or_else(|e| {
        eprintln!("minbar-glyphs: {path}: {e}");
        std::process::exit(1)
    });
    let mut out = std::io::BufWriter::new(std::io::stdout().lock());
    for icon in icons {
        let (Some(slug), Some(code)) = (icon["slug"].as_str(), icon["code"].as_str()) else {
            continue;
        };
        // `code` is the private-use codepoint in hex, written out as UTF-8.
        let Some(glyph) = u32::from_str_radix(code, 16).ok().and_then(char::from_u32) else {
            continue;
        };
        writeln!(out, "{slug}\t{glyph}").unwrap();
    }
}
