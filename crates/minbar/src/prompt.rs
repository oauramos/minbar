//! The menus' prompts: choose, filter, input, confirm, a pager and bold
//! headings, drawn on the terminal (/dev/tty) with std and libc alone, where
//! the CLI used to run charmbracelet/gum. They keep its keys, its defaults and
//! its contract: the UI is drawn on the terminal and the answer is returned
//! (gum's captured stdout), and esc or ctrl-c is `Err(Exit(130))`, the status
//! gum exited with, so every menu goes back.
//!
//! The prompts draw inline, under the cursor, and leave nothing behind; the
//! pager takes the alternate screen. Raw mode is undone on every way out: the
//! prompt's guard on return or unwinding, a panic hook before the panic is
//! printed, and a handler for the signals that end the process.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::fd::AsRawFd;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Once, OnceLock};

use crate::common::{die, interactive, Exit, R};

/// esc and ctrl-c: gum's exit status, and every menu's "back".
pub const ABORT: Exit = Exit(130);

/// gum choose's default list height.
const CHOOSE_HEIGHT: usize = 10;
/// gum's colours (256-colour palette): headers, the cursor and matches, hints.
const HEADER: u8 = 99;
const ACCENT: u8 = 212;
const FAINT: u8 = 240;
/// How long a lone esc waits for the rest of an escape sequence.
const ESC_WAIT_MS: i32 = 30;
/// How often a waiting prompt checks the terminal's size.
const RESIZE_POLL_MS: i32 = 250;

// ---------------------------------------------------------------- --yes

static ASSUME_YES: AtomicBool = AtomicBool::new(false);

/// `--yes`: every confirm answers yes.
pub fn assume_yes() {
    ASSUME_YES.store(true, Ordering::Relaxed);
}

// ---------------------------------------------------------------- the prompts

/// gum choose's options.
#[derive(Debug, Default, Clone, Copy)]
pub struct Choose<'a> {
    /// Rows of the list (`--height`); gum's 10 when None.
    pub height: Option<usize>,
    /// The item the cursor starts on (`--selected`).
    pub selected: Option<&'a str>,
}

/// `gum choose --header <header> [--height N] [--selected X] <items>`: one
/// item, picked with the arrows (or j/k) and enter.
pub fn choose<S: AsRef<str>>(header: &str, items: &[S], opts: Choose) -> R<String> {
    let items: Vec<&str> = items.iter().map(AsRef::as_ref).collect();
    if items.is_empty() {
        return Err(Exit(1));
    }
    let mut term = Term::open().map_err(|_| Exit(1))?;
    let len = items.len();
    let mut cursor = opts
        .selected
        .and_then(|s| items.iter().position(|i| *i == s))
        .unwrap_or(0);
    let mut top = 0;
    loop {
        let (cols, rows) = term.size();
        let width = cols.saturating_sub(1).max(1);
        let mut lines = header_lines(header, width, rows);
        let room = rows.saturating_sub(lines.len() + 1).max(1);
        let height = opts.height.unwrap_or(CHOOSE_HEIGHT).clamp(1, room);
        top = scroll(top, cursor, height, len);
        for (i, item) in items.iter().enumerate().skip(top).take(height) {
            let text = truncate(item, width.saturating_sub(2));
            lines.push(if i == cursor {
                fg(ACCENT, &format!("> {text}"))
            } else {
                format!("  {text}")
            });
        }
        if len > height {
            lines.push(fg(FAINT, &format!("  {}/{len}", cursor + 1)));
        }
        term.draw(&lines);
        let Some(key) = term.event() else { continue };
        match key {
            Key::Up | Key::Char('k') | Key::Ctrl('p') | Key::BackTab => {
                cursor = (cursor + len - 1) % len
            }
            Key::Down | Key::Char('j') | Key::Ctrl('n') | Key::Tab => cursor = (cursor + 1) % len,
            Key::Home | Key::Char('g') => cursor = 0,
            Key::End | Key::Char('G') => cursor = len - 1,
            Key::PageUp | Key::Left | Key::Char('h') => cursor = cursor.saturating_sub(height),
            Key::PageDown | Key::Right | Key::Char('l') => cursor = (cursor + height).min(len - 1),
            Key::Enter => {
                term.clear();
                return Ok(items[cursor].to_string());
            }
            Key::Esc | Key::Ctrl('c') => {
                term.clear();
                return Err(ABORT);
            }
            _ => {}
        }
    }
}

/// `gum filter --header <header> [--height N]`: type to narrow the items
/// (fuzzy, any case), arrows to move, enter picks. Without a height the list
/// fills the terminal, as gum's did.
pub fn filter<S: AsRef<str>>(header: &str, items: &[S], height: Option<usize>) -> R<String> {
    let items: Vec<&str> = items
        .iter()
        .map(AsRef::as_ref)
        .filter(|s| !s.is_empty())
        .collect();
    if items.is_empty() {
        return Err(Exit(1));
    }
    let mut term = Term::open().map_err(|_| Exit(1))?;
    let mut query = Line::default();
    let mut cursor = 0;
    let mut top = 0;
    loop {
        let found = matches(&query.text(), &items);
        cursor = cursor.min(found.len().saturating_sub(1));
        let (cols, rows) = term.size();
        let width = cols.saturating_sub(1).max(1);
        let mut lines = header_lines(header, width, rows);
        lines.push(format!(
            "{}{}",
            fg(FAINT, "> "),
            query.render(width.saturating_sub(2), "Filter...")
        ));
        let room = rows.saturating_sub(lines.len() + 1).max(1);
        let rows_shown = height.unwrap_or(room).clamp(1, room);
        top = scroll(top, cursor, rows_shown, found.len());
        for (row, (i, hits)) in found.iter().enumerate().skip(top).take(rows_shown) {
            let mark = if row == cursor {
                fg(ACCENT, "• ")
            } else {
                "  ".to_string()
            };
            lines.push(format!(
                "{mark}{}",
                highlight(items[*i], hits, width.saturating_sub(2))
            ));
        }
        if found.len() > rows_shown {
            lines.push(fg(FAINT, &format!("  {}/{}", cursor + 1, found.len())));
        }
        term.draw(&lines);
        let Some(key) = term.event() else { continue };
        let n = found.len();
        match key {
            Key::Up | Key::Ctrl('p') | Key::Ctrl('k') | Key::BackTab => {
                if n > 0 {
                    cursor = (cursor + n - 1) % n;
                }
            }
            Key::Down | Key::Ctrl('n') | Key::Tab => {
                if n > 0 {
                    cursor = (cursor + 1) % n;
                }
            }
            Key::PageUp => cursor = cursor.saturating_sub(rows_shown),
            Key::PageDown => cursor = (cursor + rows_shown).min(n.saturating_sub(1)),
            // Nothing matches: gum's --strict, enter waits for a match.
            Key::Enter if n > 0 => {
                term.clear();
                return Ok(items[found[cursor].0].to_string());
            }
            Key::Esc | Key::Ctrl('c') => {
                term.clear();
                return Err(ABORT);
            }
            k => {
                let before = query.text();
                query.edit(k);
                if query.text() != before {
                    cursor = 0;
                    top = 0;
                }
            }
        }
    }
}

