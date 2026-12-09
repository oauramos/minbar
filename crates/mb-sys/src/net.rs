//! Network state for network.sh, connection.sh and wifi.sh, read in-process:
//! the routing socket instead of `route get default`, NET_RT_IFLIST2 instead
//! of `netstat -ibn`, SystemConfiguration instead of `networksetup -list…`,
//! getifaddrs instead of `ipconfig getifaddr`, CoreWLAN instead of
//! `networksetup -getairportpower`. Turning things on or off still calls
//! networksetup: a click, not a poll, and its exact behaviour.

use std::ffi::{c_void, CStr, CString};
use std::io;
use std::sync::atomic::{AtomicI32, Ordering};

use core_foundation_sys::array::CFArrayRef;
use core_foundation_sys::base::{Boolean, CFAllocatorRef, CFTypeRef};
use core_foundation_sys::string::CFStringRef;

use crate::cf::{self, Owned};
use crate::cmd;

// ---------------------------------------------------------------- default route

/// `route get default`'s interface (en0, en5, utun4…).
///
/// The same request route(8) sends: RTM_GET for destination 0.0.0.0 with an
/// empty netmask (an exact lookup of the default route, so a VPN's 0/1 + 128/1
/// pair doesn't win the way a longest match of 0.0.0.0 would) and an empty
/// AF_LINK RTA_IFP, which makes the kernel name the interface in its answer.
pub fn default_interface() -> Option<String> {
    static SEQ: AtomicI32 = AtomicI32::new(1);
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    // SAFETY: plain socket call; the fd is owned by Fd below.
    let fd = Fd(unsafe { libc::socket(libc::PF_ROUTE, libc::SOCK_RAW, 0) });
    if fd.0 < 0 {
        return None;
    }
    let tv = libc::timeval {
        tv_sec: 1,
        tv_usec: 0,
    };
    // SAFETY: valid fd, option value is a local timeval of the stated size.
    unsafe {
        libc::setsockopt(
            fd.0,
            libc::SOL_SOCKET,
            libc::SO_RCVTIMEO,
            &tv as *const _ as *const c_void,
            std::mem::size_of::<libc::timeval>() as libc::socklen_t,
        );
    }
    // SAFETY: getpid has no preconditions.
    let pid = unsafe { libc::getpid() };
    let msg = route_get_default_msg(seq, pid);
    // SAFETY: msg is a complete routing message of msg.len() bytes.
    let n = unsafe { libc::write(fd.0, msg.as_ptr() as *const c_void, msg.len()) };
    if n < 0 {
        return None; // ESRCH: no default route
    }
    let mut buf = vec![0u8; 2048];
    loop {
        // SAFETY: buf is writable for its length.
        let n = unsafe { libc::read(fd.0, buf.as_mut_ptr() as *mut c_void, buf.len()) };
        if n <= 0 {
            return None; // timed out
        }
        let reply = &buf[..n as usize];
        if reply.len() < std::mem::size_of::<libc::rt_msghdr>() {
            continue;
        }
        // SAFETY: at least one header's worth of bytes; read unaligned.
        let hdr: libc::rt_msghdr =
            unsafe { std::ptr::read_unaligned(reply.as_ptr() as *const libc::rt_msghdr) };
        // The routing socket also carries every other routing change: only
        // our own answer counts.
        if hdr.rtm_type as libc::c_int != libc::RTM_GET || hdr.rtm_seq != seq || hdr.rtm_pid != pid
        {
            continue;
        }
        if hdr.rtm_errno != 0 {
            return None;
        }
        return ifp_name(reply, hdr.rtm_addrs).or_else(|| index_to_name(u32::from(hdr.rtm_index)));
    }
}

struct Fd(libc::c_int);

impl Drop for Fd {
    fn drop(&mut self) {
        if self.0 >= 0 {
            // SAFETY: we own this descriptor.
            unsafe { libc::close(self.0) };
        }
    }
}

/// Sockaddrs in routing messages are padded to 4 bytes; an empty one still
/// takes 4 (xnu's ROUNDUP32).
fn sa_round(len: usize) -> usize {
    if len == 0 {
        4
    } else {
        1 + ((len - 1) | 3)
    }
}

