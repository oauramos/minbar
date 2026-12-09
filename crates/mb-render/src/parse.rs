//! SketchyBar's token helpers: C's strtol/strtoul/strtof (base 0, partial
//! parses), its on/off words, and the `key.sub=value` splitting.

/// `strtol(s, NULL, 0)`: optional sign, `0x` hex, leading-zero octal,
/// decimal; stops at the first character that does not fit; 0 when none do.
pub fn strtol(s: &str) -> i64 {
    let b = s.trim_start().as_bytes();
    let mut i = 0;
    let mut neg = false;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        neg = b[i] == b'-';
        i += 1;
    }
    let mut base = 10;
    if i + 1 < b.len() && b[i] == b'0' && (b[i + 1] == b'x' || b[i + 1] == b'X') {
        // "0x" counts only when a hex digit follows.
        if i + 2 < b.len() && b[i + 2].is_ascii_hexdigit() {
            base = 16;
            i += 2;
        }
    } else if i < b.len() && b[i] == b'0' {
        base = 8;
    }
    let mut v: i128 = 0;
    while i < b.len() {
        let d = match b[i] {
            c @ b'0'..=b'9' => (c - b'0') as i128,
            c @ b'a'..=b'f' => (c - b'a' + 10) as i128,
            c @ b'A'..=b'F' => (c - b'A' + 10) as i128,
            _ => break,
        };
        if d >= base {
            break;
        }
        v = (v * base + d).min(i64::MAX as i128 + 1);
        i += 1;
    }
    let v = if neg { -v } else { v };
    v.clamp(i64::MIN as i128, i64::MAX as i128) as i64
}

/// `(int) strtol(...)`.
pub fn to_int(s: &str) -> i32 {
    strtol(s) as i32
}

/// `strtoul(...)` narrowed to uint32_t (a minus sign wraps, as in C).
pub fn to_u32(s: &str) -> u32 {
    strtol(s) as u64 as u32
}

/// `strtof(s, NULL)`: the longest prefix that reads as a float, else 0.
pub fn to_float(s: &str) -> f32 {
    let t = s.trim_start();
    let b = t.as_bytes();
    let mut end = 0;
    let mut i = 0;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        i += 1;
    }
    let mut digits = false;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
        digits = true;
    }
    if i < b.len() && b[i] == b'.' {
        i += 1;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
            digits = true;
        }
    }
    if digits {
        end = i;
        if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
            let mut j = i + 1;
            if j < b.len() && (b[j] == b'+' || b[j] == b'-') {
                j += 1;
            }
            let start = j;
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            if j > start {
                end = j;
            }
        }
    }
    t[..end].parse().unwrap_or(0.0)
}

/// `evaluate_boolean_state`: on/yes/true/1 and their `!off`… negations;
/// `toggle` flips; anything else is off.
pub fn boolean(s: &str, previous: bool) -> bool {
    match s {
        "on" | "yes" | "true" | "1" | "!off" | "!no" | "!false" | "!0" => true,
        "toggle" => !previous,
        _ => false,
    }
}

pub fn format_bool(b: bool) -> &'static str {
    if b {
        "on"
    } else {
        "off"
    }
}

/// `get_key_value_pair(text, sep)`: split at the first separator.
pub fn split1(s: &str, sep: char) -> Option<(&str, &str)> {
    s.split_once(sep)
}

/// The response text a command builds, as SketchyBar's `rsp` stream.
#[derive(Default)]
pub struct Rsp(pub String);

impl Rsp {
    pub fn say(&mut self, text: impl AsRef<str>) {
        self.0.push_str(text.as_ref());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn c_number_parsing() {
        assert_eq!(strtol("12"), 12);
        assert_eq!(strtol("-4"), -4);
        assert_eq!(strtol("0x1f"), 31);
        assert_eq!(to_u32("0xbf1c1c1e"), 0xbf1c1c1e);
        assert_eq!(to_int("0xffffffff") as u32, 0xffffffff);
        assert_eq!(strtol("010"), 8);
        assert_eq!(strtol("08"), 0);
        assert_eq!(strtol("12px"), 12);
        assert_eq!(strtol(""), 0);
        assert_eq!(strtol("0x"), 0);
        assert_eq!(to_float("13.0"), 13.0);
        assert_eq!(to_float("0.3"), 0.3);
        assert_eq!(to_float("x"), 0.0);
        assert_eq!(to_float("2.5e1z"), 25.0);
        assert_eq!(to_u32("-1"), u32::MAX);
    }

    #[test]
    fn booleans() {
        assert!(boolean("on", false));
        assert!(boolean("!off", false));
        assert!(!boolean("off", true));
        assert!(boolean("toggle", false));
        assert!(!boolean("when_shown", true));
    }
}
