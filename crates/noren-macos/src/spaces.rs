//! Native Spaces and the focused window (NORE-280/281), for `macos/spaces` and `macos/window`.
//!
//! - Spaces come from SkyLight's `SLSCopyManagedDisplaySpaces` (private, `dlopen`ed, ADR-008):
//!   per display, its Spaces in Mission Control order and the current one. No permission.
//! - Switching Spaces has no API a regular app may call, so [`switch_to`] / [`switch_by`] press
//!   the "Switch to Desktop N" / "Move left/right a space" shortcuts (Control-N, Control-arrow),
//!   which macOS enables in Keyboard Shortcuts → Mission Control. Posting keys needs
//!   Accessibility.
//! - The focused window's title is the frontmost app's `AXFocusedWindow` `AXTitle`
//!   (Accessibility).

use std::ffi::c_void;
use std::sync::OnceLock;

use crate::cf::{self, CFTypeRef, Owned};

type MainConnection = unsafe extern "C" fn() -> i32;
type CopySpaces = unsafe extern "C" fn(i32) -> CFTypeRef;

struct Sky {
    connection: MainConnection,
    copy_spaces: CopySpaces,
}

fn dlsym<T: Copy>(h: *mut c_void, name: &std::ffi::CStr) -> Option<T> {
    // SAFETY: looking up a symbol in a handle we opened.
    let p = unsafe { libc::dlsym(h, name.as_ptr()) };
    // SAFETY: callers name the matching function-pointer type.
    (!p.is_null()).then(|| unsafe { std::mem::transmute_copy::<*mut c_void, T>(&p) })
}

fn sky() -> Option<&'static Sky> {
    static S: OnceLock<Option<Sky>> = OnceLock::new();
    S.get_or_init(|| {
        // SAFETY: dlopen of a system framework, kept for the process lifetime.
        let lib = unsafe {
            libc::dlopen(
                c"/System/Library/PrivateFrameworks/SkyLight.framework/SkyLight".as_ptr(),
                libc::RTLD_LAZY,
            )
        };
        if lib.is_null() {
            return None;
        }
        Some(Sky {
            connection: dlsym(lib, c"SLSMainConnectionID")?,
            copy_spaces: dlsym(lib, c"SLSCopyManagedDisplaySpaces")?,
        })
    })
    .as_ref()
}

/// One display's Spaces.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DisplaySpaces {
    /// `CGDirectDisplayID` (0 when the display couldn't be matched).
    pub display_id: u32,
    /// Space ids (`id64`) in Mission Control order, with whether each is a fullscreen app's.
    pub spaces: Vec<(u64, bool)>,
    pub current: Option<u64>,
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGGetOnlineDisplayList(max: u32, displays: *mut u32, count: *mut u32) -> i32;
    fn CGDisplayCreateUUIDFromDisplayID(display: u32) -> CFTypeRef;
    fn CGMainDisplayID() -> u32;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFUUIDCreateString(alloc: CFTypeRef, uuid: CFTypeRef) -> CFTypeRef;
}

/// The online displays' UUID strings (SkyLight's "Display Identifier").
fn display_uuids() -> Vec<(String, u32)> {
    let mut ids = [0u32; 16];
    let mut n = 0u32;
    // SAFETY: a 16-entry buffer; every created object is owned and released.
    unsafe {
        if CGGetOnlineDisplayList(16, ids.as_mut_ptr(), &mut n) != 0 {
            return vec![];
        }
        ids[..n as usize]
            .iter()
            .filter_map(|&id| {
                let uuid = Owned(CGDisplayCreateUUIDFromDisplayID(id));
                if uuid.0.is_null() {
                    return None;
                }
                let s = Owned(CFUUIDCreateString(std::ptr::null(), uuid.0));
                Some((cf::to_string(s.0), id))
            })
            .collect()
    }
}

