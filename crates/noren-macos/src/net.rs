//! Network state (NORE-300/301/302/305): interface addresses and flags (`getifaddrs`), 64-bit
//! byte counters (`NET_RT_IFLIST2`), the primary interface and router (SCDynamicStore, with
//! change notifications), and Wi-Fi details (CoreWLAN). Plain data out.

use std::collections::HashMap;
use std::ffi::{c_void, CStr};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::{Mutex, OnceLock};

use serde_json::{Map, Value};

use crate::cf::{self, CFTypeRef, Notifier, Owned};

/// One interface address.
#[derive(Debug, Clone, PartialEq)]
pub struct Addr {
    pub ip: IpAddr,
    pub netmask: Option<IpAddr>,
}

impl Addr {
    /// The prefix length of the netmask.
    pub fn prefix(&self) -> u32 {
        match self.netmask {
            Some(IpAddr::V4(m)) => u32::from(m).count_ones(),
            Some(IpAddr::V6(m)) => u128::from(m).count_ones(),
            None => 0,
        }
    }
}

/// An interface: flags and addresses.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Interface {
    pub name: String,
    pub up: bool,
    pub running: bool,
    pub addrs: Vec<Addr>,
}

fn sockaddr_ip(sa: *const libc::sockaddr) -> Option<IpAddr> {
    if sa.is_null() {
        return None;
    }
    // SAFETY: `sa` points to a sockaddr whose family says which struct it is.
    unsafe {
        match (*sa).sa_family as i32 {
            libc::AF_INET => {
                let sin = &*(sa as *const libc::sockaddr_in);
                Some(IpAddr::V4(Ipv4Addr::from(u32::from_be(
                    sin.sin_addr.s_addr,
                ))))
            }
            libc::AF_INET6 => {
                let sin6 = &*(sa as *const libc::sockaddr_in6);
                Some(IpAddr::V6(Ipv6Addr::from(sin6.sin6_addr.s6_addr)))
            }
            _ => None,
        }
    }
}

/// Every interface with its addresses, in system order.
pub fn interfaces() -> Vec<Interface> {
    let mut out: Vec<Interface> = vec![];
    let mut head: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: getifaddrs allocates a list we walk read-only and free.
    unsafe {
        if libc::getifaddrs(&mut head) != 0 {
            return out;
        }
        let mut cur = head;
        while !cur.is_null() {
            let ifa = &*cur;
            let name = CStr::from_ptr(ifa.ifa_name).to_string_lossy().into_owned();
            let idx = match out.iter().position(|i| i.name == name) {
                Some(i) => i,
                None => {
                    out.push(Interface {
                        name,
                        up: ifa.ifa_flags & libc::IFF_UP as u32 != 0,
                        running: ifa.ifa_flags & libc::IFF_RUNNING as u32 != 0,
                        addrs: vec![],
                    });
                    out.len() - 1
                }
            };
            if let Some(ip) = sockaddr_ip(ifa.ifa_addr) {
                out[idx].addrs.push(Addr {
                    ip,
                    netmask: sockaddr_ip(ifa.ifa_netmask),
                });
            }
            cur = ifa.ifa_next;
        }
        libc::freeifaddrs(head);
    }
    out
}

/// Bytes received and sent per interface since boot (64-bit counters).
pub fn counters() -> HashMap<String, (u64, u64)> {
    let mut mib = [libc::CTL_NET, libc::PF_ROUTE, 0, 0, libc::NET_RT_IFLIST2, 0];
    let mut len = 0usize;
    let mut out = HashMap::new();
    // SAFETY: the usual two-call sysctl: size, then a buffer of that size (with slack); each
    // message is read only within its own length.
    unsafe {
        if libc::sysctl(
            mib.as_mut_ptr(),
            6,
            std::ptr::null_mut(),
            &mut len,
            std::ptr::null_mut(),
            0,
        ) != 0
        {
            return out;
        }
        len += len / 8 + 512;
        let mut buf = vec![0u8; len];
        if libc::sysctl(
            mib.as_mut_ptr(),
            6,
            buf.as_mut_ptr().cast(),
            &mut len,
            std::ptr::null_mut(),
            0,
        ) != 0
        {
            return out;
        }
        let mut off = 0;
        while off + std::mem::size_of::<libc::if_msghdr>() <= len {
            let hdr = &*(buf.as_ptr().add(off) as *const libc::if_msghdr);
            let msglen = hdr.ifm_msglen as usize;
            if msglen == 0 {
                break;
            }
            if hdr.ifm_type as i32 == libc::RTM_IFINFO2
                && off + std::mem::size_of::<libc::if_msghdr2>() <= len
            {
                let m = std::ptr::read_unaligned(buf.as_ptr().add(off) as *const libc::if_msghdr2);
                let mut name = [0 as libc::c_char; libc::IF_NAMESIZE];
                if !libc::if_indextoname(m.ifm_index as u32, name.as_mut_ptr()).is_null() {
                    let n = CStr::from_ptr(name.as_ptr()).to_string_lossy().into_owned();
                    out.insert(n, (m.ifm_data.ifi_ibytes, m.ifm_data.ifi_obytes));
                }
            }
            off += msglen;
        }
    }
    out
}

