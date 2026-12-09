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
    let has_tailscale = std::env::var("HAS_TAILSCALE").as_deref() == Ok("1");
    let env = mb_bar::Env {
        settings: &settings,
        theme: &theme,
        root: &root,
        helper: "HELPER",
        has_aerospace: std::env::var("HAS_AEROSPACE").as_deref() == Ok("1"),
        has_battery: std::env::var("HAS_BATTERY").as_deref() == Ok("1"),
        has_tailscale,
        tailscale_glyph: mb_conf::si_glyph(&root, "tailscale").unwrap_or_default(),
    };
    let (b, _) = mb_bar::build(&env, &mb_bar::Freqs::for_settings(&settings));
    println!("{}", serde_json::to_string(&b.args).unwrap());
}
