//! The system events SketchyBar generated for the items on its bar, produced
//! in-process for the native bar. Every source is SketchyBar's own (2.x:
//! workspace.m, display.c, volume.c, wifi.m, power.c, sketchybar.c), and so
//! are its duplicate suppression and the events it derived from others.
//!
//! | event (SketchyBar name) | source | sent when |
//! |---|---|---|
//! | `front_app_switched` | NSWorkspaceDidActivateApplicationNotification: the app's localizedName | every notification |
//! | `space_change` | NSWorkspaceActiveSpaceDidChangeNotification; SkyLight's space created / destroyed notifications (1327, 1328; macOS 13+) | every notification |
//! | `display_change` | NSWorkspaceActiveDisplayDidChangeNotification; CGDisplayRegisterReconfigurationCallback (a display added, removed, moved or reshaped) | every notification |
//! | `system_will_sleep` | NSWorkspaceWillSleepNotification | every notification |
//! | `system_woke` | NSWorkspaceDidWakeNotification; the distributed com.apple.screenIsUnlocked | every notification |
//! | `volume_change` | CoreAudio on the default output device: mute and volume scalar, main element and channel 1; plus the default output device itself | the value moved by more than 0.01, or the default device changed |
//! | `wifi_change` | SCDynamicStore keys matching `.*/Network/Global/IPv4`; the SSID from CoreWLAN | every notification |
//! | `power_source_change` | IOPSNotificationCreateRunLoopSource; IOPSGetProvidingPowerSourceType | the source flipped between AC and battery |
//!
//! Derived events, in SketchyBar's order (bar_manager.c):
//! - a display reconfiguration sends `display_change`, then `space_change`
//!   (bar_manager_display_changed); NSWorkspaceActiveDisplayDidChange sends
//!   `display_change` alone;
//! - a wake (either source) sends `display_change`, `space_change`,
//!   `system_woke`; when it ends a sleep (`system_will_sleep` came first) the
//!   same three again 0.5 s later, because "sometimes the system wake
//!   notification precedes the display layout changes".
//!
//! Not reproduced: brightness, media, space_windows and menu-bar-hiding
//! events (the bar does not use them), and SketchyBar's check of the active
//! display before every event, which only sends `display_change` when
//! "Displays have separate Spaces" is off and the mouse moved to another
//! display.
//!
//! Threading: [`start`] registers on the main thread and the handler only
//! runs there. NSWorkspace observers use the main operation queue, CoreAudio
//! listener blocks the main dispatch queue, and the IOPS and SCDynamicStore
//! sources the main run loop; the CoreGraphics and SkyLight callbacks hop to
//! the main queue if they ever arrive elsewhere. The run loop sources sit in
//! the common modes (SketchyBar: the default mode) so an open NSMenu does not
//! hold them back. Nothing polls: between events, nothing runs.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::ptr::{null, null_mut, NonNull};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering::Relaxed};
use std::time::Duration;

use block2::RcBlock;
use core_foundation_sys::array::{kCFTypeArrayCallBacks, CFArrayCreate, CFArrayRef};
use core_foundation_sys::base::{Boolean, CFAllocatorRef, CFIndex, CFTypeRef};
use core_foundation_sys::runloop::{
    kCFRunLoopCommonModes, CFRunLoopAddSource, CFRunLoopGetMain, CFRunLoopSourceRef,
};
use core_foundation_sys::string::CFStringRef;
use dispatch2::{DispatchQueue, DispatchTime};
use objc2::rc::{autoreleasepool, Retained};
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSRunningApplication, NSWorkspace, NSWorkspaceActiveSpaceDidChangeNotification,
    NSWorkspaceApplicationKey, NSWorkspaceDidActivateApplicationNotification,
    NSWorkspaceDidWakeNotification, NSWorkspaceWillSleepNotification,
};
use objc2_core_wlan::CWWiFiClient;
use objc2_foundation::{
    ns_string, NSDistributedNotificationCenter, NSNotification, NSNotificationCenter,
    NSNotificationName, NSOperationQueue,
};

