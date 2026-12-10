//! Simple Icons' simple-icons.json to the `slug<TAB>glyph` table mb-conf's
//! si_glyph reads (fonts/simple-icons.tsv). Codepoints move between releases,
//! hence a table built with the font instead of literals.

/// The table, one `slug\tglyph\n` line per icon with a usable code.
pub fn table(json: &str) -> Result<String, serde_json::Error> {
    let icons: Vec<serde_json::Value> = serde_json::from_str(json)?;
    let mut out = String::new();
    for icon in icons {
        let (Some(slug), Some(code)) = (icon["slug"].as_str(), icon["code"].as_str()) else {
            continue;
        };
        // `code` is the private-use codepoint in hex, written out as UTF-8.
        let Some(glyph) = u32::from_str_radix(code, 16).ok().and_then(char::from_u32) else {
            continue;
        };
        out.push_str(slug);
        out.push('\t');
        out.push(glyph);
        out.push('\n');
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    #[test]
    fn slug_and_glyph() {
        let t = super::table(
            // Not a private-use code: font-subset collects those from crates/.
            r#"[{"slug":"a","code":"41"},{"slug":"x"},{"slug":"bad","code":"zz"}]"#,
        )
        .unwrap();
        assert_eq!(t, "a\tA\n");
    }
}