/// `gum input --header <header> --placeholder <placeholder>`: one line of
/// text. The placeholder is a hint, not a value: enter on nothing is "".
pub fn input(header: &str, placeholder: &str) -> R<String> {
    let mut term = Term::open().map_err(|_| Exit(1))?;
    let mut line = Line::default();
    loop {
        let (cols, rows) = term.size();
        let width = cols.saturating_sub(1).max(1);
        let mut lines = header_lines(header, width, rows);
        lines.push(format!(
            "> {}",
            line.render(width.saturating_sub(2), placeholder)
        ));
        term.draw(&lines);
        let Some(key) = term.event() else { continue };
        match key {
            Key::Enter => {
                term.clear();
                return Ok(line.text());
            }
            Key::Esc | Key::Ctrl('c') => {
                term.clear();
                return Err(ABORT);
            }
            k => {
                line.edit(k);
            }
        }
    }
}

/// `ask <prompt> [placeholder]`: an input that goes back on esc; off a
/// terminal the value has to come as an argument.
pub fn ask(prompt: &str, placeholder: &str) -> R<String> {
    if !interactive() {
        die!("missing value: {prompt} (not a terminal; pass it as an argument)");
    }
    input(&format!("{prompt}  (esc: back)"), placeholder)
}

/// `confirm <question>`: yes with --yes, the default answer off a terminal;
/// on one, gum confirm's buttons (left/right or tab, y/n, enter; esc: no).
pub fn confirm(question: &str) -> bool {
    if ASSUME_YES.load(Ordering::Relaxed) || !interactive() {
        return true;
    }
    let Ok(mut term) = Term::open() else {
        return true;
    };
    let mut yes = true;
    loop {
        let (cols, rows) = term.size();
        let width = cols.saturating_sub(1).max(1);
        let mut lines = header_lines(question, width, rows.saturating_sub(2));
        lines.push(String::new());
        lines.push(format!(" {} {}", button("Yes", yes), button("No", !yes)));
        term.draw(&lines);
        let Some(key) = term.event() else { continue };
        let answer = match key {
            Key::Left | Key::Right | Key::Tab | Key::BackTab | Key::Char('h') | Key::Char('l') => {
                yes = !yes;
                None
            }
            Key::Char('y' | 'Y') => Some(true),
            Key::Char('n' | 'N') | Key::Esc | Key::Ctrl('c') => Some(false),
            Key::Enter => Some(yes),
            _ => None,
        };
        if let Some(answer) = answer {
            term.clear();
            return answer;
        }
    }
}

/// `gum pager`: the text on the alternate screen, lines numbered and wrapped
/// to the width; arrows or j/k, space/b a page, d/u half one, g/G the ends,
/// q or esc to leave. No terminal: the text as it is, on stdout.
pub fn pager(text: &str) {
    let Ok(mut term) = Term::open() else {
        print!("{text}");
        return;
    };
    term.alt_screen();
    let clean = sanitize(text);
    let lines: Vec<&str> = clean.lines().collect();
    let digits = lines.len().max(1).to_string().len();
    let mut wrapped: (usize, Vec<(Option<usize>, String)>) = (0, Vec::new());
    let mut top = 0usize;
    loop {
        let (cols, rows) = term.size();
        let view = rows.saturating_sub(1).max(1);
        // The last column stays empty: a row that filled it would leave the
        // cursor there, and the erase after it would take its last character.
        let body = cols.saturating_sub(digits + 3).max(1);
        if wrapped.0 != body || wrapped.1.is_empty() {
            wrapped = (body, page_rows(&lines, body));
        }
        let rows_all = &wrapped.1;
        let max_top = rows_all.len().saturating_sub(view);
        top = top.min(max_top);
        let mut screen = String::from("\x1b[H");
        for r in 0..view {
            if let Some((num, text)) = rows_all.get(top + r) {
                let gutter = match num {
                    Some(n) => format!("{n:>digits$}  "),
                    None => " ".repeat(digits + 2),
                };
                screen += &fg(FAINT, &gutter);
                screen += text;
            }
            screen += "\x1b[K\r\n";
        }
        let pct = if rows_all.len() <= view {
            100
        } else {
            (top + view) * 100 / rows_all.len()
        };
        let help = format!(" {pct:>3}%  ↑/↓ j/k: scroll · space/b: page · g/G: top/end · q: quit");
        screen += &fg(FAINT, &truncate(&help, cols.saturating_sub(1)));
        screen += "\x1b[K";
        term.write(&screen);
        let Some(key) = term.event() else { continue };
        let half = (view / 2).max(1);
        match key {
            Key::Up | Key::Char('k') | Key::Ctrl('p') | Key::Ctrl('y') => {
                top = top.saturating_sub(1)
            }
            Key::Down | Key::Char('j') | Key::Ctrl('n') | Key::Ctrl('e') | Key::Enter => {
                top = (top + 1).min(max_top)
            }
            Key::PageUp | Key::Left | Key::Char('b') | Key::Ctrl('b') => {
                top = top.saturating_sub(view)
            }
            Key::PageDown | Key::Right | Key::Char(' ' | 'f') | Key::Ctrl('f') => {
                top = (top + view).min(max_top)
            }
            Key::Char('u') | Key::Ctrl('u') => top = top.saturating_sub(half),
            Key::Char('d') | Key::Ctrl('d') => top = (top + half).min(max_top),
            Key::Home | Key::Char('g') => top = 0,
            Key::End | Key::Char('G') => top = max_top,
            Key::Char('q' | 'Q') | Key::Esc | Key::Ctrl('c') => return,
            _ => {}
        }
    }
}

