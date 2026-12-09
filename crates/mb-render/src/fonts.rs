//! The fonts MinBar ships, registered for this process only: nothing to
//! install in ~/Library/Fonts.

use std::path::PathBuf;

/// `<root>/fonts`: next to the binary in an install (share/minbar/fonts or
/// the app's Resources/fonts), or MINBAR_ROOT's.
fn fonts_dir() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("MINBAR_FONTS")
        .map(PathBuf::from)
        .filter(|d| d.is_dir())
    {
        return Some(d);
    }
    let d = mb_conf::minbar_root().join("fonts");
    if d.is_dir() {
        return Some(d);
    }
    let exe = std::env::current_exe().ok()?;
    let res = exe.parent()?.parent()?.join("Resources/fonts");
    res.is_dir().then_some(res)
}

pub fn register_bundled() {
    let Some(dir) = fonts_dir() else { return };
    let Ok(rd) = std::fs::read_dir(&dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        let ext = p
            .extension()
            .and_then(|x| x.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if matches!(ext.as_str(), "otf" | "ttf" | "ttc") {
            crate::app::register_font(&p.to_string_lossy());
        }
    }
}
