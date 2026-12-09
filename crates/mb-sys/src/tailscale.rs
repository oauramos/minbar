//! Tailscale (tailscale.sh, and the CLI's ts_state). The CLI is the only
//! public way to ask, so this spawns it; the bar polls it every 30 s.

use std::time::Duration;

/// `BackendState` of `tailscale status --json --peers=false` (Running,
/// Stopped, NeedsLogin…), None when the CLI is missing, fails or hangs.
pub fn backend_state() -> Option<String> {
    let out = crate::cmd::output(
        "tailscale",
        &["status", "--json", "--peers=false"],
        Duration::from_secs(5),
    )?;
    parse_state(&out)
}

fn parse_state(json: &[u8]) -> Option<String> {
    let v: serde_json::Value = serde_json::from_slice(json).ok()?;
    v.get("BackendState")?
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// `BackendState` is Running (`tailscale status --json --peers=false`).
/// Spawns the CLI: there is no other public way to ask.
pub fn running() -> Option<bool> {
    backend_state().map(|s| s == "Running")
}

/// `tailscale up` / `tailscale down`.
pub fn set(on: bool) -> bool {
    crate::cmd::status("tailscale", &[if on { "up" } else { "down" }]).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses() {
        assert_eq!(
            parse_state(br#"{"Version":"1.2","BackendState":"Running","Self":{}}"#).as_deref(),
            Some("Running")
        );
        assert_eq!(parse_state(br#"{"BackendState":""}"#), None);
        assert_eq!(parse_state(b"not json"), None);
    }
}
