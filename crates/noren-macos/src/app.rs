//! The process as an accessory app (NORE-58): no Dock icon, no menu bar, never activated by
//! launching. The app delegate is a Rust class that runs the launch closure once AppKit is up.

use std::cell::RefCell;

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{define_class, msg_send, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate};
use objc2_foundation::{NSNotification, NSObject, NSObjectProtocol};

type Launch = Box<dyn FnOnce(MainThreadMarker)>;

pub struct DelegateIvars {
    launch: RefCell<Option<Launch>>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements; AppDelegate doesn't implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "NorenAppDelegate"]
    #[ivars = DelegateIvars]
    pub struct AppDelegate;

    unsafe impl NSObjectProtocol for AppDelegate {}

    unsafe impl NSApplicationDelegate for AppDelegate {
        #[unsafe(method(applicationDidFinishLaunching:))]
        fn did_finish_launching(&self, _n: &NSNotification) {
            if let Some(f) = self.ivars().launch.borrow_mut().take() {
                f(self.mtm());
            }
        }
    }
);

impl AppDelegate {
    fn new(mtm: MainThreadMarker, launch: Launch) -> Retained<AppDelegate> {
        let this = Self::alloc(mtm).set_ivars(DelegateIvars {
            launch: RefCell::new(Some(launch)),
        });
        // SAFETY: NSObject's init.
        unsafe { msg_send![super(this), init] }
    }
}

/// Set up NSApplication as an accessory and run the main loop; `launch` runs once AppKit has
/// finished launching. Returns when the app stops.
pub fn run(mtm: MainThreadMarker, launch: impl FnOnce(MainThreadMarker) + 'static) {
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    let delegate = AppDelegate::new(mtm, Box::new(launch));
    app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    app.run();
    drop(delegate);
}

/// Quit the main loop (from the main thread).
pub fn quit(mtm: MainThreadMarker) {
    NSApplication::sharedApplication(mtm).terminate(None);
}
