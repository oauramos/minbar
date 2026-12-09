//! Install side of the CLI (cli/install.sh): the signed app, the launchd
//! agents, the font, the Notification Center shortcut, the native menu bar,
//! clawd's Claude Code hooks, and `minbar setup` / `minbar uninstall`, which
//! run them in order. Every step is idempotent, so setup is also how an
//! install is repaired or upgraded.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use mb_conf::Settings;
use sha2::{Digest, Sha256};

use crate::common::{
    self, ctx, daemon_pid, die, has, note, ok, out, out_all, run, sketchybar_bin, which, Exit,
    ALPHA, BUNDLE_ID, LABEL, MICCAM, R, VERSION, WORKSPACES,
};
use crate::prompt::{self, confirm};

// ---------------------------------------------------------------- MinBar.app
//
// macOS ties Accessibility and Full Disk Access to the code signature of the
// process launchd starts, and every helper the bar runs uses that process's
// grants. Package managers sign sketchybar ad hoc, so its identity is the
// file's hash and every upgrade drops the grants. MinBar copies the binary,
// unmodified, into MinBar.app (/Applications; a fixed bundle id) and signs it
// with a certificate of your own: the identity becomes "bundle id + that
// certificate", which an upgrade keeps. No certificate: signed ad hoc.

fn app_stamp() -> PathBuf {
    ctx().state.join("app-built-from")
}

fn app_icon() -> PathBuf {
    ctx().root.join("app/AppIcon.icns")
}