use crate::audio::{self, PropertyAddress};
use crate::cf;
use crate::power;

/// One event, as SketchyBar delivered it to the items subscribed to it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SysEvent {
    /// `front_app_switched`: the newly active app's localizedName, "" when
    /// it has none (SketchyBar then left `$INFO` unset).
    FrontAppSwitched { name: String },
    /// `space_change`.
    SpaceChanged,
    /// `display_change`.
    DisplayChanged,
    /// `system_woke`.
    SystemWoke,
    /// `system_will_sleep`.
    SystemWillSleep,
    /// `volume_change`: the default output device's volume, 0-100, rounded;
    /// 0 while it is muted.
    VolumeChanged { percent: u32 },
    /// `wifi_change`: the SSID, "" when not associated or unknown (macOS
    /// hides it from a process without Location Services access).
    WifiChanged { ssid: String },
    /// `power_source_change`: "AC" or "BATTERY".
    PowerSourceChanged { source: String },
}

impl SysEvent {
    /// SketchyBar's name for the event (what an item `--subscribe`d to).
    pub fn name(&self) -> &'static str {
        match self {
            SysEvent::FrontAppSwitched { .. } => "front_app_switched",
            SysEvent::SpaceChanged => "space_change",
            SysEvent::DisplayChanged => "display_change",
            SysEvent::SystemWoke => "system_woke",
            SysEvent::SystemWillSleep => "system_will_sleep",
            SysEvent::VolumeChanged { .. } => "volume_change",
            SysEvent::WifiChanged { .. } => "wifi_change",
            SysEvent::PowerSourceChanged { .. } => "power_source_change",
        }
    }
}

/// Register every source and send each event to `on_event`, on the main
/// thread. Must be called on the main thread of a process whose main thread
/// runs the AppKit/CFRunLoop main loop (an NSApplication); events arrive
/// while that loop runs. Like SketchyBar, registering sends nothing: call
/// [`snapshot`] for the current values.
///
/// Calling it again replaces the handler; the sources are registered once,
/// for the life of the process.
///
/// # Panics
/// Off the main thread.
pub fn start(on_event: impl Fn(SysEvent) + 'static) {
    assert!(
        MainThreadMarker::new().is_some(),
        "mb_sys::watch::start must be called on the main thread"
    );
    HANDLER.with(|h| *h.borrow_mut() = Some(Rc::new(on_event)));
    if STARTED.replace(true) {
        return;
    }
    observe_workspace();
    observe_displays();
    observe_spaces();
    observe_volume();
    observe_wifi();
    observe_power();
}

/// The current value of the stateful events, in the order SketchyBar's
/// forced update (`sketchybar --update`) sent them: `wifi_change`,
/// `volume_change`, `power_source_change` (absent on UPS power),
/// `front_app_switched` (absent with no frontmost app). Like that update, it
/// resets the volume and power-source suppression, so the next change is
/// compared with these values. (`--update` also sent `space_change`, which
/// carries no value.)
///
/// Callable from any thread, before or after [`start`].
pub fn snapshot() -> Vec<SysEvent> {
    let mut events = vec![SysEvent::WifiChanged {
        ssid: current_ssid(),
    }];
    LAST_VOLUME.store(UNSENT, Relaxed);
    let volume = read_volume(audio::default_output().unwrap_or(0));
    if let Some(percent) = volume_step(&LAST_VOLUME, volume) {
        events.push(SysEvent::VolumeChanged { percent });
    }
    POWER_SOURCE.store(0, Relaxed);
    if let Some(source) = power_step(&POWER_SOURCE, power::providing_source().as_deref()) {
        events.push(SysEvent::PowerSourceChanged {
            source: source.into(),
        });
    }
    if let Some(name) = front_app() {
        events.push(SysEvent::FrontAppSwitched { name });
    }
    events
}

