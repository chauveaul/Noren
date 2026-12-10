//! On-screen windows (for `fullscreen: "hide"`): bounds, layer and owner from
//! `CGWindowListCopyWindowInfo`. Bounds, layers and pids need no permission (titles would).

use noren_core::geometry::Rect;
use serde_json::Value;

use crate::cf::{self, CFTypeRef, Owned};

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGWindowListCopyWindowInfo(option: u32, relative_to: u32) -> CFTypeRef;
}

const ON_SCREEN_ONLY: u32 = 1;
const EXCLUDE_DESKTOP: u32 = 1 << 4;

/// One on-screen window.
#[derive(Debug, Clone, PartialEq)]
pub struct Window {
    pub pid: i32,
    /// 0 for normal app windows.
    pub layer: i64,
    pub alpha: f64,
    /// Global top-left coordinates, in points.
    pub frame: Rect,
}

fn window(d: &Value) -> Option<Window> {
    let b = d.get("kCGWindowBounds")?;
    let num = |v: &Value, k: &str| v.get(k).and_then(Value::as_f64);
    Some(Window {
        pid: num(d, "kCGWindowOwnerPID")? as i32,
        layer: num(d, "kCGWindowLayer").unwrap_or(0.0) as i64,
        alpha: num(d, "kCGWindowAlpha").unwrap_or(1.0),
        frame: Rect::new(
            num(b, "X")?,
            num(b, "Y")?,
            num(b, "Width")?,
            num(b, "Height")?,
        ),
    })
}

/// The windows on screen now (on the active Space of every display), front to back.
/// Thread-safe.
pub fn on_screen() -> Vec<Window> {
    // SAFETY: returns a +1 CFArray of CFDictionaries (or null), released by `Owned`.
    let list = Owned(unsafe { CGWindowListCopyWindowInfo(ON_SCREEN_ONLY | EXCLUDE_DESKTOP, 0) });
    if list.0.is_null() {
        return vec![];
    }
    // SAFETY: a valid property list.
    match unsafe { cf::to_json(list.0) } {
        Value::Array(items) => items.iter().filter_map(window).collect(),
        _ => vec![],
    }
}

/// Visible normal windows of other processes: what can cover a display.
pub fn app_windows() -> Vec<Rect> {
    let me = std::process::id() as i32;
    on_screen()
        .into_iter()
        .filter(|w| w.layer == 0 && w.alpha > 0.05 && w.pid != me)
        .map(|w| w.frame)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_windows() {
        // CI may have no windows; shapes matter.
        for w in on_screen() {
            assert!(w.frame.w >= 0.0 && w.frame.h >= 0.0, "{w:?}");
        }
        for w in app_windows() {
            println!("app window {w:?}");
        }
    }
}