fn sha256_file(p: &Path) -> String {
    match std::fs::read(p) {
        Ok(bytes) => Sha256::digest(&bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect(),
        Err(_) => String::new(),
    }
}

pub fn has_identity(id: &str) -> bool {
    out("security", &["find-identity", "-v", "-p", "codesigning"]).contains(&format!("\"{id}\""))
}

/// -dvv: plain -dv prints no Authority lines, which read as "not signed by it"
/// and rebuilt (and re-signed) the app on every restart.
fn app_signed_by_identity(id: &str) -> bool {
    let want = format!("Authority={id}");
    out_all(
        "codesign",
        &[std::ffi::OsStr::new("-dvv"), ctx().app.as_os_str()],
    )
    .lines()
    .any(|l| l == want)
}

/// Everything the bundle is made of; a different line means rebuild it.
fn app_wanted(s: &Settings) -> R<String> {
    let sb = sketchybar_bin()?;
    Ok(format!(
        "{} {} {} {} {} {}",
        ctx().app.display(),
        sb.display(),
        sha256_file(&sb),
        VERSION,
        s.signing_identity,
        sha256_file(&app_icon())
    ))
}

pub fn app_current(s: &Settings) -> R<bool> {
    let stamp = std::fs::read_to_string(app_stamp()).unwrap_or_default();
    Ok(stamp.trim_end_matches('\n') == app_wanted(s)?
        && ok(
            "codesign",
            &[std::ffi::OsStr::new("--verify"), ctx().app.as_os_str()],
        )
        && (!has_identity(&s.signing_identity) || app_signed_by_identity(&s.signing_identity)))
}

/// SketchyBar's own license goes in the bundle: Homebrew keeps it next to the
/// binary's prefix; otherwise MinBar's copy (the same GPL-3.0 text).
fn sketchybar_license() -> R<Option<PathBuf>> {
    let sb = sketchybar_bin()?;
    let prefix = sb
        .parent()
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .unwrap_or_default();
    let candidates = [
        prefix.join("LICENSE.md"),
        prefix.join("LICENSE"),
        prefix.join("share/doc/sketchybar/LICENSE.md"),
        ctx().root.join("LICENSE"),
    ];
    Ok(candidates.into_iter().find(|f| f.is_file()))
}

pub fn app_signature(s: &Settings) -> String {
    if !ctx().app.is_dir() {
        "not built".into()
    } else if app_signed_by_identity(&s.signing_identity) {
        format!("signed by {}", s.signing_identity)
    } else {
        "signed ad hoc".into()
    }
}

fn io<T>(r: std::io::Result<T>, what: impl std::fmt::Display) -> R<T> {
    r.map_err(|e| {
        eprintln!("minbar: {what}: {e}");
        Exit(1)
    })
}

/// `minbar app [--force] [--quiet] [--restart]`
pub fn do_app(args: &[&str]) -> R {
    let (mut force, mut quiet, mut restart) = (false, false, false);
    for a in args {
        match *a {
            "--force" => force = true,
            "--quiet" => quiet = true,
            "--restart" => restart = true,
            _ => die!("app [--force] [--quiet] [--restart]"),
        }
    }
    let s = Settings::load();
    let app = &ctx().app;
    if !force && app_current(&s)? {
        if !quiet {
            note(format!("MinBar.app is up to date ({})", app_signature(&s)));
        }
        return Ok(());
    }
    let sb = sketchybar_bin()?;
    let version = out(sb.to_str().unwrap_or("sketchybar"), &["--version"]);
    let version = version.lines().next().unwrap_or("").trim();
    let version = version.strip_prefix("sketchybar-v").unwrap_or(version);
    let _ = std::fs::remove_dir_all(app);
    let contents = app.join("Contents");
    io(
        std::fs::create_dir_all(contents.join("MacOS")),
        contents.display(),
    )?;
    io(
        std::fs::create_dir_all(contents.join("Resources")),
        contents.display(),
    )?;
    io(std::fs::create_dir_all(&ctx().state), ctx().state.display())?;
    let exe = contents.join("MacOS/sketchybar");
    io(std::fs::copy(&sb, &exe), exe.display())?;
    io(
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)),
        exe.display(),
    )?;
    let template = ctx().root.join("app/Info.plist.in");
    let plist = io(std::fs::read_to_string(&template), template.display())?
        .replace("@VERSION@", if version.is_empty() { "0" } else { version })
        .replace("@BUNDLE_ID@", BUNDLE_ID)
        .replace("@MINBAR_VERSION@", VERSION);
    io(
        std::fs::write(contents.join("Info.plist"), plist),
        "Info.plist",
    )?;
    let Some(license) = sketchybar_license()? else {
        die!(
            "no LICENSE for MinBar.app (looked next to sketchybar and in {})",
            ctx().root.display()
        )
    };
    io(
        std::fs::copy(&license, contents.join("Resources/LICENSE.md")),
        license.display(),
    )?;
    let icon = contents.join("Resources/AppIcon.icns");
    io(std::fs::copy(app_icon(), &icon), app_icon().display())?;
    io(
        std::fs::set_permissions(&icon, std::fs::Permissions::from_mode(0o644)),
        icon.display(),
    )?;
    let id = &s.signing_identity;
    let signed = has_identity(id)
        && std::process::Command::new("codesign")
            .args(["--force", "--sign", id])
            .arg(app)
            .stderr(std::process::Stdio::null())
            .status()
            .map(|st| st.success())
            .unwrap_or(false);
    if !signed {
        note(format!(
            "no usable '{id}' certificate: MinBar.app is signed ad hoc, so its permissions reset whenever sketchybar is upgraded (minbar identity create)"
        ));
        run(
            "codesign",
            &[
                std::ffi::OsStr::new("--force"),
                "--sign".as_ref(),
                "-".as_ref(),
                app.as_os_str(),
            ],
        )?;
    }
    io(
        std::fs::write(app_stamp(), format!("{}\n", app_wanted(&s)?)),
        app_stamp().display(),
    )?;
    remove_other_apps();
    if !quiet {
        note(format!("built {} ({})", app.display(), app_signature(&s)));
    }
    // --restart: a running bar moves onto the new binary (its agent is loaded).
    let target = format!("{}/{LABEL}", ctx().gui);
    if restart && ok("launchctl", &["print", &target]) {
        let _ = run("launchctl", &["kickstart", "-k", &target]);
    }
    Ok(())
}

/// A MinBar.app MinBar built elsewhere before (it moved): ours by bundle id.
fn remove_other_apps() {
    for d in [
        PathBuf::from("/Applications"),
        ctx().home.join("Applications"),
    ] {
        let other = d.join("MinBar.app");
        if other == ctx().app {
            continue;
        }
        let info = d.join("MinBar.app/Contents/Info");
        let id = out(
            "defaults",
            &[
                std::ffi::OsStr::new("read"),
                info.as_os_str(),
                "CFBundleIdentifier".as_ref(),
            ],
        );
        if id.trim_end() != BUNDLE_ID {
            continue;
        }
        if std::fs::remove_dir_all(&other).is_ok() {
            note(format!("removed the old {}", other.display()));
        }
    }
}

