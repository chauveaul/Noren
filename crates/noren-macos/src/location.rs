//! Location authorization (NORE-301): macOS treats the Wi-Fi name as location data, so CoreWLAN
//! only returns the SSID to an app the user allowed to use Location. That needs a bundled app
//! with a usage string (`scripts/bundle.sh`); a bare binary is denied without a prompt.

use std::cell::RefCell;

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, NSObject, NSObjectProtocol};
use objc2::{define_class, msg_send, MainThreadMarker, MainThreadOnly};
use objc2_foundation::{NSBundle, NSString};

#[link(name = "CoreLocation", kind = "framework")]
extern "C" {}

/// `CLAuthorizationStatus`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    NotDetermined,
    Restricted,
    Denied,
    Authorized,
}

impl Status {
    fn from_raw(v: i32) -> Self {
        match v {
            0 => Status::NotDetermined,
            1 => Status::Restricted,
            2 => Status::Denied,
            // 3 authorizedAlways, 4 authorizedWhenInUse.
            _ => Status::Authorized,
        }
    }
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements; LocationDelegate doesn't implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "NorenLocationDelegate"]
    struct LocationDelegate;

    unsafe impl NSObjectProtocol for LocationDelegate {}

    impl LocationDelegate {
        #[unsafe(method(locationManagerDidChangeAuthorization:))]
        fn did_change(&self, manager: &AnyObject) {
            let status = authorization(manager);
            tracing::info!("location: authorization is now {status:?}");
            // CoreWLAN returns the SSID from now on: re-read the network.
            crate::net::poke();
        }
    }
);

thread_local! {
    /// The manager and its delegate, kept for the life of the process (it reports changes).
    static MANAGER: RefCell<Option<(Retained<AnyObject>, Retained<LocationDelegate>)>> =
        const { RefCell::new(None) };
}

fn authorization(manager: &AnyObject) -> Status {
    // SAFETY: CLLocationManager.authorizationStatus (macOS 11+).
    Status::from_raw(unsafe { msg_send![manager, authorizationStatus] })
}

/// Whether Location Services is on system-wide.
pub fn services_enabled() -> bool {
    match AnyClass::get(c"CLLocationManager") {
        // SAFETY: a class method without arguments.
        Some(cls) => unsafe { msg_send![cls, locationServicesEnabled] },
        None => false,
    }
}

/// The current authorization, without asking.
pub fn status() -> Option<Status> {
    let cls = AnyClass::get(c"CLLocationManager")?;
    // SAFETY: a throwaway manager, only queried.
    let manager: Retained<AnyObject> = unsafe { msg_send![cls, new] };
    Some(authorization(&manager))
}

/// This process's bundle id, when it runs from an app bundle.
pub fn bundle_id() -> Option<String> {
    NSBundle::mainBundle()
        .bundleIdentifier()
        .map(|s: Retained<NSString>| s.to_string())
}

/// Asks for Location once (macOS shows its prompt only while the status is undetermined) and
/// keeps watching the authorization. Returns the current status. Does nothing outside an app
/// bundle, where macOS denies without asking.
pub fn request(mtm: MainThreadMarker) -> Option<Status> {
    bundle_id()?;
    if let Some(s) = MANAGER.with(|m| m.borrow().as_ref().map(|(m, _)| authorization(m))) {
        return Some(s);
    }
    let cls = AnyClass::get(c"CLLocationManager")?;
    // SAFETY: CLLocationManager's init and documented setters, on the main thread; the
    // delegate is retained next to the manager, which holds it weakly.
    let (manager, delegate, status) = unsafe {
        let manager: Retained<AnyObject> = msg_send![cls, new];
        let delegate: Retained<LocationDelegate> = msg_send![LocationDelegate::alloc(mtm), init];
        let _: () = msg_send![&manager, setDelegate: &*delegate];
        let status = authorization(&manager);
        if status == Status::NotDetermined {
            let _: () = msg_send![&manager, requestAlwaysAuthorization];
        }
        (manager, delegate, status)
    };
    MANAGER.with(|m| *m.borrow_mut() = Some((manager, delegate)));
    Some(status)
}
