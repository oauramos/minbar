//! Print the rc's batch as JSON tokens (for comparing with the shell rc).
//! Probes the machine the way the rc does; clawd is left out (MINBAR_CLAWD
//! from the settings is ignored) unless DUMP_CLAWD=1.
fn main() {
    let mut settings = mb_conf::Settings::load();
    if std::env::var("DUMP_CLAWD").as_deref() != Ok("1") {
        settings.clawd = false;
    }
    let theme = mb_conf::Theme::new(settings.font_size);
    let root = mb_conf::minbar_root();
    let env = mb_bar::Env {
        settings: &settings,
        theme: &theme,
        root: &root,
        helper: "HELPER",
        has_aerospace: std::env::var("HAS_AEROSPACE").as_deref() == Ok("1"),
        has_battery: std::env::var("HAS_BATTERY").as_deref() == Ok("1"),
        // The optional icons as HAS_<NAME>=1 says (HAS_TAILSCALE…).
        tray: mb_bar::tray_icons(&settings, &root, |c| {
            c.slug().is_none()
                || std::env::var(format!("HAS_{}", c.name().to_uppercase())).as_deref() == Ok("1")
        }),
    };
    let (b, _) = mb_bar::build(&env, &mb_bar::Freqs::for_settings(&settings));
    println!("{}", serde_json::to_string(&b.args).unwrap());
}