// ---------------------------------------------------------------- identity
//
// A self-signed code-signing certificate in the login keychain, made once per
// Mac. macOS asks for your password when the certificate is trusted for code
// signing. /usr/bin/openssl on purpose: macOS's `security import` reads the
// PKCS#12 algorithms LibreSSL writes, not OpenSSL 3's defaults.

/// `minbar identity [status|create]`
pub fn do_identity(verb: &str) -> R {
    let s = Settings::load();
    let id = &s.signing_identity;
    match if verb.is_empty() { "status" } else { verb } {
        "status" => {
            if has_identity(id) {
                println!("'{id}': in the keychain, trusted for code signing");
            } else if identity_imported(id) {
                println!("'{id}': in the keychain but NOT trusted (minbar identity create)");
            } else {
                println!("'{id}': missing (minbar identity create)");
            }
            Ok(())
        }
        "create" => identity_create(id),
        _ => die!("identity [status|create]"),
    }
}

/// In the keychain at all, trusted or not (find-identity without -v).
fn identity_imported(id: &str) -> bool {
    out("security", &["find-identity", "-p", "codesigning"]).contains(&format!("\"{id}\""))
}

fn identity_trust_help(id: &str) {
    note(format!(
        "trust it by hand: Keychain Access › login › My Certificates › '{id}' ›"
    ));
    note("Get Info › Trust › Code Signing: Always Trust; then `minbar app --restart`.");
}

fn login_keychain() -> PathBuf {
    ctx().home.join("Library/Keychains/login.keychain-db")
}

fn temp_dir() -> R<PathBuf> {
    let dir = std::env::temp_dir().join(format!("minbar.{}.{}", std::process::id(), nanos()));
    io(std::fs::create_dir_all(&dir), dir.display())?;
    io(
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)),
        dir.display(),
    )?;
    Ok(dir)
}

fn nanos() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0)
}

/// macOS asks for your password (a system dialog) to store the trust setting.
fn identity_trust(id: &str) -> R {
    let tmp = temp_dir()?;
    let pem = tmp.join("cert.pem");
    let cert = out("security", &["find-certificate", "-c", id, "-p"]);
    let _ = std::fs::write(&pem, cert);
    note(format!(
        "trusting '{id}' for code signing: macOS asks for your password in a dialog"
    ));
    // trustRoot: the certificate is self-signed, so it is its own root
    // (trustAsRoot is for certificates someone else issued and is refused here).
    let kc = login_keychain();
    let trust = |how: &str| {
        run(
            "security",
            &[
                std::ffi::OsStr::new("add-trusted-cert"),
                "-r".as_ref(),
                how.as_ref(),
                "-p".as_ref(),
                "codeSign".as_ref(),
                "-k".as_ref(),
                kc.as_os_str(),
                pem.as_os_str(),
            ],
        )
        .is_ok()
    };
    let _ = trust("trustRoot") || trust("trustAsRoot");
    let _ = std::fs::remove_dir_all(&tmp);
    Ok(())
}

