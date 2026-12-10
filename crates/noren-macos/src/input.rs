//! Global input state for bar visibility (NORE-90, NORE-92) and the accessibility setting
//! that turns animations off (NORE-93). Polled from the main thread, no event taps: they need
//! the Accessibility permission, and the bar only needs ⌘ and the pointer position.

use objc2::runtime::AnyClass;
use objc2::{class, msg_send, MainThreadMarker};
use objc2_foundation::NSPoint;

/// `NSEventModifierFlagCommand`.
const COMMAND: usize = 1 << 20;

/// Whether ⌘ is held right now.
pub fn command_held(_mtm: MainThreadMarker) -> bool {
    // SAFETY: +[NSEvent modifierFlags] has no preconditions.
    let flags: usize = unsafe { msg_send![class!(NSEvent), modifierFlags] };
    flags & COMMAND != 0
}

/// The pointer position in global top-left coordinates (the primary display's top-left is
/// the origin, y grows down).
pub fn pointer(_mtm: MainThreadMarker, primary_height: f64) -> (f64, f64) {
    // SAFETY: +[NSEvent mouseLocation] has no preconditions.
    let p: NSPoint = unsafe { msg_send![class!(NSEvent), mouseLocation] };
    (p.x, primary_height - p.y)
}

/// System Settings → Accessibility → Display → Reduce motion.
/// The accessibility display settings that CSS media queries can test.
pub fn display_prefs(_mtm: MainThreadMarker) -> noren_css::Prefs {
    let w = objc2_app_kit::NSWorkspace::sharedWorkspace();
    noren_css::Prefs {
        reduced_motion: w.accessibilityDisplayShouldReduceMotion(),
        more_contrast: w.accessibilityDisplayShouldIncreaseContrast(),
        reduced_transparency: w.accessibilityDisplayShouldReduceTransparency(),
    }
}

pub fn reduce_motion(_mtm: MainThreadMarker) -> bool {
    let Some(cls) = AnyClass::get(c"NSWorkspace") else {
        return false;
    };
    // SAFETY: +sharedWorkspace and -accessibilityDisplayShouldReduceMotion exist since 10.12.
    unsafe {
        let ws: *mut objc2::runtime::AnyObject = msg_send![cls, sharedWorkspace];
        if ws.is_null() {
            return false;
        }
        msg_send![ws, accessibilityDisplayShouldReduceMotion]
    }
}

/// Sets the pointer cursor by CSS name (`pointer`, `text`, `grab`, …); `None` or an unknown
/// name is the arrow (NORE-243).
pub fn set_cursor(_mtm: MainThreadMarker, name: Option<&str>) {
    let sel = match name.unwrap_or("default") {
        "pointer" | "hand" | "hand1" | "hand2" => "pointingHandCursor",
        "text" | "vertical-text" => "IBeamCursor",
        "crosshair" | "cell" => "crosshairCursor",
        "grab" | "move" | "all-scroll" => "openHandCursor",
        "grabbing" => "closedHandCursor",
        "not-allowed" | "no-drop" => "operationNotAllowedCursor",
        "ew-resize" | "col-resize" | "e-resize" | "w-resize" => "resizeLeftRightCursor",
        "ns-resize" | "row-resize" | "n-resize" | "s-resize" => "resizeUpDownCursor",
        "copy" => "dragCopyCursor",
        "alias" => "dragLinkCursor",
        "context-menu" => "contextualMenuCursor",
        _ => "arrowCursor",
    };
    let Some(cls) = AnyClass::get(c"NSCursor") else {
        return;
    };
    let sel = objc2::runtime::Sel::register(&std::ffi::CString::new(sel).expect("no NUL"));
    // SAFETY: every selector above is an NSCursor class method returning an NSCursor; -set
    // has no preconditions.
    unsafe {
        let cursor: *mut objc2::runtime::AnyObject = msg_send![cls, performSelector: sel];
        if !cursor.is_null() {
            let _: () = msg_send![cursor, set];
        }
    }
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGEventSourceFlagsState(state: i32) -> u64;
}

/// `kCGEventSourceStateHIDSystemState`.
const HID_SYSTEM_STATE: i32 = 1;
/// `kCGEventFlagMaskAlphaShift`: Caps Lock.
const ALPHA_SHIFT: u64 = 0x0001_0000;

/// Whether Caps Lock is on. Any thread. (Macs have no Num Lock or Scroll Lock state.)
pub fn caps_lock() -> bool {
    // SAFETY: a plain CoreGraphics query.
    unsafe { CGEventSourceFlagsState(HID_SYSTEM_STATE) & ALPHA_SHIFT != 0 }
}

#[link(name = "IOKit", kind = "framework")]
extern "C" {
    fn IOServiceMatching(name: *const std::ffi::c_char) -> crate::cf::CFTypeRef;
    fn IOServiceGetMatchingService(main_port: u32, matching: crate::cf::CFTypeRef) -> u32;
    fn IORegistryEntryCreateCFProperty(
        entry: u32,
        key: crate::cf::CFTypeRef,
        alloc: crate::cf::CFTypeRef,
        options: u32,
    ) -> crate::cf::CFTypeRef;
    fn IOObjectRelease(o: u32) -> i32;
}

/// Seconds since the last keyboard or pointer input (`IOHIDSystem`'s `HIDIdleTime`). Any
/// thread, no permission.
pub fn idle_seconds() -> Option<f64> {
    // SAFETY: plain IOKit lookups; the service and the property are released.
    unsafe {
        let service = IOServiceGetMatchingService(0, IOServiceMatching(c"IOHIDSystem".as_ptr()));
        if service == 0 {
            return None;
        }
        let key = crate::cf::string("HIDIdleTime");
        let v = crate::cf::Owned(IORegistryEntryCreateCFProperty(
            service,
            key.0,
            std::ptr::null(),
            0,
        ));
        IOObjectRelease(service);
        if v.0.is_null() {
            return None;
        }
        crate::cf::to_json(v.0).as_f64().map(|ns| ns / 1e9)
    }
}