const SOCKADDR_DL_LEN: usize = 20;

fn route_get_default_msg(seq: i32, pid: libc::pid_t) -> Vec<u8> {
    let hdr_len = std::mem::size_of::<libc::rt_msghdr>();
    let sin_len = std::mem::size_of::<libc::sockaddr_in>();
    let total = hdr_len + sa_round(sin_len) + sa_round(0) + sa_round(SOCKADDR_DL_LEN);
    let mut msg = vec![0u8; total];
    // SAFETY: plain old data.
    let mut hdr: libc::rt_msghdr = unsafe { std::mem::zeroed() };
    hdr.rtm_msglen = total as u16;
    hdr.rtm_version = libc::RTM_VERSION as u8;
    hdr.rtm_type = libc::RTM_GET as u8;
    hdr.rtm_flags = libc::RTF_UP | libc::RTF_GATEWAY | libc::RTF_STATIC;
    hdr.rtm_addrs = libc::RTA_DST | libc::RTA_NETMASK | libc::RTA_IFP;
    hdr.rtm_pid = pid;
    hdr.rtm_seq = seq;
    // SAFETY: msg holds at least hdr_len bytes.
    unsafe { std::ptr::write_unaligned(msg.as_mut_ptr() as *mut libc::rt_msghdr, hdr) };
    let mut off = hdr_len;
    // RTA_DST: 0.0.0.0
    msg[off] = sin_len as u8;
    msg[off + 1] = libc::AF_INET as u8;
    off += sa_round(sin_len);
    // RTA_NETMASK: empty (sa_len 0), i.e. /0
    off += sa_round(0);
    // RTA_IFP: an empty sockaddr_dl asking for the interface
    msg[off] = SOCKADDR_DL_LEN as u8;
    msg[off + 1] = libc::AF_LINK as u8;
    msg
}

/// The interface name from the reply's RTA_IFP sockaddr_dl.
fn ifp_name(reply: &[u8], addrs: libc::c_int) -> Option<String> {
    let mut off = std::mem::size_of::<libc::rt_msghdr>();
    for i in 0..libc::RTAX_MAX {
        if addrs & (1 << i) == 0 {
            continue;
        }
        let len = *reply.get(off)? as usize;
        if i == libc::RTAX_IFP
            && reply.get(off + 1).map(|&f| f as libc::c_int) == Some(libc::AF_LINK)
        {
            // sockaddr_dl: len, family, index(2), type, nlen, alen, slen, data…
            let nlen = *reply.get(off + 5)? as usize;
            let name = reply.get(off + 8..off + 8 + nlen)?;
            return (!name.is_empty()).then(|| String::from_utf8_lossy(name).into_owned());
        }
        off += sa_round(len);
    }
    None
}

fn index_to_name(index: u32) -> Option<String> {
    if index == 0 {
        return None;
    }
    let mut buf = [0 as libc::c_char; libc::IF_NAMESIZE];
    // SAFETY: buf is IF_NAMESIZE bytes, as if_indextoname requires.
    let p = unsafe { libc::if_indextoname(index, buf.as_mut_ptr()) };
    // SAFETY: on success p points into buf, NUL-terminated.
    (!p.is_null()).then(|| unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned())
}

// ------------------------------------------------------------------ throughput