/// Every display's Spaces (empty if the SPI is gone).
pub fn spaces() -> Vec<DisplaySpaces> {
    let Some(s) = sky() else { return vec![] };
    // SAFETY: SkyLight returns a +1 CFArray of dictionaries (or null), released by Owned.
    let list = unsafe { Owned((s.copy_spaces)((s.connection)())) };
    if list.0.is_null() {
        return vec![];
    }
    // SAFETY: a valid property list.
    let v = unsafe { cf::to_json(list.0) };
    let uuids = display_uuids();
    v.as_array()
        .into_iter()
        .flatten()
        .map(|d| {
            let ident = d
                .get("Display Identifier")
                .and_then(|x| x.as_str())
                .unwrap_or_default();
            let display_id = if ident == "Main" {
                // SAFETY: a plain CoreGraphics query.
                unsafe { CGMainDisplayID() }
            } else {
                uuids
                    .iter()
                    .find(|(u, _)| u.eq_ignore_ascii_case(ident))
                    .map(|(_, id)| *id)
                    .unwrap_or(0)
            };
            let id = |s: &serde_json::Value| s.get("id64").and_then(|i| i.as_u64());
            DisplaySpaces {
                display_id,
                spaces: d
                    .get("Spaces")
                    .and_then(|x| x.as_array())
                    .into_iter()
                    .flatten()
                    .filter_map(|s| {
                        Some((id(s)?, s.get("type").and_then(|t| t.as_i64()) == Some(4)))
                    })
                    .collect(),
                current: d.get("Current Space").and_then(id),
            }
        })
        .collect()
}

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXUIElementCreateApplication(pid: i32) -> CFTypeRef;
    fn AXUIElementCopyAttributeValue(e: CFTypeRef, attr: CFTypeRef, out: *mut CFTypeRef) -> i32;
    fn CGEventCreateKeyboardEvent(source: CFTypeRef, key: u16, down: bool) -> CFTypeRef;
    fn CGEventSetFlags(event: CFTypeRef, flags: u64);
    fn CGEventPost(tap: u32, event: CFTypeRef);
}

/// The title of `pid`'s focused window (Accessibility; `None` without it or a window).
pub fn focused_window_title(pid: i32) -> Option<String> {
    // SAFETY: AX copies return +1 objects (released by Owned); attribute names are CF strings.
    unsafe {
        let app = Owned(AXUIElementCreateApplication(pid));
        let mut win: CFTypeRef = std::ptr::null();
        let attr = cf::string("AXFocusedWindow");
        if AXUIElementCopyAttributeValue(app.0, attr.0, &mut win) != 0 || win.is_null() {
            return None;
        }
        let win = Owned(win);
        let mut title: CFTypeRef = std::ptr::null();
        let attr = cf::string("AXTitle");
        if AXUIElementCopyAttributeValue(win.0, attr.0, &mut title) != 0 || title.is_null() {
            return None;
        }
        let title = Owned(title);
        match cf::to_json(title.0) {
            serde_json::Value::String(s) => Some(s),
            _ => None,
        }
    }
}

/// `kCGEventFlagMaskControl`.
const CONTROL: u64 = 0x0004_0000;
/// Virtual key codes for 1…9 and 0.
const DIGITS: [u16; 10] = [18, 19, 20, 21, 23, 22, 26, 28, 25, 29];

fn press_control(key: u16) {
    // SAFETY: plain CoreGraphics event creation and posting; events are released.
    unsafe {
        for down in [true, false] {
            let e = Owned(CGEventCreateKeyboardEvent(std::ptr::null(), key, down));
            if e.0.is_null() {
                return;
            }
            CGEventSetFlags(e.0, CONTROL);
            // kCGHIDEventTap.
            CGEventPost(0, e.0);
        }
    }
}

/// Switches to desktop `n` (1-based, up to 10) with Control-N.
pub fn switch_to(n: usize) -> bool {
    match n.checked_sub(1).and_then(|i| DIGITS.get(i)) {
        Some(&k) => {
            press_control(k);
            true
        }
        None => false,
    }
}

/// Moves one Space right (`true`) or left with Control-arrow.
pub fn switch_by(right: bool) {
    press_control(if right { 124 } else { 123 });
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_spaces() {
        for d in super::spaces() {
            println!("{d:?}");
            if let Some(c) = d.current {
                assert!(d.spaces.iter().any(|(id, _)| *id == c));
            }
        }
    }
}
