//! Clicks outside a styled menu close it (NORE-252), as they close a GTK or native menu: a
//! global monitor for clicks in other apps and a local one for noren's other windows. Mouse
//! monitors need no permission (only key monitors do).

use std::ptr::NonNull;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send, MainThreadMarker};
use objc2_app_kit::NSEvent;

/// `NSEventMaskLeftMouseDown | NSEventMaskRightMouseDown | NSEventMaskOtherMouseDown`.
const MOUSE_DOWN: u64 = (1 << 1) | (1 << 3) | (1 << 25);

/// Removes its monitors when dropped.
pub struct ClickMonitor {
    monitors: Vec<Retained<AnyObject>>,
}

impl Drop for ClickMonitor {
    fn drop(&mut self) {
        for m in self.monitors.drain(..) {
            // SAFETY: `m` is a monitor token NSEvent returned.
            let _: () = unsafe { msg_send![class!(NSEvent), removeMonitor: &*m] };
        }
    }
}

/// Calls `f` on the main queue, after the click is handled, when a mouse button goes down
/// anywhere except in a window `own` claims (by window number; asked on the main thread, so
/// windows opened later count too). `f` runs later rather than inside the monitor, so it may
/// drop the [`ClickMonitor`].
pub fn on_click_elsewhere(_mtm: MainThreadMarker, own: fn(isize) -> bool, f: fn()) -> ClickMonitor {
    let later = move || crate::on_main(move |_| f());
    let global = RcBlock::new(move |_ev: NonNull<NSEvent>| later());
    let local = RcBlock::new(move |ev: NonNull<NSEvent>| -> *mut NSEvent {
        // SAFETY: AppKit hands the monitor a valid event.
        let number: isize = unsafe { ev.as_ref() }.windowNumber();
        if !own(number) {
            later();
        }
        ev.as_ptr()
    });
    let mut monitors = vec![];
    // SAFETY: the blocks have the signatures AppKit documents for global (void, event) and
    // local (event → event) monitors; NSEvent retains them until removeMonitor.
    unsafe {
        let g: Option<Retained<AnyObject>> = msg_send![class!(NSEvent), addGlobalMonitorForEventsMatchingMask: MOUSE_DOWN, handler: &*global];
        let l: Option<Retained<AnyObject>> = msg_send![class!(NSEvent), addLocalMonitorForEventsMatchingMask: MOUSE_DOWN, handler: &*local];
        monitors.extend(g);
        monitors.extend(l);
    }
    ClickMonitor { monitors }
}