fn identity_create(id: &str) -> R {
    if has_identity(id) {
        note(format!("'{id}' is already in the keychain"));
        return Ok(());
    }
    if identity_imported(id) {
        identity_trust(id)?;
        if has_identity(id) {
            note(format!(
                "'{id}' trusted; `minbar app --restart` signs MinBar.app with it"
            ));
            return Ok(());
        }
        identity_trust_help(id);
        return Err(Exit(1));
    }
    let tmp = temp_dir()?;
    let cnf = format!(
        "[req]\ndistinguished_name = dn\nx509_extensions = ext\nprompt = no\n[dn]\nCN = {id}\n[ext]\n\
         basicConstraints = critical, CA:false\nkeyUsage = critical, digitalSignature\n\
         extendedKeyUsage = critical, codeSigning\n"
    );
    io(std::fs::write(tmp.join("req.cnf"), cnf), "req.cnf")?;
    let p = |name: &str| tmp.join(name).to_string_lossy().into_owned();
    let made = ok(
        "/usr/bin/openssl",
        &[
            "req",
            "-x509",
            "-newkey",
            "rsa:2048",
            "-nodes",
            "-days",
            "3650",
            "-config",
            &p("req.cnf"),
            "-keyout",
            &p("key.pem"),
            "-out",
            &p("cert.pem"),
        ],
    ) && ok(
        "/usr/bin/openssl",
        &[
            "pkcs12",
            "-export",
            "-inkey",
            &p("key.pem"),
            "-in",
            &p("cert.pem"),
            "-name",
            id,
            "-out",
            &p("id.p12"),
            "-passout",
            "pass:minbar",
        ],
    ) && std::process::Command::new("security")
        .args(["import", &p("id.p12"), "-k"])
        .arg(login_keychain())
        .args(["-P", "minbar", "-T", "/usr/bin/codesign"])
        .stdout(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    let _ = std::fs::remove_dir_all(&tmp);
    if made {
        identity_trust(id)?;
    }
    if has_identity(id) {
        note(format!(
            "'{id}' created; `minbar app --restart` signs MinBar.app with it"
        ));
        Ok(())
    } else if identity_imported(id) {
        identity_trust_help(id);
        Err(Exit(1))
    } else {
        note(format!("could not create '{id}' from the command line. In Keychain Access: Certificate Assistant ›"));
        note(format!("Create a Certificate…, name '{id}', Identity Type 'Self Signed Root', Certificate Type 'Code Signing'."));
        Err(Exit(1))
    }
}

// ---------------------------------------------------------------- launchd agents

fn xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

pub fn writable(p: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(c) = std::ffi::CString::new(p.as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY: a valid C string.
    unsafe { libc::access(c.as_ptr(), libc::W_OK) == 0 }
}

pub fn agent_plist(label: &str) -> PathBuf {
    ctx().agents.join(format!("{label}.plist"))
}

/// One agent's plist: KeepAlive, the daemon's PATH, a log per agent.
fn write_agent(label: &str, log: &str, argv: &[&str]) -> R {
    let plist = agent_plist(label);
    // A read-only plist is managed elsewhere (the Nix module installs them 0444).
    if plist.exists() && !writable(&plist) {
        note(format!(
            "{label} is managed elsewhere (read-only plist); leaving it"
        ));
        return Ok(());
    }
    io(
        std::fs::create_dir_all(&ctx().agents),
        ctx().agents.display(),
    )?;
    io(std::fs::create_dir_all(&ctx().logs), ctx().logs.display())?;
    let logf = xml(&ctx().logs.join(format!("{log}.log")).to_string_lossy());
    let mut text = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n<dict>\n  <key>Label</key><string>{label}</string>\n  <key>ProgramArguments</key>\n  <array>\n"
    );
    for a in argv {
        text.push_str(&format!("    <string>{}</string>\n", xml(a)));
    }
    text.push_str(&format!(
        "  </array>\n  <key>EnvironmentVariables</key>\n  <dict><key>PATH</key><string>{}</string></dict>\n  \
         <key>RunAtLoad</key><true/>\n  <key>KeepAlive</key><true/>\n  <key>ProcessType</key><string>Interactive</string>\n  \
         <key>StandardOutPath</key><string>{logf}</string>\n  <key>StandardErrorPath</key><string>{logf}</string>\n</dict>\n</plist>\n",
        xml(&agent_path())
    ));
    let tmp = plist.with_extension("plist.tmp");
    io(std::fs::write(&tmp, text), tmp.display())?;
    io(std::fs::rename(&tmp, &plist), plist.display())
}

/// The daemon's PATH: MinBar's helpers, then wherever the tools it calls by
/// name live (sketchybar, aerospace, blueutil, tailscale, jq), then the system.
pub fn agent_path() -> String {
    let mut dirs: Vec<String> = vec![ctx().libexec.to_string_lossy().into_owned()];
    let mut add = |d: String| {
        if !dirs.contains(&d) {
            dirs.push(d);
        }
    };
    for t in [
        "sketchybar",
        "aerospace",
        "blueutil",
        "tailscale",
        "jq",
        "python3",
    ] {
        let p = which(t).unwrap_or_else(|| PathBuf::from("/usr/bin/x"));
        add(p
            .parent()
            .map(|d| d.to_string_lossy().into_owned())
            .unwrap_or_default());
    }
    for d in [
        "/opt/homebrew/bin",
        "/usr/local/bin",
        "/usr/bin",
        "/bin",
        "/usr/sbin",
        "/sbin",
    ] {
        add(d.to_string());
    }
    dirs.join(":")
}

/// (Re)load one agent from its plist.
fn load_agent(label: &str) -> R {
    let gui = &ctx().gui;
    let _ = ok("launchctl", &["bootout", &format!("{gui}/{label}")]);
    let plist = agent_plist(label);
    run(
        "launchctl",
        &[
            std::ffi::OsStr::new("bootstrap"),
            gui.as_ref(),
            plist.as_os_str(),
        ],
    )
}

fn unload_agent(label: &str) {
    let plist = agent_plist(label);
    if plist.exists() && !writable(&plist) {
        note(format!("{label} is managed elsewhere; leaving it"));
        return;
    }
    let _ = ok("launchctl", &["bootout", &format!("{}/{label}", ctx().gui)]);
    let _ = std::fs::remove_file(plist);
}

/// Another SketchyBar (brew services, Nix, a hand-started one) would draw a
/// second bar on top of this one. A bar runs bare or with --config; the other
/// processes of that name are clients (`sketchybar --set …`), gone in an instant.
pub fn other_bars() -> Vec<i32> {
    let mine = daemon_pid();
    out("pgrep", &["-x", "sketchybar"])
        .lines()
        .filter_map(|l| l.trim().parse::<i32>().ok())
        .filter(|pid| Some(*pid) != mine)
        .filter(|pid| {
            let args = out("ps", &["-o", "args=", "-p", &pid.to_string()]);
            let args = args.trim_end_matches('\n');
            args.ends_with("sketchybar")
                || args.contains("sketchybar --config ")
                || args.contains("sketchybar -c ")
        })
        .collect()
}

pub fn pids_text(pids: &[i32]) -> String {
    pids.iter().map(|p| format!("{p} ")).collect()
}

/// `minbar agents [install|remove]`
pub fn do_agents(verb: &str) -> R {
    agents(verb, None)
}

/// The bar's agent and menubar-alpha's. The mic/camera watcher and the app
/// workspace rules run in the bar's daemon now: a shell install's agents for
/// them are removed. `hide`: setup's answer, over MINBAR_HIDE_NATIVE_BAR.
fn agents(verb: &str, hide: Option<bool>) -> R {
    let s = Settings::load();
    match if verb.is_empty() { "install" } else { verb } {
        "install" => {
            let others = other_bars();
            if !others.is_empty() {
                note(format!(
                    "another sketchybar is running (pid {}): stop it (brew services stop sketchybar) or two bars will draw",
                    pids_text(&others)
                ));
            }
            let exe = ctx().app.join("Contents/MacOS/sketchybar");
            write_agent(
                LABEL,
                "minbar",
                &[
                    &exe.to_string_lossy(),
                    "--config",
                    &ctx().rc.to_string_lossy(),
                ],
            )?;
            load_agent(LABEL)?;
            unload_agent(MICCAM);
            unload_agent(WORKSPACES);
            if hide.unwrap_or(s.hide_native_bar) {
                write_agent(
                    ALPHA,
                    "menubar-alpha",
                    &[&ctx().libexec.join("menubar-alpha").to_string_lossy()],
                )?;
                load_agent(ALPHA)?;
            } else {
                unload_agent(ALPHA);
            }
            Ok(())
        }
        "remove" => {
            for label in [LABEL, MICCAM, WORKSPACES, ALPHA] {
                unload_agent(label);
            }
            Ok(())
        }
        _ => die!("agents [install|remove]"),
    }
}

// ---------------------------------------------------------------- the Simple Icons font

pub fn do_font() -> R {
    let src = ctx().root.join("fonts/SimpleIcons.otf");
    let dst = ctx().home.join("Library/Fonts/SimpleIcons.otf");
    if !src.is_file() {
        die!("{} missing (make fonts)", src.display());
    }
    if let (Ok(a), Ok(b)) = (std::fs::read(&src), std::fs::read(&dst)) {
        if a == b {
            return Ok(());
        }
    }
    io(
        std::fs::create_dir_all(dst.parent().unwrap()),
        "~/Library/Fonts",
    )?;
    // A fresh file, not a copy over: a copy from a read-only store would stay
    // read-only and block the next update.
    let _ = std::fs::remove_file(&dst);
    io(std::fs::copy(&src, &dst), dst.display())?;
    io(
        std::fs::set_permissions(&dst, std::fs::Permissions::from_mode(0o644)),
        dst.display(),
    )?;
    note("installed the Simple Icons font");
    Ok(())
}

/// Fonts the theme names but MinBar does not ship (Homebrew casks).
pub fn fonts_missing() -> Vec<&'static str> {
    let dirs = [
        ctx().home.join("Library/Fonts"),
        PathBuf::from("/Library/Fonts"),
    ];
    let any = |prefix: &str| {
        dirs.iter().any(|d| {
            std::fs::read_dir(d)
                .map(|rd| {
                    rd.flatten().any(|e| {
                        e.file_name()
                            .to_string_lossy()
                            .to_lowercase()
                            .starts_with(prefix)
                    })
                })
                .unwrap_or(false)
        })
    };
    let mut missing = Vec::new();
    if !any("hacknerdfont") {
        missing.push("font-hack-nerd-font");
    }
    if !any("sf-pro") {
        missing.push("font-sf-pro");
    }
    missing
}

