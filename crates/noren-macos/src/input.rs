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