// ------------------------------------------------------------------ delivery

type Handler = Rc<dyn Fn(SysEvent)>;
type Observer = Retained<ProtocolObject<dyn NSObjectProtocol>>;

thread_local! {
    /// The handler. Only the main thread's copy is ever set or read.
    static HANDLER: RefCell<Option<Handler>> = const { RefCell::new(None) };
    static STARTED: Cell<bool> = const { Cell::new(false) };
    /// The notification observers, kept for the life of the process.
    static OBSERVERS: RefCell<Vec<Observer>> = const { RefCell::new(Vec::new()) };
}

/// Hand `event` to the handler on the main thread (from another thread,
/// through the main queue, which keeps the order).
fn emit(event: SysEvent) {
    if MainThreadMarker::new().is_some() {
        deliver(event);
    } else {
        DispatchQueue::main().exec_async(move || deliver(event));
    }
}

fn deliver(event: SysEvent) {
    // Cloned out of the cell first: the handler may call start() again, or
    // spin the run loop (a menu) and so receive more events.
    let handler = HANDLER.with(|h| h.borrow().clone());
    if let Some(handler) = handler {
        handler(event);
    }
}

// ----------------------------------------------- front app, spaces, sleep

fn observe_workspace() {
    let center = NSWorkspace::sharedWorkspace().notificationCenter();
    // SAFETY: AppKit's notification names, valid for the life of the process.
    let (activated, space, will_sleep, did_wake) = unsafe {
        (
            NSWorkspaceDidActivateApplicationNotification,
            NSWorkspaceActiveSpaceDidChangeNotification,
            NSWorkspaceWillSleepNotification,
            NSWorkspaceDidWakeNotification,
        )
    };
    observe(&center, activated, |note| {
        emit(SysEvent::FrontAppSwitched {
            name: activated_app(note),
        })
    });
    observe(&center, space, |_| emit(SysEvent::SpaceChanged));
    // Undocumented and without an AppKit constant: SketchyBar's string.
    observe(
        &center,
        ns_string!("NSWorkspaceActiveDisplayDidChangeNotification"),
        |_| emit(SysEvent::DisplayChanged),
    );
    observe(&center, will_sleep, |_| system_will_sleep());
    observe(&center, did_wake, |_| system_woke());
    let distributed = NSDistributedNotificationCenter::defaultCenter();
    observe(
        &distributed,
        ns_string!("com.apple.screenIsUnlocked"),
        |_| system_woke(),
    );
}

/// Run `on` on the main thread for every `name` posted to `center`.
fn observe(center: &NSNotificationCenter, name: &NSNotificationName, on: fn(&NSNotification)) {
    let block = RcBlock::new(move |note: NonNull<NSNotification>| {
        // SAFETY: the center passes a live notification for the call.
        let note = unsafe { note.as_ref() };
        autoreleasepool(|_| on(note));
    });
    let main = NSOperationQueue::mainQueue();
    // SAFETY: the block only captures a fn pointer and runs on the main
    // queue; the center copies it and holds it until the observer goes.
    let observer = unsafe {
        center.addObserverForName_object_queue_usingBlock(Some(name), None, Some(&main), &block)
    };
    OBSERVERS.with(|o| o.borrow_mut().push(observer));
}

/// workspace.m appSwitched: the localizedName of the userInfo's app.
fn activated_app(note: &NSNotification) -> String {
    let Some(info) = note.userInfo() else {
        return String::new();
    };
    // SAFETY: AppKit's key, valid for the life of the process.
    let key = unsafe { NSWorkspaceApplicationKey };
    info.objectForKey(key)
        .and_then(|app| app.downcast::<NSRunningApplication>().ok())
        .and_then(|app| app.localizedName())
        .map(|name| name.to_string())
        .unwrap_or_default()
}

