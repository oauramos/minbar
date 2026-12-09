//! helpers/menus/menus.c in Rust: lists the frontmost app's menus (`-l`),
//! clicks one (`-s N`) or a menu extra by alias (`-s Owner,Name`), and types
//! a key with modifiers (`-k CODE MODS`).
//!
//! Originally from Felix Kratz's dotfiles (github.com/FelixKratz/dotfiles,
//! .config/sketchybar/helpers/menus/menus.c), GPL-3.0; modified for MinBar.
//! Distributed under the GNU General Public License v3.0, see LICENSE.
//!
//! The functions are also called in-process by the bar daemon, for weeks: every
//! CF object is owned and released, and nothing but the read-only SkyLight
//! table is global. AX calls block while an app is hung (up to the AX
//! messaging timeout), and a click waits 150 ms: run them off the event loop.

use std::ffi::CString;

use core_foundation_sys::array::{CFArrayGetCount, CFArrayGetValueAtIndex, CFArrayRef};
use core_foundation_sys::base::{CFGetTypeID, CFTypeRef};
use core_foundation_sys::dictionary::{CFDictionaryGetValue, CFDictionaryRef};
use core_foundation_sys::number::{kCFNumberSInt64Type, CFNumberGetValue, CFNumberRef};

use crate::ax::{self, AX_VALUE_CGPOINT, AX_VALUE_CGSIZE};
use crate::cf::{self, Cf};
use crate::sky;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// No Accessibility grant (menus.c exits 1).
    NotTrusted,
    /// No frontmost app, no menu bar, no such menu or menu extra.
    NotFound,
    /// A key code outside 0-127 (menus.c exits 2).
    BadKey,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::NotTrusted => write!(f, "not trusted for Accessibility"),
            Error::NotFound => write!(f, "not found"),
            Error::BadKey => write!(f, "key code outside 0-127"),
        }
    }
}

impl std::error::Error for Error {}

fn check_trust() -> Result<(), Error> {
    if ax::trusted(false) {
        Ok(())
    } else {
        Err(Error::NotTrusted)
    }
}

/// The frontmost app as an AX element. SkyLight's front process first, as
/// menus.c; without it (a macOS that dropped the symbols), the system-wide
/// element's focused application, the public way.
fn front_app() -> Option<Cf> {
    if let Some(pid) = sky::get().front_pid() {
        // SAFETY: creates a +1 AXUIElement for a pid; never fails for a pid.
        return Cf::owned(unsafe { ax::AXUIElementCreateApplication(pid) });
    }
    // SAFETY: creates a +1 system-wide AXUIElement.
    let system = Cf::owned(unsafe { ax::AXUIElementCreateSystemWide() })?;
    ax::copy_attr(&system, "AXFocusedApplication")
}

/// The CF objects of a CFArray, borrowed from it.
fn array_items(array: &Cf) -> Vec<CFTypeRef> {
    let a = array.as_ptr() as CFArrayRef;
    // SAFETY: AX hands back a CFArray for the children attributes; the type
    // is checked before any array call, and items are borrowed for as long
    // as `array` lives.
    unsafe {
        if CFGetTypeID(a as CFTypeRef) != core_foundation_sys::array::CFArrayGetTypeID() {
            return Vec::new();
        }
        (0..CFArrayGetCount(a))
            .map(|i| CFArrayGetValueAtIndex(a, i) as CFTypeRef)
            .collect()
    }
}

/// The menu bar's visible children: [Apple menu, app menu, File, …].
fn menu_bar_items(app: &Cf) -> Option<(Cf, Vec<CFTypeRef>)> {
    let bar = ax::copy_attr(app, "AXMenuBar")?;
    let children = ax::copy_attr(&bar, "AXVisibleChildren")?;
    let items = array_items(&children);
    Some((children, items))
}

/// Cancel whatever menu is open, give it 150 ms to close, then press: a
/// press while another menu tracks the mouse would be swallowed.
fn click(element: &Cf) {
    ax::perform(element, "AXCancel");
    std::thread::sleep(std::time::Duration::from_millis(150));
    ax::perform(element, "AXPress");
}

