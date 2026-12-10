//! The display model (NORE-66): `NSScreen` + CoreGraphics into [`Display`].

use noren_core::geometry::{Display, Rect};
use objc2::MainThreadMarker;
use objc2_app_kit::NSScreen;
use objc2_core_graphics::{
    CGDisplayIsBuiltin, CGDisplayModelNumber, CGDisplaySerialNumber, CGDisplayVendorNumber,
};
use objc2_foundation::{NSRect, NSString, NSUserDefaults};

/// Height of the primary display (the one at the global origin), for Cocoa ↔ top-left
/// conversion.
pub fn primary_height(mtm: MainThreadMarker) -> f64 {
    NSScreen::screens(mtm)
        .firstObject()
        .map(|s| s.frame().size.height)
        .unwrap_or(0.0)
}

fn rect(r: NSRect, primary_h: f64) -> Rect {
    Rect::from_cocoa(
        Rect::new(r.origin.x, r.origin.y, r.size.width, r.size.height),
        primary_h,
    )
}

/// The camera housing: the gap between the two auxiliary top areas, in Cocoa coordinates.
fn notch(s: &NSScreen) -> Option<NSRect> {
    let l = s.auxiliaryTopLeftArea();
    let r = s.auxiliaryTopRightArea();
    if l.size.width <= 0.0 || r.size.width <= 0.0 {
        return None;
    }
    let x0 = l.origin.x + l.size.width;
    let x1 = r.origin.x;
    (x1 > x0).then(|| {
        NSRect::new(
            objc2_foundation::NSPoint::new(x0, l.origin.y),
            objc2_foundation::NSSize::new(x1 - x0, l.size.height),
        )
    })
}

/// Every connected display, with connector names still empty (see
/// [`noren_core::output::assign_names`]).
pub fn displays(mtm: MainThreadMarker) -> Vec<Display> {
    let primary_h = primary_height(mtm);
    NSScreen::screens(mtm)
        .iter()
        .map(|s| {
            let id = s.CGDirectDisplayID();
            Display {
                id,
                // Stable across reboots and ports for the same panel/monitor.
                uuid: format!(
                    "{:04x}-{:04x}-{:08x}",
                    CGDisplayVendorNumber(id),
                    CGDisplayModelNumber(id),
                    CGDisplaySerialNumber(id)
                ),
                name: s.localizedName().to_string(),
                connector: String::new(),
                frame: rect(s.frame(), primary_h),
                visible_frame: rect(s.visibleFrame(), primary_h),
                scale: s.backingScaleFactor(),
                builtin: CGDisplayIsBuiltin(id),
                notch: notch(&s).map(|n| rect(n, primary_h)),
            }
        })
        .collect()
}

/// The "Automatically hide and show the menu bar" setting (`_HIHideMenuBar`, global domain).
/// "In full screen only" counts as not hiding.
pub fn menubar_autohides() -> bool {
    let d = NSUserDefaults::standardUserDefaults();
    d.boolForKey(&NSString::from_str("_HIHideMenuBar"))
}
