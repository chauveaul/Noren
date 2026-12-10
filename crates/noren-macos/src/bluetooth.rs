//! Bluetooth (NORE-328/329): the controller, paired devices, and peripheral batteries.
//!
//! - IOBluetooth (public) gives the controller's power, address and name, and the paired
//!   devices. It's behind the Bluetooth privacy permission, and macOS kills a process that
//!   touches it without `NSBluetoothAlwaysUsageDescription` in its Info.plist. So it's only
//!   read when the running bundle declares it ([`permitted`]): inside `Noren.app`, never from
//!   a bare `noren` binary.
//! - AirPods-style battery levels come from IOBluetoothDevice's battery properties
//!   (`batteryPercentSingle`, `…Combined`, `…Left`/`…Right`/`…Case`), probed with
//!   `respondsToSelector:` since they're undocumented.
//! - Magic Keyboard / Mouse / Trackpad batteries come from the IORegistry
//!   (`AppleDeviceManagementHIDEventService`'s `BatteryPercent`), which needs no permission.

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Sel};
use objc2::{msg_send, sel};
use objc2_foundation::{NSArray, NSBundle, NSNumber, NSString};

use crate::cf::{self, CFTypeRef, Owned};

#[link(name = "IOBluetooth", kind = "framework")]
extern "C" {}

/// The controller.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Controller {
    pub powered: bool,
    /// `aa:bb:cc:dd:ee:ff`.
    pub address: String,
    /// The computer's Bluetooth name.
    pub alias: String,
}

/// A paired (or, for IORegistry-only peripherals, connected) device.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Device {
    pub alias: String,
    /// `aa:bb:cc:dd:ee:ff`, lower case.
    pub address: String,
    pub connected: bool,
    /// 0…100.
    pub battery: Option<u8>,
    /// The other half's battery (AirPods' right bud, split keyboards).
    pub battery_peripheral: Option<u8>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Snapshot {
    /// `None`: no controller (or IOBluetooth not permitted; see [`permitted`]).
    pub controller: Option<Controller>,
    pub devices: Vec<Device>,
}

/// Whether this process may use IOBluetooth: its bundle declares Bluetooth use.
pub fn permitted() -> bool {
    let key = NSString::from_str("NSBluetoothAlwaysUsageDescription");
    NSBundle::mainBundle()
        .objectForInfoDictionaryKey(&key)
        .is_some()
}

/// `aa-bb-…` / `AA:BB:…` → `aa:bb:…`.
pub fn normalize_address(a: &str) -> String {
    a.trim().to_ascii_lowercase().replace('-', ":")
}

fn string(obj: &AnyObject, selector: Sel) -> String {
    // SAFETY: callers pass selectors that return NSString (or nil) on this object.
    let s: Option<Retained<NSString>> = unsafe { msg_send![obj, performSelector: selector] };
    s.map(|s| s.to_string()).unwrap_or_default()
}

fn responds(obj: &AnyObject, selector: Sel) -> bool {
    // SAFETY: respondsToSelector: is NSObject's.
    unsafe { msg_send![obj, respondsToSelector: selector] }
}

/// An undocumented integer property, if the object has it and it's in 1…100.
fn percent(obj: &AnyObject, name: &str) -> Option<u8> {
    let selector = Sel::register(&std::ffi::CString::new(name).ok()?);
    if !responds(obj, selector) {
        return None;
    }
    let key = NSString::from_str(name);
    // SAFETY: KVC on a property the object responds to; it's a scalar, boxed as NSNumber.
    let v: Option<Retained<NSNumber>> = unsafe { msg_send![obj, valueForKey: &*key] };
    let v = v?.integerValue();
    (1..=100).contains(&v).then_some(v as u8)
}

fn ioblue_snapshot() -> Snapshot {
    let mut snap = Snapshot::default();
    let Some(host) = AnyClass::get(c"IOBluetoothHostController") else {
        return snap;
    };
    // SAFETY: `defaultController` is a class method returning the controller or nil.
    let c: Option<Retained<AnyObject>> = unsafe { msg_send![host, defaultController] };
    if let Some(c) = c {
        // SAFETY: `powerState` returns BluetoothHCIPowerState (an int; 1 = on).
        let power: i32 = unsafe { msg_send![&c, powerState] };
        let address = string(&c, sel!(addressAsString));
        snap.controller = Some(Controller {
            powered: power == 1,
            address: normalize_address(&address),
            alias: string(&c, sel!(nameAsString)),
        });
    }
    let Some(dev_class) = AnyClass::get(c"IOBluetoothDevice") else {
        return snap;
    };
    // SAFETY: `pairedDevices` is a class method returning an NSArray of devices (or nil).
    let paired: Option<Retained<NSArray<AnyObject>>> =
        unsafe { msg_send![dev_class, pairedDevices] };
    for d in paired.iter().flat_map(|a| a.iter()) {
        // SAFETY: `isConnected` returns BOOL.
        let connected: bool = unsafe { msg_send![&*d, isConnected] };
        let single = [
            "batteryPercentSingle",
            "batteryPercentCombined",
            "batteryPercentLeft",
        ]
        .into_iter()
        .find_map(|k| percent(&d, k));
        snap.devices.push(Device {
            alias: string(&d, sel!(nameOrAddress)),
            address: normalize_address(&string(&d, sel!(addressString))),
            connected,
            battery: if connected { single } else { None },
            battery_peripheral: if connected {
                percent(&d, "batteryPercentRight")
            } else {
                None
            },
        });
    }
    snap
}