/// `gum style --bold`: bold on a terminal, plain into a pipe or a file.
pub fn heading(text: &str) {
    // SAFETY: isatty on stdout.
    if unsafe { libc::isatty(1) } == 1 && !no_color() {
        println!("\x1b[1m{text}\x1b[0m");
    } else {
        println!("{text}");
    }
}

// ---------------------------------------------------------------- styles

fn no_color() -> bool {
    static NO_COLOR: OnceLock<bool> = OnceLock::new();
    *NO_COLOR.get_or_init(|| std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty()))
}

/// `text` in a 256-colour foreground; plain under NO_COLOR.
fn fg(color: u8, text: &str) -> String {
    if no_color() || text.is_empty() {
        text.to_string()
    } else {
        format!("\x1b[38;5;{color}m{text}\x1b[39m")
    }
}

/// gum confirm's buttons: the chosen one lit (reverse video under NO_COLOR).
fn button(label: &str, on: bool) -> String {
    let text = format!("  {label}  ");
    match (on, no_color()) {
        (true, true) => format!("\x1b[7m{text}\x1b[27m"),
        (true, false) => format!("\x1b[38;5;230;48;5;{ACCENT}m{text}\x1b[0m"),
        (false, true) => text,
        (false, false) => format!("\x1b[38;5;254;48;5;235m{text}\x1b[0m"),
    }
}

/// A header word-wrapped to the width, at most half the terminal's rows.
fn header_lines(header: &str, width: usize, rows: usize) -> Vec<String> {
    if header.is_empty() {
        return Vec::new();
    }
    word_wrap(header, width)
        .into_iter()
        .take((rows / 2).max(1))
        .map(|l| fg(HEADER, &l))
        .collect()
}

/// `item` cut to `width` columns, the characters `hits` holds in the accent.
fn highlight(item: &str, hits: &[usize], width: usize) -> String {
    let (keep, cut) = fit(item, width);
    let mut out = String::new();
    let mut run = String::new();
    let mut run_hit = false;
    for (i, c) in item.chars().take(keep).enumerate() {
        let hit = hits.contains(&i);
        if hit != run_hit && !run.is_empty() {
            out += &if run_hit {
                fg(ACCENT, &run)
            } else {
                run.clone()
            };
            run.clear();
        }
        run_hit = hit;
        run.push(c);
    }
    out += &if run_hit { fg(ACCENT, &run) } else { run };
    if cut {
        out.push('…');
    }
    out
}

// ---------------------------------------------------------------- widths, wrapping

/// Columns a character takes: 0 for controls and combining marks, 2 for the
/// East Asian wide ranges and emoji, else 1.
pub(crate) fn char_width(c: char) -> usize {
    let u = c as u32;
    if u < 0x20 || (0x7f..0xa0).contains(&u) {
        return 0;
    }
    let zero = [
        (0x0300, 0x036f),
        (0x0483, 0x0489),
        (0x0591, 0x05bd),
        (0x0610, 0x061a),
        (0x064b, 0x065f),
        (0x200b, 0x200f),
        (0x20d0, 0x20ff),
        (0xfe00, 0xfe0f),
        (0xfe20, 0xfe2f),
        (0xe0100, 0xe01ef),
    ];
    if zero.iter().any(|&(a, b)| (a..=b).contains(&u)) {
        return 0;
    }
    let wide = [
        (0x1100, 0x115f),
        (0x231a, 0x231b),
        (0x2329, 0x232a),
        (0x23e9, 0x23ec),
        (0x25fd, 0x25fe),
        (0x2614, 0x2615),
        (0x2648, 0x2653),
        (0x26a1, 0x26a1),
        (0x26aa, 0x26ab),
        (0x26bd, 0x26be),
        (0x26c4, 0x26c5),
        (0x26ce, 0x26ce),
        (0x26d4, 0x26d4),
        (0x26ea, 0x26ea),
        (0x26f2, 0x26f5),
        (0x26fa, 0x26fd),
        (0x2705, 0x2705),
        (0x270a, 0x270b),
        (0x2728, 0x2728),
        (0x274c, 0x274c),
        (0x2753, 0x2755),
        (0x2795, 0x2797),
        (0x2b1b, 0x2b1c),
        (0x2e80, 0x303e),
        (0x3041, 0x33ff),
        (0x3400, 0x4dbf),
        (0x4e00, 0x9fff),
        (0xa000, 0xa4cf),
        (0xac00, 0xd7a3),
        (0xf900, 0xfaff),
        (0xfe30, 0xfe4f),
        (0xff00, 0xff60),
        (0xffe0, 0xffe6),
        (0x1f300, 0x1f64f),
        (0x1f680, 0x1f6ff),
        (0x1f900, 0x1f9ff),
        (0x1fa70, 0x1faff),
        (0x20000, 0x3fffd),
    ];
    if wide.iter().any(|&(a, b)| (a..=b).contains(&u)) {
        2
    } else {
        1
    }
}

pub(crate) fn str_width(s: &str) -> usize {
    s.chars().map(char_width).sum()
}

/// How many characters of `s` fit in `width` columns, and whether it had to
/// be cut (one column then goes to the ellipsis).
fn fit(s: &str, width: usize) -> (usize, bool) {
    if str_width(s) <= width {
        return (s.chars().count(), false);
    }
    let room = width.saturating_sub(1);
    let mut used = 0;
    let mut n = 0;
    for c in s.chars() {
        let w = char_width(c);
        if used + w > room {
            break;
        }
        used += w;
        n += 1;
    }
    (n, true)
}

/// `s` in at most `width` columns: cut, with an ellipsis, when it is wider.
pub(crate) fn truncate(s: &str, width: usize) -> String {
    let (n, cut) = fit(s, width);
    let mut out: String = s.chars().take(n).collect();
    if cut && width > 0 {
        out.push('…');
    }
    out
}