// ---------------------------------------------------------------- the Notification Center shortcut
//
// macOS's "Show Notification Center" (symbolic hotkey 163) ships unassigned.
// The bell types it; pressing the clock menu extra instead shows the panel for
// under half a second while the native bar is hidden. One entry is added with
// -dict-add, so every other shortcut stays.

/// The character of an ANSI letter key code, else 65535.
pub fn keycode_ascii(code: &str) -> u32 {
    const LETTERS: [&str; 18] = [
        "a", "s", "d", "f", "h", "g", "z", "x", "c", "v", "", "b", "q", "w", "e", "r", "y", "t",
    ];
    let Ok(c) = code.trim().parse::<i64>() else {
        return 65535;
    };
    if (0..=17).contains(&c) && !LETTERS[c as usize].is_empty() {
        return LETTERS[c as usize].as_bytes()[0] as u32;
    }
    let ch = match c {
        31 => 'o',
        32 => 'u',
        34 => 'i',
        35 => 'p',
        37 => 'l',
        38 => 'j',
        40 => 'k',
        45 => 'n',
        46 => 'm',
        _ => return 65535,
    };
    ch as u32
}

/// `minbar hotkey [set|remove]`
pub fn do_hotkey(verb: &str) -> R {
    let s = Settings::load();
    let m = &s.nc_mods;
    let entry = match if verb.is_empty() { "set" } else { verb } {
        "set" => {
            let mut flags = 0u32;
            for (name, bit) in [
                ("ctrl", 262144),
                ("alt", 524288),
                ("cmd", 1048576),
                ("shift", 131072),
            ] {
                if m.contains(name) {
                    flags += bit;
                }
            }
            format!(
                "<dict><key>enabled</key><true/><key>value</key><dict><key>parameters</key><array><integer>{}</integer><integer>{}</integer><integer>{flags}</integer></array><key>type</key><string>standard</string></dict></dict>",
                keycode_ascii(&s.nc_key),
                s.nc_key
            )
        }
        "remove" => "<dict><key>enabled</key><false/></dict>".to_string(),
        _ => die!("hotkey [set|remove]"),
    };
    run(
        "defaults",
        &[
            "write",
            "com.apple.symbolichotkeys",
            "AppleSymbolicHotKeys",
            "-dict-add",
            "163",
            &entry,
        ],
    )?;
    let _ = ok("/System/Library/PrivateFrameworks/SystemAdministration.framework/Resources/activateSettings", &["-u"]);
    Ok(())
}