#[link(name = "IOKit", kind = "framework")]
extern "C" {
    fn IOServiceMatching(name: *const std::ffi::c_char) -> CFTypeRef;
    fn IOServiceGetMatchingServices(port: u32, matching: CFTypeRef, it: *mut u32) -> i32;
    fn IOIteratorNext(it: u32) -> u32;
    fn IOObjectRelease(o: u32) -> i32;
    fn IORegistryEntryCreateCFProperties(
        entry: u32,
        props: *mut CFTypeRef,
        alloc: CFTypeRef,
        options: u32,
    ) -> i32;
}

/// Bluetooth HID peripherals with a battery (Magic Keyboard/Mouse/Trackpad), from the
/// IORegistry. No permission needed. They're connected by definition.
pub fn hid_batteries() -> Vec<Device> {
    let mut out = vec![];
    // SAFETY: plain IOKit iteration; every object and property dictionary is released.
    unsafe {
        let mut it = 0u32;
        let m = IOServiceMatching(c"AppleDeviceManagementHIDEventService".as_ptr());
        if m.is_null() || IOServiceGetMatchingServices(0, m, &mut it) != 0 {
            return out;
        }
        loop {
            let e = IOIteratorNext(it);
            if e == 0 {
                break;
            }
            let mut props: CFTypeRef = std::ptr::null();
            if IORegistryEntryCreateCFProperties(e, &mut props, std::ptr::null(), 0) == 0 {
                let props = Owned(props);
                let v = cf::to_json(props.0);
                let pct = v.get("BatteryPercent").and_then(|p| p.as_u64());
                let address = v.get("DeviceAddress").and_then(|a| a.as_str());
                if let (Some(pct), Some(address)) = (pct, address) {
                    out.push(Device {
                        alias: v
                            .get("Product")
                            .and_then(|p| p.as_str())
                            .unwrap_or_default()
                            .to_string(),
                        address: normalize_address(address),
                        connected: true,
                        battery: Some(pct.min(100) as u8),
                        battery_peripheral: None,
                    });
                }
            }
            IOObjectRelease(e);
        }
        IOObjectRelease(it);
    }
    out
}

/// Merges IORegistry batteries into IOBluetooth's devices (by address); unknown ones are added.
pub fn merge(mut devices: Vec<Device>, hid: Vec<Device>) -> Vec<Device> {
    for h in hid {
        match devices.iter_mut().find(|d| d.address == h.address) {
            Some(d) => {
                d.battery = d.battery.or(h.battery);
                d.connected = true;
            }
            None => devices.push(h),
        }
    }
    devices
}

/// The current state. IOBluetooth is read on the main thread (it's a main-thread framework at
/// heart), and only when [`permitted`]; otherwise there's no controller and only IORegistry
/// peripherals. Call from a worker thread, never the main thread.
pub fn snapshot() -> Snapshot {
    let mut snap = if permitted() {
        let (tx, rx) = std::sync::mpsc::channel();
        crate::on_main(move |_| {
            let _ = tx.send(ioblue_snapshot());
        });
        rx.recv_timeout(std::time::Duration::from_secs(3))
            .unwrap_or_default()
    } else {
        Snapshot::default()
    };
    snap.devices = merge(std::mem::take(&mut snap.devices), hid_batteries());
    snap
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_and_merging() {
        assert_eq!(normalize_address("AA-BB-cc-01-02-03"), "aa:bb:cc:01:02:03");
        let paired = vec![Device {
            alias: "Magic Keyboard".into(),
            address: "aa:bb:cc:01:02:03".into(),
            connected: false,
            ..Default::default()
        }];
        let hid = vec![
            Device {
                alias: "Magic Keyboard".into(),
                address: "aa:bb:cc:01:02:03".into(),
                connected: true,
                battery: Some(80),
                ..Default::default()
            },
            Device {
                alias: "Magic Mouse".into(),
                address: "aa:bb:cc:09:09:09".into(),
                connected: true,
                battery: Some(40),
                ..Default::default()
            },
        ];
        let all = merge(paired, hid);
        assert_eq!(all.len(), 2);
        assert!(all[0].connected);
        assert_eq!(all[0].battery, Some(80));
        assert_eq!(all[1].alias, "Magic Mouse");
    }

    #[test]
    fn bare_binaries_never_touch_iobluetooth() {
        // The test binary has no Info.plist, so IOBluetooth isn't permitted (touching it would
        // abort the process) and only IORegistry peripherals come back.
        assert!(!permitted());
        let s = snapshot();
        assert!(s.controller.is_none());
    }
}