/// A line broken every `width` columns (the pager's soft wrap). An empty line
/// stays one row.
pub(crate) fn wrap(line: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut rows = vec![String::new()];
    let mut used = 0;
    for c in line.chars() {
        let w = char_width(c);
        if used + w > width && used > 0 {
            rows.push(String::new());
            used = 0;
        }
        if let Some(row) = rows.last_mut() {
            row.push(c);
        }
        used += w;
    }
    rows
}

/// Text broken at spaces to fit `width` columns (a word wider than that is
/// broken where it must); newlines kept, runs of spaces inside a row too.
pub(crate) fn word_wrap(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut rows = Vec::new();
    for para in text.split('\n') {
        let mut row = String::new();
        let mut used = 0;
        let mut empty = true;
        for word in para.split(' ') {
            let w = str_width(word);
            if !empty && used + 1 + w <= width {
                row.push(' ');
                row.push_str(word);
                used += 1 + w;
                continue;
            }
            if !empty {
                rows.push(std::mem::take(&mut row));
                used = 0;
                empty = true;
                if word.is_empty() {
                    continue;
                }
            }
            let mut pieces = wrap(word, width);
            let last = pieces.pop().unwrap_or_default();
            rows.extend(pieces);
            used = str_width(&last);
            row = last;
            empty = false;
        }
        rows.push(row);
    }
    rows
}

/// The pager's rows: each line wrapped, its number on its first row.
fn page_rows(lines: &[&str], width: usize) -> Vec<(Option<usize>, String)> {
    let mut rows = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        for (k, part) in wrap(line, width).into_iter().enumerate() {
            rows.push(((k == 0).then_some(i + 1), part));
        }
    }
    rows
}

/// Text made safe to lay out: escape sequences (colours, titles) dropped,
/// tabs expanded to 8-column stops, carriage returns and other controls gone.
pub(crate) fn sanitize(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut col = 0;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\x1b' => match chars.next() {
                // CSI: parameters, then a final byte in @..~
                Some('[') => {
                    for n in chars.by_ref() {
                        if ('\x40'..='\x7e').contains(&n) {
                            break;
                        }
                    }
                }
                // OSC: up to BEL or ESC \
                Some(']') => {
                    while let Some(n) = chars.next() {
                        if n == '\x07' {
                            break;
                        }
                        if n == '\x1b' {
                            if chars.peek() == Some(&'\\') {
                                chars.next();
                            }
                            break;
                        }
                    }
                }
                _ => {}
            },
            '\n' => {
                out.push('\n');
                col = 0;
            }
            '\t' => {
                let n = 8 - col % 8;
                out.extend(std::iter::repeat_n(' ', n));
                col += n;
            }
            c if char_width(c) == 0 && (c as u32) < 0xa0 => {}
            c => {
                out.push(c);
                col += char_width(c);
            }
        }
    }
    out
}

// ---------------------------------------------------------------- lists

/// The first row shown of a list of `len` in `height` rows: `top` moved as
/// little as it takes to keep `cursor` in view.
pub(crate) fn scroll(top: usize, cursor: usize, height: usize, len: usize) -> usize {
    let height = height.max(1);
    if len <= height {
        return 0;
    }
    let top = top.min(len - height);
    if cursor < top {
        cursor
    } else if cursor >= top + height {
        cursor + 1 - height
    } else {
        top
    }
}

/// gum filter's matching (sahilm/fuzzy): the query's characters in order, in
/// any case. The score favours a match at the start, after a separator or at
/// a case change, and next to the one before; it costs the characters left
/// over. The characters matched (as char indices) come with it.
pub(crate) fn fuzzy(query: &str, item: &str) -> Option<(i64, Vec<usize>)> {
    let lower = |c: char| c.to_lowercase().next().unwrap_or(c);
    let q: Vec<char> = query.chars().map(lower).collect();
    if q.is_empty() {
        return Some((0, Vec::new()));
    }
    let chars: Vec<char> = item.chars().collect();
    let folded: Vec<char> = chars.iter().map(|&c| lower(c)).collect();
    let mut best: Option<(i64, Vec<usize>)> = None;
    for start in 0..folded.len() {
        if folded[start] != q[0] {
            continue;
        }
        let mut hits = vec![start];
        let mut i = start + 1;
        for &qc in &q[1..] {
            while i < folded.len() && folded[i] != qc {
                i += 1;
            }
            if i == folded.len() {
                break;
            }
            hits.push(i);
            i += 1;
        }
        // No later start can match what this one could not.
        if hits.len() < q.len() {
            break;
        }
        let s = fuzzy_score(&chars, &hits);
        if best.as_ref().is_none_or(|(b, _)| s > *b) {
            best = Some((s, hits));
        }
    }
    best
}

fn fuzzy_score(chars: &[char], hits: &[usize]) -> i64 {
    let mut score = 0i64;
    let mut run = 0i64;
    for (k, &p) in hits.iter().enumerate() {
        if p == 0 {
            score += 10;
        } else {
            let prev = chars[p - 1];
            let after_separator = " _-./\\:()".contains(prev);
            let camel_case = prev.is_lowercase() && chars[p].is_uppercase();
            if after_separator || camel_case {
                score += 20;
            }
        }
        if k > 0 && hits[k - 1] + 1 == p {
            run += 1;
            score += 5 * run;
        } else {
            run = 0;
        }
    }
    score -= (5 * hits[0] as i64).min(15);
    score - (chars.len() - hits.len()) as i64
}

/// The items `query` matches, best first (ties in their order); all of them,
/// in order, for an empty query. Each with the characters it matched.
pub(crate) fn matches(query: &str, items: &[&str]) -> Vec<(usize, Vec<usize>)> {
    let mut found: Vec<(i64, usize, Vec<usize>)> = items
        .iter()
        .enumerate()
        .filter_map(|(i, item)| fuzzy(query, item).map(|(s, hits)| (s, i, hits)))
        .collect();
    found.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    found.into_iter().map(|(_, i, hits)| (i, hits)).collect()
}