/// workspace.m forced_front_app_event: the frontmost app's localizedName.
fn front_app() -> Option<String> {
    autoreleasepool(|_| {
        NSWorkspace::sharedWorkspace()
            .frontmostApplication()?
            .localizedName()
            .map(|name| name.to_string())
    })
}

/// bar_manager's `sleeps`: set by system_will_sleep, cleared by the wake
/// that follows it.
static ASLEEP: AtomicBool = AtomicBool::new(false);

fn system_will_sleep() {
    emit(SysEvent::SystemWillSleep);
    ASLEEP.store(true, Relaxed);
}

/// bar_manager_handle_system_woke.
fn system_woke() {
    if ASLEEP.swap(false, Relaxed) {
        let later = DispatchTime::try_from(Duration::from_millis(500)).unwrap_or(DispatchTime::NOW);
        let _ = DispatchQueue::main().after(later, system_woke);
    }
    displays_changed();
    emit(SysEvent::SystemWoke);
}

/// bar_manager_display_changed: `display_change`, then `space_change`.
fn displays_changed() {
    emit(SysEvent::DisplayChanged);
    emit(SysEvent::SpaceChanged);
}

// ------------------------------------------------------------------ displays

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGDisplayRegisterReconfigurationCallback(
        callback: unsafe extern "C" fn(display: u32, flags: u32, user_info: *mut c_void),
        user_info: *mut c_void,
    ) -> i32;
}

const DISPLAY_MOVED: u32 = 1 << 1;
const DISPLAY_ADDED: u32 = 1 << 4;
const DISPLAY_REMOVED: u32 = 1 << 5;
const DISPLAY_DESKTOP_SHAPE_CHANGED: u32 = 1 << 12;

fn observe_displays() {
    // SAFETY: a plain C callback without user data, registered for good.
    unsafe { CGDisplayRegisterReconfigurationCallback(display_reconfigured, null_mut()) };
}

/// display.c's handler: one display added, removed, moved or reshaped. The
/// call made before a reconfiguration (kCGDisplayBeginConfigurationFlag)
/// carries none of these.
fn reconfigured(flags: u32) -> bool {
    flags & (DISPLAY_ADDED | DISPLAY_REMOVED | DISPLAY_MOVED | DISPLAY_DESKTOP_SHAPE_CHANGED) != 0
}

extern "C" fn display_reconfigured(_display: u32, flags: u32, _user_info: *mut c_void) {
    if reconfigured(flags) {
        displays_changed();
    }
}

// -------------------------------------------------------------------- spaces

/// SkyLight notifications sketchybar.c turns into `space_change` (macOS
/// 13+). app_windows.c treats them as changes to the list of spaces: a space
/// created or destroyed.
const SPACE_NOTIFICATIONS: [u32; 2] = [1327, 1328];

type NotifyProc = unsafe extern "C" fn(event: u32, data: *mut c_void, len: usize, ctx: *mut c_void);
type RegisterNotifyProc = unsafe extern "C" fn(NotifyProc, u32, *mut c_void) -> i32;

fn observe_spaces() {
    if !objc2::available!(macos = 13.0) {
        return;
    }
    let Some(register) = register_notify_proc() else {
        return;
    };
    for event in SPACE_NOTIFICATIONS {
        // SAFETY: SLSRegisterNotifyProc(callback, event, context), with the
        // C signature SketchyBar declares; the callback lives for good.
        unsafe { register(space_list_changed, event, null_mut()) };
    }
}

extern "C" fn space_list_changed(_event: u32, _data: *mut c_void, _len: usize, _ctx: *mut c_void) {
    emit(SysEvent::SpaceChanged);
}