fn titles(app: &Cf) -> Vec<String> {
    let Some((_children, items)) = menu_bar_items(app) else {
        return Vec::new();
    };
    // Item 0 is the Apple menu: the bar's chevron opens it.
    items
        .iter()
        .skip(1)
        .filter_map(|&item| {
            let item = Cf::retained(item)?;
            let title = ax::copy_attr(&item, "AXTitle")?;
            cf::to_string(title.as_ptr())
        })
        .collect()
}

/// `menus -l`: the frontmost app's menu titles, in order (the Apple menu
/// excluded). Titles AX can't give are skipped, as menus.c skips them.
pub fn list() -> Result<Vec<String>, Error> {
    check_trust()?;
    let app = front_app().ok_or(Error::NotFound)?;
    Ok(titles(&app))
}

/// `menus -s N`: open visible menu N (0 = Apple menu, 1 = app name, …).
pub fn select(index: u32) -> Result<(), Error> {
    check_trust()?;
    select_unchecked(index as i64)
}

fn select_unchecked(index: i64) -> Result<(), Error> {
    let app = front_app().ok_or(Error::NotFound)?;
    let (_children, items) = menu_bar_items(&app).ok_or(Error::NotFound)?;
    let item = usize::try_from(index)
        .ok()
        .and_then(|i| items.get(i).copied())
        .ok_or(Error::NotFound)?;
    let item = Cf::retained(item).ok_or(Error::NotFound)?;
    click(&item);
    Ok(())
}

fn dict_get(dict: CFDictionaryRef, key: CFTypeRef) -> CFTypeRef {
    // SAFETY: dict is a live CFDictionary from the window list, key a CFString.
    unsafe { CFDictionaryGetValue(dict, key) as CFTypeRef }
}

fn number_i64(n: CFTypeRef) -> Option<i64> {
    let mut v: i64 = 0;
    // SAFETY: n is a CFNumber from the window list; converting to SInt64
    // writes 8 bytes into v.
    let ok = unsafe {
        CFNumberGetValue(
            n as CFNumberRef,
            kCFNumberSInt64Type,
            (&mut v as *mut i64).cast(),
        )
    };
    ok.then_some(v)
}

/// The owner's pid and the window's bounds of the status-item window
/// (layer 0x19) whose "Owner,Name" is `alias`.
fn find_extra_window(alias: &str) -> Option<(libc::pid_t, ax::CGRect)> {
    // SAFETY: kCGWindowListOptionAll, kCGNullWindowID; +1 array or NULL.
    let list = Cf::owned(unsafe { ax::CGWindowListCopyWindowInfo(0, 0) } as CFTypeRef)?;
    for dict in array_items(&list) {
        if dict.is_null() {
            continue;
        }
        let dict = dict as CFDictionaryRef;
        // SAFETY: the kCGWindow* keys are CFString constants exported by CoreGraphics.
        let (owner, owner_pid, name, layer, bounds) = unsafe {
            (
                dict_get(dict, ax::kCGWindowOwnerName as CFTypeRef),
                dict_get(dict, ax::kCGWindowOwnerPID as CFTypeRef),
                dict_get(dict, ax::kCGWindowName as CFTypeRef),
                dict_get(dict, ax::kCGWindowLayer as CFTypeRef),
                dict_get(dict, ax::kCGWindowBounds as CFTypeRef),
            )
        };
        if name.is_null()
            || owner.is_null()
            || owner_pid.is_null()
            || layer.is_null()
            || bounds.is_null()
        {
            continue;
        }
        if number_i64(layer) != Some(0x19) {
            continue;
        }
        let mut rect = ax::CGRect::default();
        // SAFETY: bounds is the window's bounds dictionary; rect an out-pointer.
        if !unsafe {
            ax::CGRectMakeWithDictionaryRepresentation(bounds as CFDictionaryRef, &mut rect)
        } {
            continue;
        }
        let (Some(owner), Some(name)) = (cf::to_string(owner), cf::to_string(name)) else {
            continue;
        };
        if format!("{owner},{name}") == alias {
            let pid = number_i64(owner_pid).unwrap_or(0) as libc::pid_t;
            return (pid != 0).then_some((pid, rect));
        }
    }
    None
}