// ---------------------------------------------------------------- a line of text

/// The input line: characters and the cursor, with readline's keys.
#[derive(Default)]
struct Line {
    chars: Vec<char>,
    pos: usize,
}

impl Line {
    fn text(&self) -> String {
        self.chars.iter().collect()
    }

    fn edit(&mut self, key: Key) {
        let len = self.chars.len();
        match key {
            Key::Char(c) => {
                self.chars.insert(self.pos, c);
                self.pos += 1;
            }
            Key::Backspace if self.pos > 0 => {
                self.pos -= 1;
                self.chars.remove(self.pos);
            }
            Key::Delete | Key::Ctrl('d') if self.pos < len => {
                self.chars.remove(self.pos);
            }
            Key::Left | Key::Ctrl('b') => self.pos = self.pos.saturating_sub(1),
            Key::Right | Key::Ctrl('f') => self.pos = (self.pos + 1).min(len),
            Key::Home | Key::Ctrl('a') => self.pos = 0,
            Key::End | Key::Ctrl('e') => self.pos = len,
            Key::Ctrl('u') => {
                self.chars.drain(..self.pos);
                self.pos = 0;
            }
            Key::Ctrl('k') => self.chars.truncate(self.pos),
            Key::Ctrl('w') => {
                let mut start = self.pos;
                while start > 0 && self.chars[start - 1] == ' ' {
                    start -= 1;
                }
                while start > 0 && self.chars[start - 1] != ' ' {
                    start -= 1;
                }
                self.chars.drain(start..self.pos);
                self.pos = start;
            }
            _ => {}
        }
    }

    /// The line in `width` columns, the cursor a reversed cell; when empty,
    /// the placeholder in grey under it.
    fn render(&self, width: usize, placeholder: &str) -> String {
        let width = width.max(1);
        if self.chars.is_empty() {
            let mut ph = placeholder.chars();
            let first = ph.next().unwrap_or(' ');
            let rest: String = ph.collect();
            return format!(
                "\x1b[7m{first}\x1b[27m{}",
                fg(
                    FAINT,
                    &truncate(&rest, width.saturating_sub(char_width(first)))
                )
            );
        }
        let (start, end) = line_view(&self.chars, self.pos, width);
        let before: String = self.chars[start..self.pos].iter().collect();
        let at = self.chars.get(self.pos).copied().unwrap_or(' ');
        let after: String = self
            .chars
            .get(self.pos + 1..end.max(self.pos + 1))
            .unwrap_or_default()
            .iter()
            .collect();
        format!("{before}\x1b[7m{at}\x1b[27m{after}")
    }
}

/// The characters `[start, end)` a line shows in `width` columns with the
/// cursor (at `pos`, one cell even past the end) in view.
pub(crate) fn line_view(chars: &[char], pos: usize, width: usize) -> (usize, usize) {
    let width = width.max(1);
    let cell = |i: usize| chars.get(i).map_or(1, |&c| char_width(c).max(1));
    let mut start = 0;
    let mut used: usize = chars[..pos].iter().map(|&c| char_width(c)).sum::<usize>() + cell(pos);
    while used > width && start < pos {
        used -= char_width(chars[start]);
        start += 1;
    }
    let mut end = pos.min(chars.len());
    if end < chars.len() {
        end += 1;
    }
    while end < chars.len() && used + char_width(chars[end]) <= width {
        used += char_width(chars[end]);
        end += 1;
    }
    (start, end)
}

// ---------------------------------------------------------------- keys

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Key {
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Enter,
    Esc,
    Tab,
    BackTab,
    Backspace,
    Delete,
    Ctrl(char),
    Char(char),
    Unknown,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Parse {
    /// A key, and how many bytes it took.
    Key(Key, usize),
    /// The start of a sequence: wait a moment for the rest.
    Incomplete,
}

/// The first key in what the terminal sent.
pub(crate) fn parse_key(b: &[u8]) -> Parse {
    let Some(&first) = b.first() else {
        return Parse::Incomplete;
    };
    match first {
        0x1b => match b.get(1) {
            None => Parse::Incomplete,
            Some(b'[') => {
                for (i, &c) in b.iter().enumerate().skip(2) {
                    if (0x40..=0x7e).contains(&c) {
                        return Parse::Key(csi_key(&b[2..i], c), i + 1);
                    }
                    if !(0x20..=0x3f).contains(&c) {
                        return Parse::Key(Key::Unknown, i);
                    }
                }
                Parse::Incomplete
            }
            Some(b'O') => match b.get(2) {
                None => Parse::Incomplete,
                Some(&c) => Parse::Key(csi_key(&[], c), 3),
            },
            Some(0x1b) => Parse::Key(Key::Esc, 1),
            // alt-backspace: the word before.
            Some(0x7f) => Parse::Key(Key::Ctrl('w'), 2),
            Some(_) => Parse::Key(Key::Unknown, 2),
        },
        b'\r' | b'\n' => Parse::Key(Key::Enter, 1),
        b'\t' => Parse::Key(Key::Tab, 1),
        0x7f | 0x08 => Parse::Key(Key::Backspace, 1),
        0x01..=0x1a => Parse::Key(Key::Ctrl((b'a' + first - 1) as char), 1),
        0x00..=0x1f => Parse::Key(Key::Unknown, 1),
        0x20..=0x7e => Parse::Key(Key::Char(first as char), 1),
        _ => {
            let len = match first {
                0xc0..=0xdf => 2,
                0xe0..=0xef => 3,
                0xf0..=0xf7 => 4,
                _ => return Parse::Key(Key::Unknown, 1),
            };
            if b.len() < len {
                return Parse::Incomplete;
            }
            match std::str::from_utf8(&b[..len])
                .ok()
                .and_then(|s| s.chars().next())
            {
                Some(c) => Parse::Key(Key::Char(c), len),
                None => Parse::Key(Key::Unknown, 1),
            }
        }
    }
}

/// CSI (`ESC [ params final`) and SS3 (`ESC O final`) keys; modifiers
/// (`1;5A`) ignored.
fn csi_key(params: &[u8], fin: u8) -> Key {
    match fin {
        b'A' => Key::Up,
        b'B' => Key::Down,
        b'C' => Key::Right,
        b'D' => Key::Left,
        b'H' => Key::Home,
        b'F' => Key::End,
        b'Z' => Key::BackTab,
        b'~' => {
            let n = params.split(|&c| c == b';').next().unwrap_or_default();
            match n {
                b"1" | b"7" => Key::Home,
                b"4" | b"8" => Key::End,
                b"3" => Key::Delete,
                b"5" => Key::PageUp,
                b"6" => Key::PageDown,
                _ => Key::Unknown,
            }
        }
        _ => Key::Unknown,
    }
}

// ---------------------------------------------------------------- the terminal

/// The terminal's settings before the first prompt: what every way out
/// puts back.
static COOKED: OnceLock<libc::termios> = OnceLock::new();
/// The tty's descriptor while a prompt holds it in raw mode, else -1.
static RAW_FD: AtomicI32 = AtomicI32::new(-1);
/// The pager's alternate screen is up.
static ALT: AtomicBool = AtomicBool::new(false);

/// Undo raw mode, show the cursor, leave the alternate screen. Async-signal
/// safe (atomics, write, tcsetattr), and a no-op when nothing is raw.
fn restore_tty() {
    let fd = RAW_FD.swap(-1, Ordering::SeqCst);
    if fd < 0 {
        return;
    }
    let seq: &[u8] = if ALT.swap(false, Ordering::SeqCst) {
        b"\x1b[?25h\x1b[?1049l"
    } else {
        b"\x1b[?25h"
    };
    // SAFETY: fd is the open tty a Term holds; the buffer outlives the call.
    unsafe {
        libc::write(fd, seq.as_ptr().cast(), seq.len());
    }
    if let Some(t) = COOKED.get() {
        // SAFETY: a termios tcgetattr filled.
        unsafe {
            libc::tcsetattr(fd, libc::TCSANOW, t);
        }
    }
}

/// A signal that ends the process: the terminal back first, then the
/// default action.
extern "C" fn on_signal(sig: libc::c_int) {
    restore_tty();
    // SAFETY: signal and raise are async-signal-safe.
    unsafe {
        libc::signal(sig, libc::SIG_DFL);
        libc::raise(sig);
    }
}

/// The panic hook restores the terminal before the message is printed (it
/// would be lost on the alternate screen, garbled in raw mode).
fn hook_panics() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let prev = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            restore_tty();
            prev(info);
        }));
    });
}

