//! A VPN app's NetworkExtension configuration (Proton VPN's, for one), seen
//! and switched the way `scutil --nc` does: the same service System Settings
//! lists under VPN. Starting it connects to the app's last server, as the
//! app's own Connect would; the app need not be open.

use std::time::Duration;

/// The service id of the VPN whose provider is `provider` (the app's bundle
/// id, as `scutil --nc list` prints it: `[VPN:ch.protonvpn.mac]`).
pub fn service(provider: &str) -> Option<String> {
    let out = crate::cmd::output(
        "/usr/sbin/scutil",
        &["--nc", "list"],
        Duration::from_secs(5),
    )?;
    service_in(&String::from_utf8_lossy(&out), provider)
}

fn service_in(list: &str, provider: &str) -> Option<String> {
    let tag = format!("[VPN:{provider}]");
    list.lines()
        .filter(|l| l.trim_end().ends_with(&tag))
        .find_map(|l| l.split_whitespace().find(|w| is_uuid(w)))
        .map(str::to_string)
}

fn is_uuid(w: &str) -> bool {
    let parts: Vec<&str> = w.split('-').collect();
    parts.len() == 5
        && parts
            .iter()
            .zip([8, 4, 4, 4, 12])
            .all(|(p, n)| p.len() == n && p.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// `scutil --nc status`'s first line: Connected, Connecting, Disconnected,
/// Disconnecting…; None without such a VPN.
pub fn status(provider: &str) -> Option<String> {
    let id = service(provider)?;
    let out = crate::cmd::output(
        "/usr/sbin/scutil",
        &["--nc", "status", &id],
        Duration::from_secs(5),
    )?;
    String::from_utf8_lossy(&out)
        .lines()
        .next()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
}

/// Connected, or on its way there.
pub fn connected(provider: &str) -> Option<bool> {
    status(provider).map(|s| s == "Connected" || s == "Connecting")
}

/// `scutil --nc start` / `stop`. False without such a VPN.
pub fn set(provider: &str, on: bool) -> bool {
    let Some(id) = service(provider) else {
        return false;
    };
    let verb = if on { "start" } else { "stop" };
    crate::cmd::status("/usr/sbin/scutil", &["--nc", verb, &id]).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = "\
Available network connection services in the current set (*=enabled):
* (Disconnected)   41585ED3-3A3F-4AF1-B102-C0AAE02DD39B PPP --> USB JTAG/serial debug unit \"USB JTAG\"   [PPP:Modem]
* (Connected)      CB08B976-05F0-45EA-8C0F-A7BFEC1A1A92 VPN (ch.protonvpn.mac) \"ProtonVPN\"   [VPN:ch.protonvpn.mac]
";

    #[test]
    fn finds_the_provider_service() {
        assert_eq!(
            service_in(LIST, "ch.protonvpn.mac").as_deref(),
            Some("CB08B976-05F0-45EA-8C0F-A7BFEC1A1A92")
        );
        assert_eq!(service_in(LIST, "com.wireguard.macos"), None);
        assert_eq!(service_in("", "ch.protonvpn.mac"), None);
    }
}