/// The app's menu extra drawn at that window: its x within 10 px of the
/// window's (the offset is 8 on Sonoma).
fn extra_menu_item(alias: &str) -> Option<Cf> {
    let (pid, bounds) = find_extra_window(alias)?;
    // SAFETY: +1 AXUIElement for the owner's pid.
    let app = Cf::owned(unsafe { ax::AXUIElementCreateApplication(pid) })?;
    let extras = ax::copy_attr(&app, "AXExtrasMenuBar")?;
    let children = ax::copy_attr(&extras, "AXVisibleChildren")?;
    for item in array_items(&children) {
        let Some(item) = Cf::retained(item) else {
            continue;
        };
        let (Some(pos), Some(size)) = (
            ax::copy_attr(&item, "AXPosition"),
            ax::copy_attr(&item, "AXSize"),
        ) else {
            continue;
        };
        let mut position = ax::CGPoint::default();
        let mut extent = ax::CGSize::default();
        // SAFETY: AXValues of the declared kinds, written into matching structs.
        unsafe {
            ax::AXValueGetValue(
                pos.as_ptr(),
                AX_VALUE_CGPOINT,
                (&mut position as *mut ax::CGPoint).cast(),
            );
            ax::AXValueGetValue(
                size.as_ptr(),
                AX_VALUE_CGSIZE,
                (&mut extent as *mut ax::CGSize).cast(),
            );
        }
        if (position.x - bounds.origin.x).abs() <= 10.0 {
            return Some(item);
        }
    }
    None
}

/// `menus -s Owner,Name`: click a menu extra by its alias. With the native
/// bar at alpha 0, the bar is overridden visible (still transparent) for the
/// click, then put back at alpha 1.
///
/// That last step is menus.c's, which exits right after: closing its
/// WindowServer connection drops its alpha, and menubar-alpha's 0 rules
/// again. A long-lived process keeps its connection, so call this through
/// the `menus` executable, not in-process (the bar never calls it).
pub fn select_alias(owner: &str, name: &str) -> Result<(), Error> {
    check_trust()?;
    select_alias_unchecked(&format!("{owner},{name}"))
}

fn select_alias_unchecked(alias: &str) -> Result<(), Error> {
    let item = extra_menu_item(alias).ok_or(Error::NotFound)?;
    let s = sky::get();
    if let Some(cid) = s.cid() {
        s.set_alpha(cid, 0.0);
        s.set_override(cid, true);
        s.set_alpha(cid, 0.0);
        click(&item);
        s.set_override(cid, false);
        s.set_alpha(cid, 1.0);
    } else {
        click(&item);
    }
    Ok(())
}

/// Post one key event; the 8 ms between events is what a keyboard gives.
fn post_one(source: CFTypeRef, key: u16, down: bool, flags: u64) {
    // SAFETY: source may be NULL (allowed); the event is +1 and released.
    unsafe {
        if let Some(event) = Cf::owned(ax::CGEventCreateKeyboardEvent(source, key, down)) {
            ax::CGEventSetFlags(event.as_ptr(), flags);
            ax::CGEventPost(0 /* kCGHIDEventTap */, event.as_ptr());
        }
    }
    std::thread::sleep(std::time::Duration::from_micros(8000));
}

/// kVK_Control, kVK_Option, kVK_Command, kVK_Shift with their flag masks, in
/// press order.
const MODIFIERS: [(&str, u16, u64); 4] = [
    ("ctrl", 59, 0x0004_0000),
    ("alt", 58, 0x0008_0000),
    ("cmd", 55, 0x0010_0000),
    ("shift", 56, 0x0002_0000),
];

/// `menus -k CODE MODS`: type key CODE with MODS, a comma list of ctrl, alt,
/// cmd and shift (`45`, `ctrl,alt,cmd`). For what the bar opens through a
/// system shortcut because no AX element does it: Notification Center, whose
/// clock menu extra, pressed with the native bar hidden, shows the panel for
/// under half a second. The modifiers go down and up as keys of their own,
/// like a keyboard: posted only as flags on the key, the system shortcut
/// matched about one press in four. MODS is matched by substring, as menus.c
/// does with strstr. Takes about 50 ms (8 ms between events): call it off
/// the event loop.
pub fn post_key(code: u16, mods: &str) -> Result<(), Error> {
    check_trust()?;
    if code > 127 {
        return Err(Error::BadKey);
    }
    post_key_unchecked(code, Some(mods));
    Ok(())
}