/// Cumulative (received, sent) bytes of `iface`, 64-bit, as netstat -ibn
/// prints them, so a 4 GB wrap never reads as a reset.
///
/// From the interface MIB (net.link.generic.ifdata.<index>.general), not
/// NET_RT_IFLIST2: since macOS keeps exact traffic counters from apps, the
/// routing sysctl hands a process without netstat's private entitlement
/// (com.apple.private.network.statistics) each counter modulo 2^32, while the
/// MIB still gives the full if_data64 netstat shows.
pub fn interface_bytes(iface: &str) -> Option<(u64, u64)> {
    let c = CString::new(iface).ok()?;
    // SAFETY: valid C string.
    let index = unsafe { libc::if_nametoindex(c.as_ptr()) };
    if index == 0 {
        return None;
    }
    let mut mib = [
        libc::CTL_NET,
        libc::PF_LINK,
        libc::NETLINK_GENERIC,
        libc::IFMIB_IFDATA,
        index as libc::c_int,
        libc::IFDATA_GENERAL,
    ];
    // SAFETY: plain old data the call fills.
    let mut d: libc::ifmibdata = unsafe { std::mem::zeroed() };
    let mut len = std::mem::size_of::<libc::ifmibdata>();
    // SAFETY: out-pointer and length describe a local ifmibdata.
    let rc = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            mib.len() as u32,
            &mut d as *mut libc::ifmibdata as *mut c_void,
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    if rc != 0 || len < std::mem::size_of::<libc::ifmibdata>() {
        return None;
    }
    // Copies: the struct is packed.
    let (rx, tx) = (d.ifmd_data.ifi_ibytes, d.ifmd_data.ifi_obytes);
    Some((rx, tx))
}

// ------------------------------------------------------------- hardware ports

type SCNetworkInterfaceRef = CFTypeRef;
type SCPreferencesRef = CFTypeRef;
type SCNetworkSetRef = CFTypeRef;
type SCNetworkServiceRef = CFTypeRef;

#[link(name = "SystemConfiguration", kind = "framework")]
extern "C" {
    fn SCNetworkInterfaceCopyAll() -> CFArrayRef;
    fn SCNetworkInterfaceGetBSDName(i: SCNetworkInterfaceRef) -> CFStringRef;
    fn SCNetworkInterfaceGetLocalizedDisplayName(i: SCNetworkInterfaceRef) -> CFStringRef;
    fn SCPreferencesCreate(
        alloc: CFAllocatorRef,
        name: CFStringRef,
        prefs_id: CFStringRef,
    ) -> SCPreferencesRef;
    fn SCNetworkSetCopyCurrent(prefs: SCPreferencesRef) -> SCNetworkSetRef;
    fn SCNetworkSetCopyServices(set: SCNetworkSetRef) -> CFArrayRef;
    fn SCNetworkSetGetServiceOrder(set: SCNetworkSetRef) -> CFArrayRef;
    fn SCNetworkServiceGetName(s: SCNetworkServiceRef) -> CFStringRef;
    fn SCNetworkServiceGetEnabled(s: SCNetworkServiceRef) -> Boolean;
    fn SCNetworkServiceGetInterface(s: SCNetworkServiceRef) -> SCNetworkInterfaceRef;
    fn SCNetworkServiceGetServiceID(s: SCNetworkServiceRef) -> CFStringRef;
    fn SCNetworkInterfaceGetInterface(i: SCNetworkInterfaceRef) -> SCNetworkInterfaceRef;
}

type HiddenFn = unsafe extern "C" fn(SCNetworkInterfaceRef) -> Boolean;