// ---------------------------------------------------------------- the native macOS menu bar

/// Auto-hide on; menubar-alpha (agents) keeps it invisible.
fn do_native_hide(on: bool) -> R {
    run(
        "defaults",
        &[
            "write",
            "NSGlobalDomain",
            "_HIHideMenuBar",
            "-bool",
            if on { "true" } else { "false" },
        ],
    )
}

// ---------------------------------------------------------------- clawd's Claude Code hooks
//
// ~/.claude/settings.json is merged in place by mb_clawd::hooks: other keys
// and hooks are kept, clawd's own entries are replaced.

pub fn claude_settings() -> PathBuf {
    ctx().home.join(".claude/settings.json")
}

/// What each hook runs, plus " <state>", by a path that outlives upgrades:
/// libexec's clawd-hook, an executable of its own that links only what the
/// hook needs (Claude Code waits on it at every event, and `minbar` loads
/// every framework the bar uses), else this executable's `clawd-hook` verb.
pub fn hook_command() -> String {
    let lean = ctx().libexec.join("clawd-hook");
    if lean.is_file() {
        return common::shell_quote(&lean.to_string_lossy());
    }
    format!(
        "{} clawd-hook",
        common::shell_quote(&common::stable_minbar().to_string_lossy())
    )
}

/// `minbar hooks [install|remove|status]`
pub fn do_hooks(verb: &str) -> R {
    let file = claude_settings();
    let verb = if verb.is_empty() { "install" } else { verb };
    match verb {
        "install" | "remove" => {}
        "status" => {
            println!(
                "{}",
                if hooks_installed() {
                    "installed"
                } else {
                    "missing"
                }
            );
            return Ok(());
        }
        _ => die!("hooks [install|remove|status]"),
    }
    if verb == "remove" && !file.exists() {
        return Ok(());
    }
    if let Ok(text) = std::fs::read_to_string(&file) {
        if serde_json::from_str::<serde_json::Value>(&text).is_err() {
            die!("{} is not valid JSON; fix it first", file.display());
        }
    }
    let result = if verb == "install" {
        mb_clawd::hooks::install(&hook_command())
    } else {
        mb_clawd::hooks::remove()
    };
    match result {
        Ok(()) if verb == "install" => note(format!("clawd hooks installed in {}", file.display())),
        Ok(()) => note(format!("clawd hooks removed from {}", file.display())),
        Err(e) => die!("{}: {e}", file.display()),
    }
    Ok(())
}

