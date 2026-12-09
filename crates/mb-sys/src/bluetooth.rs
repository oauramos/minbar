//! Bluetooth power (bluetooth.sh: `blueutil -p`), through the same
//! IOBluetooth calls blueutil makes.
//!
//! TCC guards them. A process whose responsible app declares
//! NSBluetoothAlwaysUsageDescription (MinBar.app does, and the daemon is its
//! descendant) gets a prompt or a refusal; one whose app doesn't (a terminal
//! running the CLI may not) is killed on the spot. So [`power`] reads only
//! with the grant already given, checked first through CoreBluetooth, which
//! asks TCC without prompting; [`set_power`] also goes ahead while the answer
//! is still undetermined, which is how macOS gets to ask (a click on On/Off).

use std::time::{Duration, Instant};

use objc2_core_bluetooth::{CBManager, CBManagerAuthorization};

#[link(name = "IOBluetooth", kind = "framework")]
extern "C" {
    fn IOBluetoothPreferenceGetControllerPowerState() -> libc::c_int;
    fn IOBluetoothPreferenceSetControllerPowerState(state: libc::c_int);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Authorization {
    NotDetermined,
    Restricted,
    Denied,
    Allowed,
}

/// This process's Bluetooth grant, without prompting.
pub fn authorization() -> Authorization {
    // SAFETY: a class property read; no preconditions.
    let a = objc2::rc::autoreleasepool(|_| unsafe { CBManager::authorization_class() });
    match a {
        CBManagerAuthorization::AllowedAlways => Authorization::Allowed,
        CBManagerAuthorization::Denied => Authorization::Denied,
        CBManagerAuthorization::Restricted => Authorization::Restricted,
        _ => Authorization::NotDetermined,
    }
}

/// Controller power (`blueutil -p`), None when it can't be read: no
/// Bluetooth grant for this process (yet), or no controller. bluetooth.sh
/// then asked system_profiler: [`power_from_system_profiler`].
pub fn power() -> Option<bool> {
    if authorization() != Authorization::Allowed {
        return None;
    }
    // SAFETY: no arguments; allowed by TCC, checked above.
    match unsafe { IOBluetoothPreferenceGetControllerPowerState() } {
        1 => Some(true),
        0 => Some(false),
        _ => None,
    }
}

/// Turn the controller on or off and wait (up to 5 s, as blueutil waits for
/// the change) until it reports that state; false when it never did or the
/// grant is refused (bluetooth.sh then opens the Privacy pane). Blocks: call
/// it off the daemon's event loop.
pub fn set_power(on: bool) -> bool {
    if matches!(
        authorization(),
        Authorization::Denied | Authorization::Restricted
    ) {
        return false;
    }
    let want = on as libc::c_int;
    // SAFETY: an int argument; TCC either allows it or prompts (refusals
    // were handled above).
    unsafe { IOBluetoothPreferenceSetControllerPowerState(want) };
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        // SAFETY: as in power().
        if unsafe { IOBluetoothPreferenceGetControllerPowerState() } == want {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// bluetooth.sh's fallback without a grant: `system_profiler
/// SPBluetoothDataType`, its first `State:` line. Spawns and takes about a
/// second: for a process [`power`] can't answer.
pub fn power_from_system_profiler() -> Option<bool> {
    let out = crate::cmd::output(
        "system_profiler",
        &["SPBluetoothDataType"],
        Duration::from_secs(10),
    )?;
    parse_state(&String::from_utf8_lossy(&out))
}

fn parse_state(text: &str) -> Option<bool> {
    text.lines()
        .find_map(|l| l.split_once("State: ").map(|(_, v)| v.trim() == "On"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_profiler() {
        assert_eq!(
            parse_state("Bluetooth Controller:\n      State: On\n"),
            Some(true)
        );
        assert_eq!(
            parse_state("      State: Off\n      State: On\n"),
            Some(false)
        );
        assert_eq!(parse_state("nothing"), None);
    }
}