/// SystemConfiguration's private `_SCNetworkInterfaceIsHiddenConfiguration`:
/// networksetup and System Settings leave out the services it flags (the
/// "Ethernet Adapter (enN)" ones Apple preconfigures). Looked up at run
/// time; without it every service is listed.
fn hidden_configuration() -> Option<HiddenFn> {
    static F: std::sync::OnceLock<Option<HiddenFn>> = std::sync::OnceLock::new();
    *F.get_or_init(|| {
        let name = CString::new("_SCNetworkInterfaceIsHiddenConfiguration").unwrap();
        // SAFETY: dlsym on the process's loaded images (SystemConfiguration
        // is linked).
        let p = unsafe { libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr()) };
        // SAFETY: a non-null result is that function, whose C signature is
        // Boolean (SCNetworkInterfaceRef).
        (!p.is_null()).then(|| unsafe { std::mem::transmute::<*mut c_void, HiddenFn>(p) })
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HardwarePort {
    /// "Wi-Fi", "Ethernet", "Thunderbolt Bridge", "USB 10/100/1000 LAN"…
    pub name: String,
    /// "en0"… (empty for a port without a BSD device)
    pub device: String,
}

/// `networksetup -listallhardwareports`, in its order: every network-capable
/// interface SystemConfiguration knows, by display name and BSD device
/// (hidden ones included, as networksetup lists them).
///
/// The dearest read here: SystemConfiguration walks IOKit, 2-5 ms. Fine at
/// connection.sh's 5 s poll; a caller polling faster can keep the list and
/// refresh it on wifi_change / system_woke. [`wifi_interface`] and
/// [`wired_interfaces`] pay the same.
pub fn hardware_ports() -> Vec<HardwarePort> {
    // SAFETY: Copy rule, released by Owned.
    let Some(all) = Owned::new(unsafe { SCNetworkInterfaceCopyAll() } as CFTypeRef) else {
        return Vec::new();
    };
    cf::array_items(all.get() as CFArrayRef)
        .into_iter()
        .map(|i| HardwarePort {
            // SAFETY: i is an SCNetworkInterface from the array; Get rule.
            name: cf::string(unsafe { SCNetworkInterfaceGetLocalizedDisplayName(i) } as CFTypeRef)
                .unwrap_or_default(),
            // SAFETY: as above.
            device: cf::string(unsafe { SCNetworkInterfaceGetBSDName(i) } as CFTypeRef)
                .unwrap_or_default(),
        })
        .collect()
}

/// The Wi-Fi device (lib.sh wifi_iface: the first port whose name says Wi-Fi).
pub fn wifi_interface() -> Option<String> {
    wifi_interface_in(&hardware_ports())
}

fn wifi_interface_in(ports: &[HardwarePort]) -> Option<String> {
    ports
        .iter()
        .find(|p| p.name.contains("Wi-Fi"))
        .map(|p| p.device.clone())
        .filter(|d| !d.is_empty())
}

/// Every hardware port that is not Wi-Fi, a Thunderbolt port/bridge,
/// Bluetooth or a tethered iPhone/iPad (lib.sh wired_ifaces), so USB LAN
/// adapters count too.
pub fn wired_interfaces() -> Vec<String> {
    wired_in(&hardware_ports())
}

fn wired_in(ports: &[HardwarePort]) -> Vec<String> {
    const SKIP: [&str; 6] = [
        "Wi-Fi",
        "Thunderbolt",
        "Bridge",
        "Bluetooth",
        "iPhone",
        "iPad",
    ];
    ports
        .iter()
        .filter(|p| !SKIP.iter().any(|s| p.name.contains(s)) && !p.device.is_empty())
        .map(|p| p.device.clone())
        .collect()
}

// ------------------------------------------------------------------ addresses

/// `ipconfig getifaddr <iface>`: its IPv4 address, if it has one.
pub fn ipv4_address(iface: &str) -> Option<String> {
    let mut head: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: out-pointer; the list is freed below.
    if unsafe { libc::getifaddrs(&mut head) } != 0 {
        return None;
    }
    let mut found = None;
    let mut p = head;
    while !p.is_null() {
        // SAFETY: p walks the list getifaddrs returned, which is live until
        // freeifaddrs; ifa_name and ifa_addr point into it.
        let ifa = unsafe { &*p };
        // SAFETY: as above.
        let name = unsafe { CStr::from_ptr(ifa.ifa_name) };
        // SAFETY: as above; a non-null ifa_addr is at least a sockaddr.
        if name.to_bytes() == iface.as_bytes()
            && !ifa.ifa_addr.is_null()
            && unsafe { (*ifa.ifa_addr).sa_family } as libc::c_int == libc::AF_INET
        {
            // SAFETY: family AF_INET, so it is a sockaddr_in.
            let sin = unsafe { &*(ifa.ifa_addr as *const libc::sockaddr_in) };
            found = Some(std::net::Ipv4Addr::from(u32::from_be(sin.sin_addr.s_addr)).to_string());
            break;
        }
        p = ifa.ifa_next;
    }
    // SAFETY: head came from getifaddrs and is freed once.
    unsafe { libc::freeifaddrs(head) };
    found
}

// ----------------------------------------------------------------------- Wi-Fi

/// Is the Wi-Fi radio on (`networksetup -getairportpower`)? None for a device
/// that is not a Wi-Fi interface, as networksetup refuses it.
pub fn wifi_power(iface: &str) -> Option<bool> {
    use objc2_core_wlan::CWWiFiClient;
    use objc2_foundation::NSString;
    // CoreWLAN autoreleases internally; the daemon's threads live for weeks,
    // so every call drains its own pool.
    objc2::rc::autoreleasepool(|_| {
        // SAFETY: class methods without preconditions; the returned objects
        // are retained for the closure's duration.
        unsafe {
            let client = CWWiFiClient::sharedWiFiClient();
            let names = client.interfaceNames()?;
            if !names.iter().any(|n| n.to_string() == iface) {
                return None;
            }
            let i = client.interfaceWithName(Some(&NSString::from_str(iface)))?;
            Some(i.powerOn())
        }
    })
}

/// Turn the radio on or off (a click: networksetup, as wifi.sh did).
pub fn set_wifi_power(iface: &str, on: bool) -> io::Result<()> {
    cmd::status("networksetup", &set_wifi_power_args(iface, on))
}

fn set_wifi_power_args(iface: &str, on: bool) -> Vec<String> {
    vec!["-setairportpower".into(), iface.into(), on_off(on).into()]
}

fn on_off(on: bool) -> &'static str {
    if on {
        "on"
    } else {
        "off"
    }
}

/// The SSID as wifi.sh gets it (`ipconfig getsummary`, ` SSID : ` line),
/// None when absent or `<redacted>` (macOS hides it from a process without
/// Location access). Only called with MINBAR_SHOW_WIFI_NAME on, so it spawns.
pub fn wifi_ssid(iface: &str) -> Option<String> {
    let out = cmd::output(
        "ipconfig",
        &["getsummary", iface],
        std::time::Duration::from_secs(5),
    )?;
    parse_ssid(&String::from_utf8_lossy(&out))
}

/// awk -F' SSID : ' '/ SSID : / && $2 != "<redacted>" {print $2; exit}'
fn parse_ssid(summary: &str) -> Option<String> {
    summary.lines().find_map(|l| {
        let field = l.split(" SSID : ").nth(1)?;
        (field != "<redacted>").then(|| field.to_string())
    })
}

// ------------------------------------------------------------------- services

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Service {
    /// false when the service is disabled (`(*)` in the order list).
    pub enabled: bool,
    pub name: String,
    pub device: String,
}

/// `networksetup -listnetworkserviceorder`, parsed (connection.sh): the
/// current set's services in service order, then any the order omits,
/// without the hidden ones networksetup leaves out. A service layered on
/// another interface (PPP over a modem) reports that interface's device, as
/// networksetup does; a VPN has none. Reads the network preferences,
/// 4-15 ms: for a click or a menu, not a poll.
pub fn network_services() -> Vec<Service> {
    let name = cf::cfstr("minbar");
    // SAFETY: Create/Copy rule results are owned and released by Owned; the
    // Get rule arrays (service order) stay valid while `set` lives.
    unsafe {
        let Some(prefs) = Owned::new(SCPreferencesCreate(
            std::ptr::null(),
            name.get() as CFStringRef,
            std::ptr::null(),
        )) else {
            return Vec::new();
        };
        let Some(set) = Owned::new(SCNetworkSetCopyCurrent(prefs.get())) else {
            return Vec::new();
        };
        let Some(services) = Owned::new(SCNetworkSetCopyServices(set.get()) as CFTypeRef) else {
            return Vec::new();
        };
        let order: Vec<String> = cf::array_items(SCNetworkSetGetServiceOrder(set.get()))
            .into_iter()
            .filter_map(cf::string)
            .collect();
        let hidden = hidden_configuration();
        let mut all: Vec<(usize, Service)> = cf::array_items(services.get() as CFArrayRef)
            .into_iter()
            .enumerate()
            .filter_map(|(i, s)| {
                let iface = SCNetworkServiceGetInterface(s);
                if !iface.is_null() && hidden.is_some_and(|f| f(iface) != 0) {
                    return None;
                }
                let id =
                    cf::string(SCNetworkServiceGetServiceID(s) as CFTypeRef).unwrap_or_default();
                let rank = order
                    .iter()
                    .position(|o| *o == id)
                    .unwrap_or(order.len() + i);
                let svc = Service {
                    enabled: SCNetworkServiceGetEnabled(s) != 0,
                    name: cf::string(SCNetworkServiceGetName(s) as CFTypeRef).unwrap_or_default(),
                    device: service_device(iface),
                };
                Some((rank, svc))
            })
            .collect();
        all.sort_by_key(|(rank, _)| *rank);
        all.into_iter().map(|(_, s)| s).collect()
    }
}

/// The BSD device of a service's interface, else of the interface under it.
///
/// # Safety
/// `iface` is NULL or a live SCNetworkInterface.
unsafe fn service_device(iface: SCNetworkInterfaceRef) -> String {
    let mut i = iface;
    while !i.is_null() {
        if let Some(d) =
            cf::string(SCNetworkInterfaceGetBSDName(i) as CFTypeRef).filter(|d| !d.is_empty())
        {
            return d;
        }
        i = SCNetworkInterfaceGetInterface(i);
    }
    String::new()
}

/// `networksetup -setnetworkserviceenabled <name> on|off`.
pub fn set_service_enabled(name: &str, on: bool) -> io::Result<()> {
    cmd::status("networksetup", &set_service_args(name, on))
}

fn set_service_args(name: &str, on: bool) -> Vec<String> {
    vec![
        "-setnetworkserviceenabled".into(),
        name.into(),
        on_off(on).into(),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn port(name: &str, device: &str) -> HardwarePort {
        HardwarePort {
            name: name.into(),
            device: device.into(),
        }
    }

    #[test]
    fn wired_skips_like_lib_sh() {
        let ports = vec![
            port("Ethernet", "en0"),
            port("Ethernet Adapter (en5)", "en5"),
            port("Thunderbolt Bridge", "bridge0"),
            port("Wi-Fi", "en1"),
            port("Thunderbolt 1", "en2"),
            port("USB 10/100/1000 LAN", "en8"),
            port("iPhone USB", "en9"),
            port("Bluetooth PAN", "en10"),
            port("Ethernet", ""),
        ];
        assert_eq!(wired_in(&ports), ["en0", "en5", "en8"]);
        assert_eq!(wifi_interface_in(&ports).as_deref(), Some("en1"));
        assert_eq!(wifi_interface_in(&ports[..1]), None);
    }

    #[test]
    fn ssid_redacted_or_named() {
        assert_eq!(
            parse_ssid("<dictionary> {\n  SSID : <redacted>\n  BSSID : x\n}"),
            None
        );
        assert_eq!(
            parse_ssid("  BSSID : aa\n  SSID : Home Net\n"),
            Some("Home Net".into())
        );
        assert_eq!(parse_ssid("nothing"), None);
    }

    #[test]
    fn setter_args() {
        assert_eq!(
            set_wifi_power_args("en1", false),
            ["-setairportpower", "en1", "off"]
        );
        assert_eq!(
            set_service_args("USB 10/100/1000 LAN", true),
            ["-setnetworkserviceenabled", "USB 10/100/1000 LAN", "on"]
        );
    }

    #[test]
    fn route_message_layout() {
        let m = route_get_default_msg(7, 42);
        let hdr = std::mem::size_of::<libc::rt_msghdr>();
        assert_eq!(m.len(), hdr + 16 + 4 + 20);
        assert_eq!(u16::from_ne_bytes([m[0], m[1]]) as usize, m.len());
        assert_eq!(m[hdr + 1] as libc::c_int, libc::AF_INET);
        assert_eq!(m[hdr + 20 + 1] as libc::c_int, libc::AF_LINK);
        assert_eq!(sa_round(0), 4);
        assert_eq!(sa_round(16), 16);
        assert_eq!(sa_round(17), 20);
    }

    #[test]
    fn missing_devices_read_as_none() {
        assert_eq!(interface_bytes("nosuch9"), None);
        assert_eq!(ipv4_address("nosuch9"), None);
        assert_eq!(wifi_power("nosuch9"), None);
        assert!(interface_bytes("lo0").is_some());
        assert_eq!(ipv4_address("lo0").as_deref(), Some("127.0.0.1"));
    }
}