// ---------- SCDynamicStore ----------

#[link(name = "SystemConfiguration", kind = "framework")]
extern "C" {
    fn SCDynamicStoreCreate(
        alloc: CFTypeRef,
        name: CFTypeRef,
        callout: Option<extern "C" fn(CFTypeRef, CFTypeRef, *mut c_void)>,
        ctx: *mut c_void,
    ) -> CFTypeRef;
    fn SCDynamicStoreCopyValue(store: CFTypeRef, key: CFTypeRef) -> CFTypeRef;
    fn SCDynamicStoreSetNotificationKeys(
        store: CFTypeRef,
        keys: CFTypeRef,
        patterns: CFTypeRef,
    ) -> u8;
    fn SCDynamicStoreCreateRunLoopSource(
        alloc: CFTypeRef,
        store: CFTypeRef,
        order: isize,
    ) -> CFTypeRef;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFArrayCreate(
        alloc: CFTypeRef,
        values: *const CFTypeRef,
        n: isize,
        cb: *const c_void,
    ) -> CFTypeRef;
    static kCFTypeArrayCallBacks: c_void;
}

struct Store(Owned);
// SAFETY: SCDynamicStore reads are thread-safe; the store is only read through the mutex.
unsafe impl Sync for Store {}

static STORE: Mutex<Option<Store>> = Mutex::new(None);

/// Values from the dynamic store, by key (`State:/Network/Global/IPv4` gives
/// `PrimaryInterface` and `Router`). Missing keys are left out.
pub fn store_values(keys: &[String]) -> Map<String, Value> {
    let mut guard = STORE.lock().unwrap_or_else(|e| e.into_inner());
    if guard.is_none() {
        let name = cf::string("noren");
        // SAFETY: a store without callout, kept for the process lifetime.
        let s =
            unsafe { SCDynamicStoreCreate(std::ptr::null(), name.0, None, std::ptr::null_mut()) };
        if s.is_null() {
            return Map::new();
        }
        *guard = Some(Store(Owned(s)));
    }
    let store = guard.as_ref().map_or(std::ptr::null(), |s| s.0 .0);
    let mut out = Map::new();
    for k in keys {
        let key = cf::string(k);
        // SAFETY: CopyValue returns an owned property list or null.
        let v = Owned(unsafe { SCDynamicStoreCopyValue(store, key.0) });
        if !v.0.is_null() {
            // SAFETY: a valid property list.
            out.insert(k.clone(), unsafe { cf::to_json(v.0) });
        }
    }
    out
}

static CHANGES: OnceLock<&'static Notifier> = OnceLock::new();
static STARTED: OnceLock<()> = OnceLock::new();

extern "C" fn store_changed(_store: CFTypeRef, _keys: CFTypeRef, _ctx: *mut c_void) {
    if let Some(n) = CHANGES.get() {
        n.notify();
    }
}

/// Runs the [`on_change`] callbacks now (e.g. once Location is granted and the SSID readable).
pub fn poke() {
    if let Some(n) = CHANGES.get() {
        n.notify();
    }
}