fn post_key_unchecked(code: u16, mods: Option<&str>) {
    let held: Vec<&(&str, u16, u64)> = MODIFIERS
        .iter()
        .filter(|(name, _, _)| mods.is_some_and(|m| m.contains(name)))
        .collect();
    // SAFETY: kCGEventSourceStateHIDSystemState; +1 or NULL.
    let source = Cf::owned(unsafe { ax::CGEventSourceCreate(1) });
    let src = source.as_ref().map_or(std::ptr::null(), Cf::as_ptr);
    let mut flags = 0u64;
    for (_, key, flag) in &held {
        flags |= flag;
        post_one(src, *key, true, flags);
    }
    post_one(src, code, true, flags);
    post_one(src, code, false, flags);
    for (_, key, flag) in held.iter().rev() {
        flags &= !flag;
        post_one(src, *key, false, flags);
    }
}

/// sscanf(s, "%d"): an optional sign and leading digits after whitespace.
fn scan_int(s: &str) -> Option<i64> {
    let Ok(c) = CString::new(s) else { return None };
    let mut v: libc::c_int = 0;
    // SAFETY: a valid C string, a "%d" format and a matching int out-pointer.
    let n = unsafe { libc::sscanf(c.as_ptr(), c"%d".as_ptr(), &mut v as *mut libc::c_int) };
    (n == 1).then_some(v as i64)
}

/// The `menus` executable: same flags, output and exit codes as menus.c.
/// `args` is the whole argv, argv\[0\] included (the usage line prints it).
///
///   menus                   usage, exit 0
///   menus -l                one title per line (exit 0, also with none)
///   menus -s N | Owner,Name click a menu / a menu extra
///   menus -k CODE [MODS]    type a key; exit 2 for a code outside 0-127
///
/// Untrusted for Accessibility, every form but the bare one exits 1; the
/// dialog shows only with MENUS_PROMPT set.
pub fn cli(args: &[String]) -> i32 {
    let argv0 = args.first().map(String::as_str).unwrap_or("menus");
    if args.len() <= 1 {
        println!("Usage: {argv0} [-l | -s id/alias | -k keycode [mods] ]");
        return 0;
    }
    if !ax::trusted(std::env::var_os("MENUS_PROMPT").is_some()) {
        return 1;
    }
    let a1 = args[1].as_str();
    if (args.len() == 3 || args.len() == 4) && a1 == "-k" {
        return match scan_int(&args[2]) {
            Some(code @ 0..=127) => {
                post_key_unchecked(code as u16, args.get(3).map(String::as_str));
                0
            }
            _ => 2,
        };
    }
    if a1 == "-l" {
        let Some(app) = front_app() else { return 1 };
        let mut out = String::new();
        for t in titles(&app) {
            out.push_str(&t);
            out.push('\n');
        }
        print!("{out}");
    } else if args.len() == 3 && a1 == "-s" {
        match scan_int(&args[2]) {
            Some(id) => {
                if front_app().is_none() {
                    return 1;
                }
                let _ = select_unchecked(id);
            }
            None => {
                let _ = select_alias_unchecked(&args[2]);
            }
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_like_sscanf() {
        assert_eq!(scan_int("45"), Some(45));
        assert_eq!(scan_int(" 7x"), Some(7));
        assert_eq!(scan_int("-3"), Some(-3));
        assert_eq!(scan_int("Control Center,Clock"), None);
        assert_eq!(scan_int(""), None);
    }

    #[test]
    fn modifiers_match_by_substring() {
        let pick = |m: &str| -> Vec<&str> {
            MODIFIERS
                .iter()
                .filter(|(n, _, _)| m.contains(n))
                .map(|(n, _, _)| *n)
                .collect()
        };
        assert_eq!(pick("ctrl,alt,cmd"), ["ctrl", "alt", "cmd"]);
        assert_eq!(pick("cmd,shift"), ["cmd", "shift"]);
        assert!(pick("").is_empty());
    }

    #[test]
    fn usage_without_arguments() {
        assert_eq!(cli(&["menus".to_string()]), 0);
    }
}
