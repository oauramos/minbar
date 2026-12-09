//! The battery (battery.sh and the rc's laptop check: `pmset -g batt`), from
//! IOKit's power-source API, which is what pmset prints.

use std::ffi::c_void;

use core_foundation_sys::array::CFArrayRef;
use core_foundation_sys::base::CFTypeRef;
use core_foundation_sys::dictionary::CFDictionaryRef;
use core_foundation_sys::runloop::CFRunLoopSourceRef;
use core_foundation_sys::string::CFStringRef;

use crate::cf::{self, Owned};

#[link(name = "IOKit", kind = "framework")]
extern "C" {
    fn IOPSCopyPowerSourcesInfo() -> CFTypeRef;
    fn IOPSCopyPowerSourcesList(blob: CFTypeRef) -> CFArrayRef;
    fn IOPSGetPowerSourceDescription(blob: CFTypeRef, ps: CFTypeRef) -> CFDictionaryRef;
    fn IOPSGetProvidingPowerSourceType(blob: CFTypeRef) -> CFStringRef;
    /// A run loop source that calls `callback` on any power-source change
    /// (Create rule).
    pub(crate) fn IOPSNotificationCreateRunLoopSource(
        callback: unsafe extern "C" fn(context: *mut c_void),
        context: *mut c_void,
    ) -> CFRunLoopSourceRef;
}

/// IOPSGetProvidingPowerSourceType: "AC Power", "Battery Power" or "UPS
/// Power" (kIOPM…PowerKey), None when IOKit gives no answer.
pub(crate) fn providing_source() -> Option<String> {
    // SAFETY: Copy rule, owned by `blob`; the type is Get rule, valid while
    // `blob` lives, and copied out before it is released.
    unsafe {
        let blob = Owned::new(IOPSCopyPowerSourcesInfo())?;
        cf::string(IOPSGetProvidingPowerSourceType(blob.get()) as CFTypeRef)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Battery {
    pub percent: u32,
    /// On AC power (battery.sh greps 'AC Power', pmset's "Now drawing from
    /// 'AC Power'"): charging or full.
    pub on_ac: bool,
}

/// The internal battery, None on a desktop (`pmset -g batt` lists no
/// InternalBattery). A UPS is not a battery here: battery.sh took the first
/// percentage pmset printed, which on a laptop is the internal one.
pub fn battery() -> Option<Battery> {
    // SAFETY: Copy rule, owned by `blob`; the list is Copy rule too; the
    // descriptions are Get rule, valid while `blob` lives.
    unsafe {
        let blob = Owned::new(IOPSCopyPowerSourcesInfo())?;
        let list = Owned::new(IOPSCopyPowerSourcesList(blob.get()) as CFTypeRef)?;
        let on_ac = cf::string(IOPSGetProvidingPowerSourceType(blob.get()) as CFTypeRef).as_deref()
            == Some("AC Power");
        cf::array_items(list.get() as CFArrayRef)
            .into_iter()
            .find_map(|ps| {
                let desc = IOPSGetPowerSourceDescription(blob.get(), ps);
                if cf::string(cf::dict_get(desc, "Type")).as_deref() != Some("InternalBattery") {
                    return None;
                }
                let cur = cf::number(cf::dict_get(desc, "Current Capacity"))?;
                let max = cf::number(cf::dict_get(desc, "Max Capacity")).unwrap_or(100);
                Some(Battery {
                    percent: percent(cur, max),
                    on_ac,
                })
            })
    }
}

/// Current Capacity is already a percentage (Max Capacity 100) on every Mac
/// since 2016; scale anyway when a source reports raw capacity.
fn percent(cur: i64, max: i64) -> u32 {
    if max <= 0 {
        return cur.clamp(0, 100) as u32;
    }
    ((cur * 100 + max / 2) / max).clamp(0, 100) as u32
}

/// The rc's `pmset -g batt | grep -q InternalBattery`.
pub fn has_internal_battery() -> bool {
    // SAFETY: as in battery().
    unsafe {
        let Some(blob) = Owned::new(IOPSCopyPowerSourcesInfo()) else {
            return false;
        };
        let Some(list) = Owned::new(IOPSCopyPowerSourcesList(blob.get()) as CFTypeRef) else {
            return false;
        };
        cf::array_items(list.get() as CFArrayRef)
            .into_iter()
            .any(|ps| {
                let desc = IOPSGetPowerSourceDescription(blob.get(), ps);
                cf::string(cf::dict_get(desc, "Type")).as_deref() == Some("InternalBattery")
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scales() {
        assert_eq!(percent(87, 100), 87);
        assert_eq!(percent(4000, 5000), 80);
        assert_eq!(percent(120, 100), 100);
        assert_eq!(percent(50, 0), 50);
    }

    #[test]
    fn agrees_with_itself() {
        assert_eq!(battery().is_some(), has_internal_battery());
    }
}