/// Calls `f` when the primary interface, an address, a link or Wi-Fi power changes.
pub fn on_change(f: impl Fn() + Send + Sync + 'static) -> cf::Subscription {
    let notifier = *CHANGES.get_or_init(|| Box::leak(Box::default()));
    let sub = notifier.subscribe(f);
    cf::run_loop_thread("noren-network", &STARTED, || {
        // SAFETY: the store and source live for the process; the pattern array is built from
        // CF strings kept alive until it's set.
        unsafe {
            let name = cf::string("noren-watch");
            let store = SCDynamicStoreCreate(
                std::ptr::null(),
                name.0,
                Some(store_changed),
                std::ptr::null_mut(),
            );
            if store.is_null() {
                return std::ptr::null();
            }
            let patterns: Vec<Owned> = [
                "State:/Network/Global/IPv[46]",
                "State:/Network/Interface/[^/]+/(Link|IPv4|IPv6|AirPort)",
            ]
            .iter()
            .map(|p| cf::string(p))
            .collect();
            let refs: Vec<CFTypeRef> = patterns.iter().map(|p| p.0).collect();
            let arr = Owned(CFArrayCreate(
                std::ptr::null(),
                refs.as_ptr(),
                refs.len() as isize,
                &kCFTypeArrayCallBacks,
            ));
            SCDynamicStoreSetNotificationKeys(store, std::ptr::null(), arr.0);
            SCDynamicStoreCreateRunLoopSource(std::ptr::null(), store, 0)
        }
    });
    sub
}

// ---------- CoreWLAN ----------

#[link(name = "CoreWLAN", kind = "framework")]
extern "C" {}

/// What CoreWLAN says about the Wi-Fi interface.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Wifi {
    pub ifname: String,
    pub power_on: bool,
    /// `None` without Location authorization (or when not associated).
    pub ssid: Option<String>,
    pub bssid: Option<String>,
    pub rssi: i64,
    pub noise: i64,
    /// Mbit/s.
    pub tx_rate: f64,
    pub channel: i64,
    /// MHz, from the channel number and band.
    pub frequency: f64,
}

/// The channel's center frequency in MHz (band: 1 = 2.4 GHz, 2 = 5 GHz, 3 = 6 GHz).
pub fn channel_mhz(channel: i64, band: i64) -> f64 {
    match (band, channel) {
        (1, 14) => 2484.0,
        (1, c) => 2407.0 + 5.0 * c as f64,
        (2, c) => 5000.0 + 5.0 * c as f64,
        (3, c) => 5950.0 + 5.0 * c as f64,
        _ => 0.0,
    }
}

pub fn wifi() -> Option<Wifi> {
    use objc2::msg_send;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject};
    use objc2_foundation::NSString;

    let cls = AnyClass::get(c"CWWiFiClient")?;
    // SAFETY: CoreWLAN's documented selectors and return types.
    unsafe {
        let client: Option<Retained<AnyObject>> = msg_send![cls, sharedWiFiClient];
        let iface: Option<Retained<AnyObject>> = msg_send![&*client?, interface];
        let iface = iface?;
        let s = |v: Option<Retained<NSString>>| v.map(|s| s.to_string()).filter(|s| !s.is_empty());
        let ifname: Option<Retained<NSString>> = msg_send![&*iface, interfaceName];
        let ssid: Option<Retained<NSString>> = msg_send![&*iface, ssid];
        let bssid: Option<Retained<NSString>> = msg_send![&*iface, bssid];
        let power_on: bool = msg_send![&*iface, powerOn];
        let rssi: isize = msg_send![&*iface, rssiValue];
        let noise: isize = msg_send![&*iface, noiseMeasurement];
        let tx_rate: f64 = msg_send![&*iface, transmitRate];
        let channel: Option<Retained<AnyObject>> = msg_send![&*iface, wlanChannel];
        let (number, band) = match channel {
            Some(c) => {
                let n: isize = msg_send![&*c, channelNumber];
                let b: isize = msg_send![&*c, channelBand];
                (n as i64, b as i64)
            }
            None => (0, 0),
        };
        Some(Wifi {
            ifname: s(ifname).unwrap_or_default(),
            power_on,
            ssid: s(ssid),
            bssid: s(bssid),
            rssi: rssi as i64,
            noise: noise as i64,
            tx_rate,
            channel: number,
            frequency: channel_mhz(number, band),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_network_state() {
        let ifs = interfaces();
        assert!(ifs
            .iter()
            .any(|i| i.name == "lo0" && i.addrs.iter().any(|a| a.ip.is_loopback())));
        let lo = ifs.iter().find(|i| i.name == "lo0").unwrap();
        assert_eq!(
            lo.addrs.iter().find(|a| a.ip.is_ipv4()).unwrap().prefix(),
            8
        );
        assert!(counters().contains_key("lo0"));
        let v = store_values(&["State:/Network/Global/IPv4".into()]);
        if let Some(g) = v.get("State:/Network/Global/IPv4") {
            assert!(g.get("PrimaryInterface").is_some());
        }
        let _ = wifi();
        assert_eq!(channel_mhz(6, 1), 2437.0);
        assert_eq!(channel_mhz(36, 2), 5180.0);
    }
}