/// SkyLight is private: looked up at run time (as mb-native's sky.rs does),
/// so a macOS without it loses these two notifications, not the bar.
fn register_notify_proc() -> Option<RegisterNotifyProc> {
    let path = c"/System/Library/PrivateFrameworks/SkyLight.framework/SkyLight";
    // SAFETY: dlopen of a system framework; the handle is never closed.
    let handle = unsafe { libc::dlopen(path.as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL) };
    if handle.is_null() {
        return None;
    }
    // SAFETY: a live handle and a C string.
    let p = unsafe { libc::dlsym(handle, c"SLSRegisterNotifyProc".as_ptr()) };
    // SAFETY: a non-null result is that function, whose C signature is
    // CGError (void *callback, uint32_t event, void *context).
    (!p.is_null()).then(|| unsafe { std::mem::transmute::<*mut c_void, RegisterNotifyProc>(p) })
}

// -------------------------------------------------------------------- volume

type AudioListener = block2::DynBlock<dyn Fn(u32, *const c_void)>;

#[link(name = "CoreAudio", kind = "framework")]
extern "C" {
    fn AudioObjectAddPropertyListenerBlock(
        id: u32,
        address: *const PropertyAddress,
        queue: *mut c_void,
        block: &AudioListener,
    ) -> i32;
    fn AudioObjectRemovePropertyListenerBlock(
        id: u32,
        address: *const PropertyAddress,
        queue: *mut c_void,
        block: &AudioListener,
    ) -> i32;
}

/// volume.c's properties (output scope): mute and volume scalar, each on the
/// main element and on channel 1.
const VOLUME_PROPERTIES: [(u32, u32); 4] = [
    (audio::MUTE, audio::ELEMENT_MAIN),
    (audio::MUTE, 1),
    (audio::VOLUME_SCALAR, audio::ELEMENT_MAIN),
    (audio::VOLUME_SCALAR, 1),
];

/// volume.c's g_last_volume as f32 bits: the last volume sent, -1 for none.
static LAST_VOLUME: AtomicU32 = AtomicU32::new(UNSENT);
/// `(-1.0f32).to_bits()`.
const UNSENT: u32 = 0xBF80_0000;

thread_local! {
    /// The device listened to (volume.c's g_audio_id), 0 for none.
    static VOLUME_DEVICE: Cell<u32> = const { Cell::new(0) };
    /// One block on all four properties: removing a listener takes the block
    /// it was added with.
    static VOLUME_LISTENER: RcBlock<dyn Fn(u32, *const c_void)> =
        RcBlock::new(|_count: u32, _addresses: *const c_void| volume_changed());
}

fn main_queue() -> *mut c_void {
    DispatchQueue::main() as *const DispatchQueue as *mut c_void
}

fn observe_volume() {
    let device = audio::default_output().unwrap_or(0);
    VOLUME_DEVICE.set(device);
    listen_volume(device, true);
    let address = PropertyAddress {
        selector: audio::DEFAULT_OUTPUT,
        scope: audio::SCOPE_GLOBAL,
        element: audio::ELEMENT_MAIN,
    };
    let block = RcBlock::new(|_count: u32, _addresses: *const c_void| default_output_changed());
    // SAFETY: a valid address and the main queue, which lives forever;
    // CoreAudio keeps its own reference to the block.
    unsafe {
        AudioObjectAddPropertyListenerBlock(audio::SYSTEM_OBJECT, &address, main_queue(), &block)
    };
}

/// Add (or remove) the volume listeners on `device`. A property the device
/// lacks fails quietly, as in volume.c.
fn listen_volume(device: u32, add: bool) {
    if device == 0 {
        return;
    }
    VOLUME_LISTENER.with(|block| {
        for (selector, element) in VOLUME_PROPERTIES {
            let address = PropertyAddress {
                selector,
                scope: audio::SCOPE_OUTPUT,
                element,
            };
            // SAFETY: as in observe_volume; removal passes the block that
            // was added.
            unsafe {
                if add {
                    AudioObjectAddPropertyListenerBlock(device, &address, main_queue(), block);
                } else {
                    AudioObjectRemovePropertyListenerBlock(device, &address, main_queue(), block);
                }
            }
        }
    });
}