pub fn hooks_installed() -> bool {
    claude_settings().is_file() && mb_clawd::hooks::installed()
}

// ---------------------------------------------------------------- the settings file

/// minbar.conf's settings with their defaults, commented out (bar/config.sh's
/// defaults, which mb-conf now holds).
const CONF_KEYS: &str = "\
# MINBAR_VARIANT=classic       # classic (big screens) | mini (laptops: stats as bars, slower polling)
# MINBAR_FONT_SIZE=13          # every text on the bar, in points, 10 to 16 (icons follow)
# MINBAR_SHOW_STATS=1          # CPU / RAM / DISK (/ NET) box
# MINBAR_SHOW_NETWORK=1        # NET in that box
# MINBAR_SHOW_WIFI_NAME=0      # SSID next to the Wi-Fi glyph
# MINBAR_WORKSPACES=auto       # auto: AeroSpace workspaces when `aerospace` is installed | off
# MINBAR_WORKSPACE_COUNT=      # empty: 5 on mini, 8 on classic
# MINBAR_CLAWD=on              # clawd, one pixel Claude Code mascot per session | off
# MINBAR_NC_KEY=45             # the bell types this Notification Center shortcut: N
# MINBAR_NC_MODS=ctrl,alt,cmd  #   with these modifiers (`minbar setup` assigns the same one)
# MINBAR_HIDE_NATIVE_BAR=1     # `minbar setup`: hide the macOS menu bar for good (menubar-alpha)
# MINBAR_APP_DIR=              # where MinBar.app goes; empty: /Applications, or ~/Applications when it is not writable
# MINBAR_SIGNING_IDENTITY=\"MinBar Code Signing\"  # certificate MinBar.app is signed with (`minbar identity create`)
";

fn write_conf() -> R {
    let file = &ctx().conf_file;
    if file.is_file() {
        return Ok(());
    }
    io(
        std::fs::create_dir_all(&ctx().conf_dir),
        ctx().conf_dir.display(),
    )?;
    let text = format!(
        "# MinBar settings: uncomment and change a line, then `minbar reload`.\n\
         # Every key, with its default and meaning:\n{CONF_KEYS}#\n\
         # clawd's look (the bar's defaults are in minbarrc; all keys: clawd/README.md), e.g.\n\
         # CLAWD_COLOR_WORK=ef7139\n"
    );
    io(std::fs::write(file, text), file.display())?;
    note(format!("wrote {}", file.display()));
    Ok(())
}

// ---------------------------------------------------------------- permissions

pub fn do_permissions() -> R {
    // A first attempt from the running bar makes macOS list MinBar in the panes
    // (and ask for Accessibility and Bluetooth), so there is a switch to turn on.
    if daemon_pid().is_some() {
        let _ = sbar::Bar::new().trigger("minbar_probe", &[]);
    }
    let app = ctx().app.display();
    println!(
        "MinBar needs three permissions, all for MinBar.app ({app}):\n  \
         Accessibility      the app menus on the left, the bell's click\n  \
         Full Disk Access   the bell's count (macOS's notification database)\n  \
         Bluetooth          the Bluetooth menu (macOS asks for it on its own, once)\n\
         System Settings opens on each: switch MinBar on. If it is not listed, drag\n\
         MinBar.app from the Finder window that opens into the list (or press +, then\n\
         ⇧⌘G and {app}). Then: minbar restart.\n\
         After the app is re-signed (a new certificate), switch it off and on again."
    );
    let _ = ok("open", &[std::ffi::OsStr::new("-R"), ctx().app.as_os_str()]);
    let _ = ok(
        "open",
        &["x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility"],
    );
    std::thread::sleep(Duration::from_secs(1));
    let _ = ok(
        "open",
        &["x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles"],
    );
    std::thread::sleep(Duration::from_secs(1));
    let _ = ok(
        "open",
        &["x-apple.systempreferences:com.apple.preference.security?Privacy_Bluetooth"],
    );
    Ok(())
}

