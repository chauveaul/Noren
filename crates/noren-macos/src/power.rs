//! Power sources (NORE-293/294): IOKit's power-source list, the `AppleSmartBattery` registry
//! entry, Low Power Mode, and change notifications. Everything comes back as JSON for the
//! platform-free `battery` module.

use std::ffi::{c_char, c_void};
use std::sync::OnceLock;

use serde_json::Value;

use crate::cf::{self, CFTypeRef, Notifier, Owned};

#[link(name = "IOKit", kind = "framework")]
extern "C" {
    fn IOPSCopyPowerSourcesInfo() -> CFTypeRef;
    fn IOPSCopyPowerSourcesList(blob: CFTypeRef) -> CFTypeRef;
    fn IOPSGetPowerSourceDescription(blob: CFTypeRef, ps: CFTypeRef) -> CFTypeRef;
    fn IOPSNotificationCreateRunLoopSource(
        callback: extern "C" fn(*mut c_void),
        context: *mut c_void,
    ) -> CFTypeRef;
    fn IOServiceMatching(name: *const c_char) -> CFTypeRef;
    fn IOServiceGetMatchingService(main_port: u32, matching: CFTypeRef) -> u32;
    fn IORegistryEntryCreateCFProperties(
        entry: u32,
        props: *mut CFTypeRef,
        alloc: CFTypeRef,
        options: u32,
    ) -> i32;
    fn IOObjectRelease(object: u32) -> i32;
}

/// Each power source's description (`Current Capacity`, `Is Charging`, `Power Source State`,
/// `Time to Empty`, `Type`, …). Empty on a Mac without batteries or UPSes.
pub fn sources() -> Vec<Value> {
    // SAFETY: Copy functions return owned objects (released by `Owned`); descriptions are
    // borrowed from the blob, which outlives their use.
    unsafe {
        let blob = Owned(IOPSCopyPowerSourcesInfo());
        if blob.0.is_null() {
            return vec![];
        }
        let list = Owned(IOPSCopyPowerSourcesList(blob.0));
        cf::array_items(list.0)
            .into_iter()
            .filter_map(|ps| {
                let d = IOPSGetPowerSourceDescription(blob.0, ps);
                (!d.is_null()).then(|| cf::to_json(d))
            })
            .collect()
    }
}

/// The `AppleSmartBattery` registry properties (cycle count, voltage, amperage, and
/// `BatteryData` with design and full-charge capacities), if the Mac has a battery.
pub fn smart_battery() -> Option<Value> {
    // SAFETY: IOServiceMatching's dictionary is consumed by IOServiceGetMatchingService; the
    // service and properties are released here.
    unsafe {
        let matching = IOServiceMatching(c"AppleSmartBattery".as_ptr());
        if matching.is_null() {
            return None;
        }
        let service = IOServiceGetMatchingService(0, matching);
        if service == 0 {
            return None;
        }
        let mut props: CFTypeRef = std::ptr::null();
        let r = IORegistryEntryCreateCFProperties(service, &mut props, std::ptr::null(), 0);
        IOObjectRelease(service);
        if r != 0 || props.is_null() {
            return None;
        }
        let props = Owned(props);
        Some(cf::to_json(props.0))
    }
}

/// Low Power Mode (System Settings › Battery).
pub fn low_power_mode() -> bool {
    objc2_foundation::NSProcessInfo::processInfo().isLowPowerModeEnabled()
}

static CHANGES: OnceLock<&'static Notifier> = OnceLock::new();
static STARTED: OnceLock<()> = OnceLock::new();

extern "C" fn changed(_ctx: *mut c_void) {
    if let Some(n) = CHANGES.get() {
        n.notify();
    }
}

/// Calls `f` whenever a power source changes (plugged, unplugged, a percent gained or lost),
/// until the subscription is dropped. `f` runs on noren's power thread.
pub fn on_change(f: impl Fn() + Send + Sync + 'static) -> cf::Subscription {
    let notifier = *CHANGES.get_or_init(|| Box::leak(Box::default()));
    let sub = notifier.subscribe(f);
    cf::run_loop_thread("noren-power", &STARTED, || {
        // SAFETY: a plain function callback with no context.
        unsafe { IOPSNotificationCreateRunLoopSource(changed, std::ptr::null_mut()) }
    });
    sub
}

#[link(name = "IOKit", kind = "framework")]
extern "C" {
    fn IOPMAssertionCreateWithName(
        kind: CFTypeRef,
        level: u32,
        name: CFTypeRef,
        id: *mut u32,
    ) -> i32;
    fn IOPMAssertionRelease(id: u32) -> i32;
}

/// What an [`Assertion`] keeps awake.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keep {
    /// The display (and so the system): waybar's idle inhibitor.
    Display,
    /// The system, letting the display sleep: logind's `sleep` inhibitor.
    System,
}

/// A power assertion (`caffeinate`), released on drop.
#[derive(Debug)]
pub struct Assertion(u32);

impl Assertion {
    pub fn new(keep: Keep, reason: &str) -> Option<Assertion> {
        let kind = cf::string(match keep {
            Keep::Display => "PreventUserIdleDisplaySleep",
            Keep::System => "PreventUserIdleSystemSleep",
        });
        let name = cf::string(reason);
        let mut id = 0u32;
        // SAFETY: valid CF strings and out-pointer; 255 is kIOPMAssertionLevelOn.
        let r = unsafe { IOPMAssertionCreateWithName(kind.0, 255, name.0, &mut id) };
        (r == 0).then_some(Assertion(id))
    }
}

impl Drop for Assertion {
    fn drop(&mut self) {
        // SAFETY: an assertion we created.
        unsafe { IOPMAssertionRelease(self.0) };
    }
}

/// `NSProcessInfo.thermalState`: `nominal`, `fair`, `serious` or `critical`.
pub fn thermal_state() -> &'static str {
    use objc2_foundation::NSProcessInfoThermalState as T;
    match objc2_foundation::NSProcessInfo::processInfo().thermalState() {
        T::Fair => "fair",
        T::Serious => "serious",
        T::Critical => "critical",
        _ => "nominal",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_without_crashing() {
        // Desktop Macs and CI have no battery: both are fine, the shapes are what matter.
        for s in sources() {
            assert!(s.is_object());
        }
        if let Some(b) = smart_battery() {
            assert!(b.is_object());
        }
        let _ = low_power_mode();
    }
}