/// volume.c device_changed: move the listeners to the new default output
/// and send its volume whether it changed or not.
fn default_output_changed() {
    let device = audio::default_output().unwrap_or(0);
    let old = VOLUME_DEVICE.replace(device);
    listen_volume(old, false);
    listen_volume(device, true);
    LAST_VOLUME.store(UNSENT, Relaxed);
    volume_changed();
}

/// volume.c handler.
fn volume_changed() {
    let volume = read_volume(VOLUME_DEVICE.get());
    if let Some(percent) = volume_step(&LAST_VOLUME, volume) {
        emit(SysEvent::VolumeChanged { percent });
    }
}

/// `device`'s volume as volume.c computes it. A property the device lacks
/// reads 0, as the C's zeroed locals do.
fn read_volume(device: u32) -> f32 {
    let mute = |element| {
        audio::property::<u32>(device, audio::MUTE, audio::SCOPE_OUTPUT, element).unwrap_or(0) != 0
    };
    let volume = |element| {
        audio::property::<f32>(device, audio::VOLUME_SCALAR, audio::SCOPE_OUTPUT, element)
            .unwrap_or(0.0)
    };
    mixed_volume(
        mute(audio::ELEMENT_MAIN),
        mute(1),
        volume(audio::ELEMENT_MAIN),
        volume(1),
    )
}

/// Channel 1's volume when above 0 (0 if either mute is on), else the main
/// element's (0 if it is muted).
fn mixed_volume(muted_main: bool, muted_left: bool, volume_main: f32, volume_left: f32) -> f32 {
    if volume_left > 0.0 {
        if muted_left || muted_main {
            0.0
        } else {
            volume_left
        }
    } else if muted_main {
        0.0
    } else {
        volume_main
    }
}

/// The percent to send, if `volume` moved by more than 0.01 since the last
/// one sent (compared in double precision, as the C does).
fn volume_step(last: &AtomicU32, volume: f32) -> Option<u32> {
    let previous = f64::from(f32::from_bits(last.load(Relaxed)));
    let v = f64::from(volume);
    if v > previous + 1e-2 || v < previous - 1e-2 {
        last.store(volume.to_bits(), Relaxed);
        Some(percent(volume))
    } else {
        None
    }
}

/// bar_manager.c: `(int)(volume * 100. + 0.5)`.
fn percent(volume: f32) -> u32 {
    ((f64::from(volume) * 100.0 + 0.5) as u32).min(100)
}

// --------------------------------------------------------------------- Wi-Fi

type SCDynamicStoreRef = CFTypeRef;

#[repr(C)]
struct SCDynamicStoreContext {
    version: CFIndex,
    info: *mut c_void,
    retain: *const c_void,
    release: *const c_void,
    copy_description: *const c_void,
}

#[link(name = "SystemConfiguration", kind = "framework")]
extern "C" {
    fn SCDynamicStoreCreate(
        allocator: CFAllocatorRef,
        name: CFStringRef,
        callout: unsafe extern "C" fn(SCDynamicStoreRef, CFArrayRef, *mut c_void),
        context: *mut SCDynamicStoreContext,
    ) -> SCDynamicStoreRef;
    fn SCDynamicStoreSetNotificationKeys(
        store: SCDynamicStoreRef,
        keys: CFArrayRef,
        patterns: CFArrayRef,
    ) -> Boolean;
    fn SCDynamicStoreCreateRunLoopSource(
        allocator: CFAllocatorRef,
        store: SCDynamicStoreRef,
        order: CFIndex,
    ) -> CFRunLoopSourceRef;
}

/// wifi.m's pattern: the global IPv4 state (and setup), which changes when
/// Wi-Fi joins, leaves or roams, and with any other primary interface.
const IPV4_PATTERN: &str = ".*/Network/Global/IPv4";

