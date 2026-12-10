//! System notifications the bar reacts to: display changes (NORE-68/69), the menu bar
//! auto-hide setting (NORE-83), and appearance/accent changes (NORE-135). Observers are removed
//! when the [`Observer`] is dropped.

use std::ptr::NonNull;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplicationDidChangeScreenParametersNotification, NSWorkspace};
use objc2_foundation::{
    NSDistributedNotificationCenter, NSNotification, NSNotificationCenter, NSOperationQueue,
    NSString,
};

/// What changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SystemEvent {
    /// Displays added, removed, rearranged or rescaled; Dock moved; clamshell; wake.
    Screens,
    /// "Automatically hide and show the menu bar" changed.
    MenubarHiding,
    /// Light/dark appearance or accent color changed.
    Appearance,
    /// Woke from sleep, or the system time zone or clock changed.
    Clock,
}

type Token = (
    Retained<NSNotificationCenter>,
    Retained<ProtocolObject<dyn NSObjectProtocol>>,
);

/// Keeps the notification observers registered.
pub struct Observer {
    tokens: Vec<Token>,
}

impl Observer {
    /// Register for every [`SystemEvent`]. `f` runs on the main thread.
    pub fn new(_mtm: MainThreadMarker, f: impl Fn(SystemEvent) + 'static) -> Observer {
        let f = std::rc::Rc::new(f);
        let mut tokens = vec![];
        let main_queue = NSOperationQueue::mainQueue();
        let local = NSNotificationCenter::defaultCenter();
        let distributed: Retained<NSNotificationCenter> =
            Retained::into_super(NSDistributedNotificationCenter::defaultCenter());
        let mut add =
            |center: &Retained<NSNotificationCenter>, name: &NSString, ev: SystemEvent| {
                let f = f.clone();
                let block = RcBlock::new(move |_n: NonNull<NSNotification>| f(ev));
                // SAFETY: the block lives as long as the registration (the center copies it), and the
                // token is removed in Drop.
                let token = unsafe {
                    center.addObserverForName_object_queue_usingBlock(
                        Some(name),
                        None,
                        Some(&main_queue),
                        &block,
                    )
                };
                tokens.push((center.clone(), token));
            };
        // SAFETY: an AppKit notification name constant.
        add(
            &local,
            unsafe { NSApplicationDidChangeScreenParametersNotification },
            SystemEvent::Screens,
        );
        add(
            &distributed,
            &NSString::from_str("AppleInterfaceMenuBarHidingChangedNotification"),
            SystemEvent::MenubarHiding,
        );
        add(
            &distributed,
            &NSString::from_str("AppleInterfaceThemeChangedNotification"),
            SystemEvent::Appearance,
        );
        add(
            &distributed,
            &NSString::from_str("AppleColorPreferencesChangedNotification"),
            SystemEvent::Appearance,
        );
        // The notification names' values are their own names.
        for name in [
            "NSSystemTimeZoneDidChangeNotification",
            "NSSystemClockDidChangeNotification",
        ] {
            add(&local, &NSString::from_str(name), SystemEvent::Clock);
        }
        let workspace = NSWorkspace::sharedWorkspace().notificationCenter();
        add(
            &workspace,
            &NSString::from_str("NSWorkspaceDidWakeNotification"),
            SystemEvent::Clock,
        );
        Observer { tokens }
    }
}

impl Drop for Observer {
    fn drop(&mut self) {
        for (center, token) in self.tokens.drain(..) {
            // SAFETY: the token came from this center's addObserverForName.
            unsafe { center.removeObserver(token.as_ref()) };
        }
    }
}