// ---------------------------------------------------------------- setup / uninstall

/// `minbar setup [--yes] [--no-hooks] [--no-agents]`
pub fn do_setup(args: &[&str]) -> R {
    let (mut hooks, mut with_agents) = (true, true);
    for a in args {
        match *a {
            "-y" | "--yes" => prompt::assume_yes(),
            "--no-hooks" => hooks = false,
            "--no-agents" => with_agents = false,
            _ => die!("setup [--yes] [--no-hooks] [--no-agents]"),
        }
    }
    if !has("sketchybar") {
        die!("sketchybar is not installed (brew install felixkratz/formulae/sketchybar)");
    }
    if !common::is_executable(&ctx().libexec.join("menus")) {
        die!(
            "helpers missing in {} (make install)",
            ctx().libexec.display()
        );
    }
    write_conf()?;
    let s = Settings::load();
    // Fonts are Homebrew casks, which a formula cannot depend on: offer them here.
    let missing = fonts_missing();
    if !missing.is_empty() {
        let list = missing.join(" ");
        if has("brew")
            && confirm(&format!(
                "Install the fonts the bar draws with (brew install --cask {list})?"
            ))
        {
            let mut a = vec!["install", "--cask"];
            a.extend(&missing);
            if run("brew", &a).is_err() {
                note(format!("font install failed: brew install --cask {list}"));
            }
        } else {
            note(format!(
                "fonts the bar draws with are missing: brew install --cask {list}"
            ));
        }
    }
    do_font()?;
    do_app(&[])?;
    do_hotkey("set")?;
    let hide =
        s.hide_native_bar && confirm("Hide the macOS menu bar for good? (MINBAR_HIDE_NATIVE_BAR)");
    if hide {
        do_native_hide(true)?;
    }
    if with_agents {
        agents("install", Some(hide))?;
    }
    let clawd = s.raw_or("MINBAR_CLAWD", "");
    if (clawd == "1" || clawd == "on")
        && hooks
        && confirm("Install clawd's hooks in ~/.claude/settings.json (one sprite per Claude Code session)?")
    {
        do_hooks("install")?;
    }
    println!();
    do_permissions()?;
    println!();
    note("done. `minbar doctor` checks everything; `minbar` opens the menu.");
    Ok(())
}

/// `minbar uninstall [--yes]`
pub fn do_uninstall(args: &[&str]) -> R {
    if args.first() == Some(&"--yes") {
        prompt::assume_yes();
    }
    do_agents("remove")?;
    let _ = std::fs::remove_dir_all(&ctx().app);
    let _ = std::fs::remove_dir_all(&ctx().preview);
    do_hotkey("remove")?;
    do_native_hide(false)?;
    let _ = do_hooks("remove");
    let _ = std::fs::remove_file(ctx().home.join("Library/Fonts/SimpleIcons.otf"));
    if confirm(&format!(
        "Also delete your settings ({}) and state ({})?",
        ctx().conf_dir.display(),
        ctx().state.display()
    )) {
        let _ = std::fs::remove_dir_all(&ctx().conf_dir);
        let _ = std::fs::remove_dir_all(&ctx().state);
    }
    note("MinBar removed (the formula itself: brew uninstall minbar)");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keycodes_match_the_shell() {
        assert_eq!(keycode_ascii("45"), 'n' as u32);
        assert_eq!(keycode_ascii("0"), 'a' as u32);
        assert_eq!(keycode_ascii("10"), 65535);
        assert_eq!(keycode_ascii("17"), 't' as u32);
        assert_eq!(keycode_ascii("99"), 65535);
        assert_eq!(keycode_ascii("x"), 65535);
    }

    #[test]
    fn xml_escapes() {
        assert_eq!(xml("a&b<c>"), "a&amp;b&lt;c&gt;");
    }
}