fn observe_wifi() {
    let name = cf::cfstr("minbar");
    let pattern = cf::cfstr(IPV4_PATTERN);
    let values = [pattern.get()];
    let mut context = SCDynamicStoreContext {
        version: 0,
        info: null_mut(),
        retain: null(),
        release: null(),
        copy_description: null(),
    };
    // SAFETY: Create rule throughout. The store and its source stay alive for
    // the life of the process (never released, as in wifi.m); the pattern
    // array is released by Owned once the store has copied what it needs.
    unsafe {
        let store = SCDynamicStoreCreate(
            null(),
            name.get() as CFStringRef,
            wifi_changed,
            &mut context,
        );
        if store.is_null() {
            return;
        }
        let Some(patterns) =
            cf::Owned::new(
                CFArrayCreate(null(), values.as_ptr(), 1, &kCFTypeArrayCallBacks) as CFTypeRef,
            )
        else {
            return;
        };
        SCDynamicStoreSetNotificationKeys(store, null(), patterns.get() as CFArrayRef);
        let source = SCDynamicStoreCreateRunLoopSource(null(), store, 0);
        if !source.is_null() {
            CFRunLoopAddSource(CFRunLoopGetMain(), source, kCFRunLoopCommonModes);
        }
    }
}

extern "C" fn wifi_changed(_store: SCDynamicStoreRef, _keys: CFArrayRef, _info: *mut c_void) {
    emit(SysEvent::WifiChanged {
        ssid: current_ssid(),
    });
}

/// wifi.m update_ssid: the default Wi-Fi interface's ssidData, "" without
/// one (no Wi-Fi, not associated, or no Location Services access).
fn current_ssid() -> String {
    autoreleasepool(|_| {
        // SAFETY: CoreWLAN methods without preconditions; the objects are
        // retained for the closure.
        let data = unsafe {
            CWWiFiClient::sharedWiFiClient()
                .interface()
                .and_then(|i| i.ssidData())
        };
        data.map(|d| ssid_text(&d.to_vec())).unwrap_or_default()
    })
}

