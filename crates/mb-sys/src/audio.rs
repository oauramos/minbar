//! Output volume and mute (volume.sh: `osascript … get volume settings`),
//! from CoreAudio: the default output device's virtual main volume (what
//! osascript reports) and its mute flag. SketchyBar's volume_change reads
//! the per-channel scalar instead and zeroes it when muted: watch.rs does
//! that, with [`property`] and the constants here.
//! osascript cost about 60 ms a call and ran twice per render.

use std::ffi::c_void;

/// AudioObjectPropertyAddress.
#[repr(C)]
pub(crate) struct PropertyAddress {
    pub(crate) selector: u32,
    pub(crate) scope: u32,
    pub(crate) element: u32,
}

#[link(name = "CoreAudio", kind = "framework")]
extern "C" {
    fn AudioObjectGetPropertyData(
        id: u32,
        address: *const PropertyAddress,
        qualifier_size: u32,
        qualifier: *const c_void,
        data_size: *mut u32,
        data: *mut c_void,
    ) -> i32;
    fn AudioObjectSetPropertyData(
        id: u32,
        address: *const PropertyAddress,
        qualifier_size: u32,
        qualifier: *const c_void,
        data_size: u32,
        data: *const c_void,
    ) -> i32;
}

const fn fourcc(s: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*s)
}

/// kAudioObjectSystemObject
pub(crate) const SYSTEM_OBJECT: u32 = 1;
/// kAudioHardwarePropertyDefaultOutputDevice
pub(crate) const DEFAULT_OUTPUT: u32 = fourcc(b"dOut");
pub(crate) const SCOPE_GLOBAL: u32 = fourcc(b"glob");
pub(crate) const SCOPE_OUTPUT: u32 = fourcc(b"outp");
pub(crate) const ELEMENT_MAIN: u32 = 0;
/// kAudioHardwareServiceDeviceProperty_VirtualMainVolume
const VIRTUAL_MAIN_VOLUME: u32 = fourcc(b"vmvc");
/// kAudioDevicePropertyVolumeScalar, per element (channel).
pub(crate) const VOLUME_SCALAR: u32 = fourcc(b"volm");
pub(crate) const MUTE: u32 = fourcc(b"mute");

fn get<T: Copy + Default>(id: u32, selector: u32, scope: u32) -> Option<T> {
    property(id, selector, scope, ELEMENT_MAIN)
}

/// One property of one element (0 main, 1 the first channel…), None when the
/// object has no such property or its size is not a `T`'s.
pub(crate) fn property<T: Copy + Default>(
    id: u32,
    selector: u32,
    scope: u32,
    element: u32,
) -> Option<T> {
    let addr = PropertyAddress {
        selector,
        scope,
        element,
    };
    let mut v = T::default();
    let mut size = std::mem::size_of::<T>() as u32;
    // SAFETY: the out-buffer is a local T and size its size; CoreAudio writes
    // at most `size` bytes.
    let st = unsafe {
        AudioObjectGetPropertyData(
            id,
            &addr,
            0,
            std::ptr::null(),
            &mut size,
            &mut v as *mut T as *mut c_void,
        )
    };
    (st == 0 && size as usize == std::mem::size_of::<T>()).then_some(v)
}

fn set<T: Copy>(id: u32, selector: u32, scope: u32, v: T) -> bool {
    let addr = PropertyAddress {
        selector,
        scope,
        element: ELEMENT_MAIN,
    };
    // SAFETY: the in-buffer is a local T of the stated size.
    let st = unsafe {
        AudioObjectSetPropertyData(
            id,
            &addr,
            0,
            std::ptr::null(),
            std::mem::size_of::<T>() as u32,
            &v as *const T as *const c_void,
        )
    };
    st == 0
}

/// The default output device, None when there is none.
pub(crate) fn default_output() -> Option<u32> {
    get::<u32>(SYSTEM_OBJECT, DEFAULT_OUTPUT, SCOPE_GLOBAL).filter(|&d| d != 0)
}

/// Default output device volume, 0-100 (`output volume of (get volume
/// settings)`), None for a device without a volume (osascript's `missing
/// value`: HDMI and some USB outputs).
pub fn output_volume() -> Option<u32> {
    let v = get::<f32>(default_output()?, VIRTUAL_MAIN_VOLUME, SCOPE_OUTPUT)?;
    Some(scale(v))
}

fn scale(v: f32) -> u32 {
    (v.clamp(0.0, 1.0) * 100.0).round() as u32
}

pub fn output_muted() -> Option<bool> {
    get::<u32>(default_output()?, MUTE, SCOPE_OUTPUT).map(|m| m != 0)
}

/// Clamped to 0-100. False when the device has no settable volume.
pub fn set_output_volume(v: u32) -> bool {
    let Some(dev) = default_output() else {
        return false;
    };
    set(
        dev,
        VIRTUAL_MAIN_VOLUME,
        SCOPE_OUTPUT,
        v.min(100) as f32 / 100.0,
    )
}

pub fn set_output_muted(muted: bool) -> bool {
    let Some(dev) = default_output() else {
        return false;
    };
    set(dev, MUTE, SCOPE_OUTPUT, muted as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constants_and_scale() {
        assert_eq!(DEFAULT_OUTPUT, 0x644f_7574);
        assert_eq!(scale(0.375), 38);
        assert_eq!(scale(1.2), 100);
        assert_eq!(scale(-0.1), 0);
    }
}