const SIGNALS: [libc::c_int; 4] = [libc::SIGINT, libc::SIGTERM, libc::SIGHUP, libc::SIGQUIT];

/// The tty in raw mode for one prompt; dropping it (a return, `?`, a panic
/// unwinding) puts the terminal back.
struct Term {
    tty: File,
    pending: Vec<u8>,
    /// Rows of the inline frame on the screen.
    drawn: usize,
    old_actions: Vec<(libc::c_int, libc::sigaction)>,
}

impl Term {
    fn open() -> std::io::Result<Term> {
        let tty = OpenOptions::new().read(true).write(true).open("/dev/tty")?;
        let fd = tty.as_raw_fd();
        // SAFETY: termios is plain data; tcgetattr fills it.
        let mut now: libc::termios = unsafe { std::mem::zeroed() };
        // SAFETY: fd is open; now is a valid termios.
        if unsafe { libc::tcgetattr(fd, &mut now) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        let cooked = *COOKED.get_or_init(|| now);
        let mut raw = cooked;
        raw.c_lflag &= !(libc::ICANON | libc::ECHO | libc::ISIG | libc::IEXTEN);
        raw.c_iflag &= !(libc::IXON | libc::ICRNL | libc::INLCR | libc::BRKINT | libc::ISTRIP);
        raw.c_cc[libc::VMIN] = 1;
        raw.c_cc[libc::VTIME] = 0;
        hook_panics();
        let mut term = Term {
            tty,
            pending: Vec::new(),
            drawn: 0,
            old_actions: Vec::new(),
        };
        term.catch_signals();
        RAW_FD.store(fd, Ordering::SeqCst);
        // SAFETY: fd is open; raw is a valid termios.
        if unsafe { libc::tcsetattr(fd, libc::TCSANOW, &raw) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        term.write("\x1b[?25l");
        Ok(term)
    }

    /// The signals that end the process restore the terminal first; one
    /// already ignored stays ignored.
    fn catch_signals(&mut self) {
        for sig in SIGNALS {
            // SAFETY: sigaction with zeroed, then filled, structs.
            unsafe {
                let mut sa: libc::sigaction = std::mem::zeroed();
                sa.sa_sigaction = on_signal as extern "C" fn(libc::c_int) as libc::sighandler_t;
                libc::sigemptyset(&mut sa.sa_mask);
                let mut old: libc::sigaction = std::mem::zeroed();
                if libc::sigaction(sig, &sa, &mut old) != 0 {
                    continue;
                }
                if old.sa_sigaction == libc::SIG_IGN {
                    libc::sigaction(sig, &old, std::ptr::null_mut());
                } else {
                    self.old_actions.push((sig, old));
                }
            }
        }
    }

    fn alt_screen(&mut self) {
        ALT.store(true, Ordering::SeqCst);
        self.write("\x1b[?1049h\x1b[H\x1b[2J");
    }

    fn write(&mut self, s: &str) {
        let _ = self.tty.write_all(s.as_bytes());
        let _ = self.tty.flush();
    }

    /// Columns and rows; 80x24 when the tty does not say.
    fn size(&self) -> (usize, usize) {
        // SAFETY: winsize is plain data; TIOCGWINSZ fills it.
        let mut ws: libc::winsize = unsafe { std::mem::zeroed() };
        // SAFETY: the fd is open; ws is a valid winsize.
        let ok = unsafe { libc::ioctl(self.tty.as_raw_fd(), libc::TIOCGWINSZ, &mut ws) } == 0;
        if ok && ws.ws_col > 0 && ws.ws_row > 0 {
            (ws.ws_col as usize, ws.ws_row as usize)
        } else {
            (80, 24)
        }
    }

    /// Replace the inline frame: back to its first row, clear down, draw.
    /// Rows are at most the width, so the count of rows is the count of lines.
    fn draw(&mut self, lines: &[String]) {
        let (_, rows) = self.size();
        let lines = &lines[..lines.len().min(rows.max(1))];
        let mut out = self.rewind();
        out += &lines.join("\r\n");
        self.write(&out);
        self.drawn = lines.len();
    }

    /// Erase the inline frame, the cursor back where it started.
    fn clear(&mut self) {
        let out = self.rewind();
        self.write(&out);
        self.drawn = 0;
    }

    fn rewind(&self) -> String {
        let mut out = String::new();
        if self.drawn > 1 {
            out += &format!("\x1b[{}A", self.drawn - 1);
        }
        out += "\r\x1b[J";
        out
    }

    /// Read what is there within `timeout_ms`: false when nothing came. A
    /// closed terminal reads as ctrl-c, so every prompt ends.
    fn fill(&mut self, timeout_ms: i32) -> bool {
        let fd = self.tty.as_raw_fd();
        // select, not poll: macOS's poll does not take tty devices (POLLNVAL
        // at once, and the read then blocks past every timeout). A descriptor
        // past select's reach just blocks for the next key.
        let selectable = (fd as usize) < libc::FD_SETSIZE;
        // SAFETY: fd_set and timeval are plain data; FD_SET with an open fd
        // below FD_SETSIZE.
        let n = if !selectable {
            1
        } else {
            unsafe {
                let mut set: libc::fd_set = std::mem::zeroed();
                libc::FD_ZERO(&mut set);
                libc::FD_SET(fd, &mut set);
                let mut tv = libc::timeval {
                    tv_sec: (timeout_ms / 1000) as libc::time_t,
                    tv_usec: ((timeout_ms % 1000) * 1000) as libc::suseconds_t,
                };
                libc::select(
                    fd + 1,
                    &mut set,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    &mut tv,
                )
            }
        };
        if n <= 0 {
            return false;
        }
        let mut buf = [0u8; 256];
        // SAFETY: buf is writable for its length.
        let got = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) };
        if got <= 0 {
            let interrupted = got < 0
                && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted;
            if !interrupted {
                self.pending.push(0x03);
                return true;
            }
            return false;
        }
        self.pending.extend_from_slice(&buf[..got as usize]);
        true
    }