/// The SSID bytes as the C string wifi.m made of them: up to the first NUL.
fn ssid_text(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

// --------------------------------------------------------------------- power

/// power.c's g_power_source: 0 nothing sent yet, 1 AC, 2 battery.
static POWER_SOURCE: AtomicU8 = AtomicU8::new(0);

fn observe_power() {
    // SAFETY: Create rule; the source stays on the main run loop for good.
    unsafe {
        let source = power::IOPSNotificationCreateRunLoopSource(power_changed, null_mut());
        if !source.is_null() {
            CFRunLoopAddSource(CFRunLoopGetMain(), source, kCFRunLoopCommonModes);
        }
    }
}

extern "C" fn power_changed(_context: *mut c_void) {
    if let Some(source) = power_step(&POWER_SOURCE, power::providing_source().as_deref()) {
        emit(SysEvent::PowerSourceChanged {
            source: source.into(),
        });
    }
}

/// power.c power_handler: "AC" or "BATTERY" when the providing source is
/// not the one sent last. A UPS, or no answer, sends and changes nothing.
fn power_step(last: &AtomicU8, providing: Option<&str>) -> Option<&'static str> {
    let (code, name) = match providing? {
        "AC Power" => (1, "AC"),
        "Battery Power" => (2, "BATTERY"),
        _ => return None,
    };
    (last.swap(code, Relaxed) != code).then_some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsent_is_minus_one() {
        assert_eq!(f32::from_bits(UNSENT), -1.0);
    }

    #[test]
    fn volume_mixed_like_volume_c() {
        // Channel 1 wins when above 0; either mute zeroes it.
        assert_eq!(mixed_volume(false, false, 0.2, 0.5), 0.5);
        assert_eq!(mixed_volume(true, false, 0.2, 0.5), 0.0);
        assert_eq!(mixed_volume(false, true, 0.2, 0.5), 0.0);
        // No channel 1 (or at 0): the main element, and only its mute.
        assert_eq!(mixed_volume(false, false, 0.7, 0.0), 0.7);
        assert_eq!(mixed_volume(true, false, 0.7, 0.0), 0.0);
        assert_eq!(mixed_volume(false, true, 0.7, 0.0), 0.7);
    }

    #[test]
    fn volume_sent_only_when_it_moved() {
        let last = AtomicU32::new(UNSENT);
        assert_eq!(volume_step(&last, 0.0), Some(0), "the first value, even 0");
        assert_eq!(volume_step(&last, 0.005), None);
        assert_eq!(volume_step(&last, 0.5), Some(50));
        assert_eq!(volume_step(&last, 0.505), None);
        assert_eq!(volume_step(&last, 0.4375), Some(44));
        assert_eq!(volume_step(&last, 0.0), Some(0), "muted");
        assert_eq!(volume_step(&last, 0.0), None);
    }

    #[test]
    fn percent_rounds_half_up() {
        assert_eq!(percent(0.125), 13);
        assert_eq!(percent(0.0625), 6);
        assert_eq!(percent(1.0), 100);
        assert_eq!(percent(0.0), 0);
        assert_eq!(percent(-0.1), 0);
    }

    #[test]
    fn power_sent_only_when_it_flips() {
        let last = AtomicU8::new(0);
        assert_eq!(power_step(&last, Some("AC Power")), Some("AC"));
        assert_eq!(power_step(&last, Some("AC Power")), None);
        assert_eq!(power_step(&last, Some("UPS Power")), None);
        assert_eq!(power_step(&last, None), None);
        assert_eq!(power_step(&last, Some("AC Power")), None);
        assert_eq!(power_step(&last, Some("Battery Power")), Some("BATTERY"));
        assert_eq!(power_step(&last, Some("AC Power")), Some("AC"));
    }

    #[test]
    fn display_flags_like_display_c() {
        assert!(!reconfigured(1), "kCGDisplayBeginConfigurationFlag");
        assert!(!reconfigured(1 << 2), "set main alone");
        assert!(!reconfigured(1 << 3), "set mode alone");
        assert!(reconfigured(1 << 1));
        assert!(reconfigured(1 << 4));
        assert!(reconfigured(1 << 5));
        assert!(reconfigured((1 << 3) | (1 << 12)));
    }

    #[test]
    fn ssid_stops_at_nul() {
        assert_eq!(ssid_text(b"Home Net"), "Home Net");
        assert_eq!(ssid_text(b""), "");
        assert_eq!(ssid_text(b"ab\0cd"), "ab");
    }

    #[test]
    fn names_are_sketchybars() {
        let names: Vec<_> = [
            SysEvent::FrontAppSwitched { name: "x".into() },
            SysEvent::SpaceChanged,
            SysEvent::DisplayChanged,
            SysEvent::SystemWoke,
            SysEvent::SystemWillSleep,
            SysEvent::VolumeChanged { percent: 1 },
            SysEvent::WifiChanged { ssid: "".into() },
            SysEvent::PowerSourceChanged {
                source: "AC".into(),
            },
        ]
        .iter()
        .map(SysEvent::name)
        .collect();
        assert_eq!(
            names,
            [
                "front_app_switched",
                "space_change",
                "display_change",
                "system_woke",
                "system_will_sleep",
                "volume_change",
                "wifi_change",
                "power_source_change",
            ]
        );
    }

    #[test]
    fn snapshot_reads_the_stateful_events() {
        let events = snapshot();
        assert!(matches!(events[0], SysEvent::WifiChanged { .. }));
        let SysEvent::VolumeChanged { percent } = events[1] else {
            panic!("no volume in {events:?}");
        };
        assert!(percent <= 100);
        for e in &events[2..] {
            match e {
                SysEvent::PowerSourceChanged { source } => {
                    assert!(source == "AC" || source == "BATTERY")
                }
                SysEvent::FrontAppSwitched { .. } => {}
                other => panic!("unexpected {other:?}"),
            }
        }
    }
}