    /// The next key within `timeout_ms`, None when none came.
    fn key(&mut self, timeout_ms: i32) -> Option<Key> {
        loop {
            if !self.pending.is_empty() {
                match parse_key(&self.pending) {
                    Parse::Key(k, n) => {
                        self.pending.drain(..n);
                        return Some(k);
                    }
                    Parse::Incomplete => {
                        if self.fill(ESC_WAIT_MS) {
                            continue;
                        }
                        // Nothing more: a lone esc, or a sequence cut short.
                        let k = if self.pending[0] == 0x1b {
                            Key::Esc
                        } else {
                            Key::Unknown
                        };
                        self.pending.drain(..1);
                        return Some(k);
                    }
                }
            }
            if !self.fill(timeout_ms) {
                return None;
            }
        }
    }

    /// The next key; None when the terminal changed size (redraw).
    fn event(&mut self) -> Option<Key> {
        let size = self.size();
        loop {
            if let Some(k) = self.key(RESIZE_POLL_MS) {
                return Some(k);
            }
            if self.size() != size {
                return None;
            }
        }
    }
}

impl Drop for Term {
    fn drop(&mut self) {
        restore_tty();
        for (sig, old) in self.old_actions.drain(..) {
            // SAFETY: old is what sigaction returned for sig.
            unsafe {
                libc::sigaction(sig, &old, std::ptr::null_mut());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn widths() {
        assert_eq!(str_width("minbar"), 6);
        assert_eq!(str_width("a — b"), 5);
        assert_eq!(str_width("日本"), 4);
        assert_eq!(str_width("e\u{301}"), 1);
        assert_eq!(str_width("🚀"), 2);
        assert_eq!(str_width("\x07"), 0);
    }

    #[test]
    fn truncation() {
        assert_eq!(truncate("Status", 10), "Status");
        assert_eq!(truncate("Status", 6), "Status");
        assert_eq!(truncate("Status", 5), "Stat…");
        assert_eq!(truncate("Status", 1), "…");
        assert_eq!(truncate("Status", 0), "");
        // A wide character that would straddle the cut is left out.
        assert_eq!(truncate("ab日本", 4), "ab…");
        assert_eq!(str_width(&truncate("ab日本cd", 5)), 5);
    }

    #[test]
    fn hard_wrap() {
        assert_eq!(wrap("abcdefg", 3), ["abc", "def", "g"]);
        assert_eq!(wrap("", 3), [""]);
        assert_eq!(wrap("abc", 3), ["abc"]);
        assert_eq!(wrap("a日本", 3), ["a日", "本"]);
        assert_eq!(wrap("abc", 0), ["a", "b", "c"]);
    }

    #[test]
    fn word_wrapping() {
        assert_eq!(
            word_wrap("controls — enter toggles  (esc: back)", 20),
            ["controls — enter", "toggles  (esc: back)"]
        );
        assert_eq!(word_wrap("short", 20), ["short"]);
        assert_eq!(word_wrap("a\nb c", 20), ["a", "b c"]);
        assert_eq!(word_wrap("abcdefghij xy", 4), ["abcd", "efgh", "ij", "xy"]);
        // The spaces a break falls on go; a row never starts with one.
        assert_eq!(word_wrap("ab  cd", 2), ["ab", "cd"]);
        for row in word_wrap(
            "layout — enter changes it and reloads; runtime only, minbar.conf stays the default  (esc: back)",
            30,
        ) {
            assert!(str_width(&row) <= 30, "{row:?}");
        }
    }

    #[test]
    fn windows() {
        // It fits: from the top.
        assert_eq!(scroll(3, 2, 10, 5), 0);
        // In view: where it was.
        assert_eq!(scroll(2, 5, 4, 20), 2);
        // Below: just enough to show it last.
        assert_eq!(scroll(0, 12, 10, 20), 3);
        // Above: shown first.
        assert_eq!(scroll(8, 4, 10, 20), 4);
        // The list got shorter (a filter): never past its end.
        assert_eq!(scroll(15, 2, 10, 12), 2);
        assert_eq!(scroll(15, 11, 10, 12), 2);
        // Wrapping to the top from the bottom.
        assert_eq!(scroll(10, 0, 10, 20), 0);
    }

    #[test]
    fn fuzzy_matching() {
        assert_eq!(fuzzy("", "Safari"), Some((0, vec![])));
        assert!(fuzzy("sfr", "Safari").is_some());
        assert!(fuzzy("SAF", "safari").is_some());
        assert!(fuzzy("xyz", "Safari").is_none());
        assert!(fuzzy("fs", "Safari").is_none());
        assert_eq!(fuzzy("saf", "Safari").unwrap().1, [0, 1, 2]);
        // The best place for the letters: the word start, not the first hit.
        assert_eq!(fuzzy("te", "Notes Terminal").unwrap().1, [6, 7]);
    }

    #[test]
    fn filter_order() {
        let items = ["Messages", "Safari", "System Settings", "Slack"];
        let all: Vec<usize> = matches("", &items).into_iter().map(|m| m.0).collect();
        assert_eq!(all, [0, 1, 2, 3]);
        let s: Vec<usize> = matches("s", &items).into_iter().map(|m| m.0).collect();
        // Starts first, the shorter (fewer letters left over) ahead; then
        // the one with an s inside.
        assert_eq!(s, [3, 1, 2, 0]);
        let ss: Vec<&str> = matches("sset", &items)
            .into_iter()
            .map(|m| items[m.0])
            .collect();
        assert_eq!(ss, ["System Settings"]);
        assert!(matches("zz", &items).is_empty());
    }

    #[test]
    fn keys() {
        use Parse::{Incomplete, Key as K};
        assert_eq!(parse_key(b"\x1b[A"), K(Key::Up, 3));
        assert_eq!(parse_key(b"\x1b[Bj"), K(Key::Down, 3));
        assert_eq!(parse_key(b"\x1bOC"), K(Key::Right, 3));
        assert_eq!(parse_key(b"\x1b[1;5D"), K(Key::Left, 6));
        assert_eq!(parse_key(b"\x1b[5~"), K(Key::PageUp, 4));
        assert_eq!(parse_key(b"\x1b[6~"), K(Key::PageDown, 4));
        assert_eq!(parse_key(b"\x1b[3~"), K(Key::Delete, 4));
        assert_eq!(parse_key(b"\x1b[H"), K(Key::Home, 3));
        assert_eq!(parse_key(b"\x1b[4~"), K(Key::End, 4));
        assert_eq!(parse_key(b"\x1b[Z"), K(Key::BackTab, 3));
        assert_eq!(parse_key(b"\x1b"), Incomplete);
        assert_eq!(parse_key(b"\x1b["), Incomplete);
        assert_eq!(parse_key(b"\x1b[1;"), Incomplete);
        assert_eq!(parse_key(b"\x1b\x1b[A"), K(Key::Esc, 1));
        assert_eq!(parse_key(b"\r"), K(Key::Enter, 1));
        assert_eq!(parse_key(b"\n"), K(Key::Enter, 1));
        assert_eq!(parse_key(b"\x03"), K(Key::Ctrl('c'), 1));
        assert_eq!(parse_key(b"\x7f"), K(Key::Backspace, 1));
        assert_eq!(parse_key(b"\t"), K(Key::Tab, 1));
        assert_eq!(parse_key(b"q"), K(Key::Char('q'), 1));
        assert_eq!(parse_key("é".as_bytes()), K(Key::Char('é'), 2));
        assert_eq!(parse_key(&"日".as_bytes()[..2]), Incomplete);
        assert_eq!(parse_key(&[0xff]), K(Key::Unknown, 1));
    }

    #[test]
    fn line_editing() {
        let mut l = Line::default();
        for c in "hello world".chars() {
            l.edit(Key::Char(c));
        }
        assert_eq!(l.text(), "hello world");
        l.edit(Key::Ctrl('w'));
        assert_eq!(l.text(), "hello ");
        l.edit(Key::Backspace);
        l.edit(Key::Home);
        l.edit(Key::Char('>'));
        assert_eq!(l.text(), ">hello");
        l.edit(Key::Right);
        l.edit(Key::Delete);
        assert_eq!(l.text(), ">hllo");
        l.edit(Key::Ctrl('k'));
        assert_eq!(l.text(), ">h");
        l.edit(Key::End);
        l.edit(Key::Ctrl('u'));
        assert_eq!(l.text(), "");
        l.edit(Key::Backspace);
        assert_eq!((l.text(), l.pos), (String::new(), 0));
    }

    #[test]
    fn line_views() {
        let chars: Vec<char> = "abcdefghij".chars().collect();
        // Fits: all of it.
        assert_eq!(line_view(&chars, 10, 20), (0, 10));
        // The cursor at the end of a long line: its tail, and the cursor cell.
        assert_eq!(line_view(&chars, 10, 5), (6, 10));
        // The cursor at the start: the head.
        assert_eq!(line_view(&chars, 0, 5), (0, 5));
        assert_eq!(line_view(&chars, 5, 4), (2, 6));
    }

    #[test]
    fn sanitizing() {
        assert_eq!(sanitize("\x1b[1mMinBar\x1b[0m 0.2.2\n"), "MinBar 0.2.2\n");
        assert_eq!(sanitize("a\tb\n\tc"), "a       b\n        c");
        assert_eq!(sanitize("x\r\n\x1b]0;title\x07y"), "x\ny");
        assert_eq!(sanitize("日\tx"), "日      x");
    }

    #[test]
    fn pager_rows() {
        let rows = page_rows(&["abcdef", "", "gh"], 4);
        assert_eq!(
            rows,
            [
                (Some(1), "abcd".to_string()),
                (None, "ef".to_string()),
                (Some(2), String::new()),
                (Some(3), "gh".to_string()),
            ]
        );
    }

    #[test]
    fn highlighting() {
        // Plain under NO_COLOR or not, the text and the cut are the same.
        let h = highlight("Safari", &[0, 1], 4);
        let plain: String = sanitize(&h);
        assert_eq!(plain, "Saf…");
    }
}
