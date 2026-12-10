//! M0 spike (NORE-39): list other apps' menu bar extras through Accessibility, match them to
//! their windows, capture their icons, and open their menus.
//!
//! ```text
//! spike-tray list                      # every AXExtrasMenuBar item, with timing (NORE-40)
//! spike-tray capture <dir>             # icon PNG per item via CGWindowListCreateImage (NORE-41)
//! spike-tray press <bundle-id> [n]     # AXPress item n of that app, screenshot, Escape (NORE-42)
//! ```
//!
//! Throwaway code.

use std::ffi::c_void;
use std::process::Command;
use std::ptr;
use std::time::Instant;

use anyhow::{bail, Context, Result};
use core_foundation::array::{CFArray, CFArrayRef};
use core_foundation::base::{CFType, TCFType};
use core_foundation::dictionary::CFDictionary;
use core_foundation::number::CFNumber;
use core_foundation::string::{CFString, CFStringRef};
use core_foundation_sys::base::{CFRelease, CFTypeRef};
use objc2_app_kit::NSWorkspace;

type AXUIElementRef = *const c_void;
type AXError = i32;
type CGWindowID = u32;

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
struct CGPoint {
    x: f64,
    y: f64,
}
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
struct CGSize {
    w: f64,
    h: f64,
}
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
struct CGRect {
    origin: CGPoint,
    size: CGSize,
}

const K_AX_VALUE_CGPOINT: u32 = 1;
const K_AX_VALUE_CGSIZE: u32 = 2;

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXIsProcessTrusted() -> bool;
    fn AXUIElementCreateApplication(pid: i32) -> AXUIElementRef;
    fn AXUIElementCopyAttributeValue(
        e: AXUIElementRef,
        attr: CFStringRef,
        out: *mut CFTypeRef,
    ) -> AXError;
    fn AXUIElementIsAttributeSettable(
        e: AXUIElementRef,
        attr: CFStringRef,
        out: *mut u8,
    ) -> AXError;
    fn AXUIElementPerformAction(e: AXUIElementRef, action: CFStringRef) -> AXError;
    fn AXUIElementSetMessagingTimeout(e: AXUIElementRef, t: f32) -> AXError;
    fn AXValueGetValue(v: CFTypeRef, ty: u32, out: *mut c_void) -> bool;
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGWindowListCopyWindowInfo(option: u32, relative: CGWindowID) -> CFArrayRef;
    // Marked unavailable in the macOS 15 SDK headers; the symbol is still exported.
    fn CGWindowListCreateImage(
        rect: CGRect,
        option: u32,
        window: CGWindowID,
        image_option: u32,
    ) -> *const c_void;
    fn CGImageGetWidth(img: *const c_void) -> usize;
    fn CGImageGetHeight(img: *const c_void) -> usize;
}

const K_CG_WINDOW_LIST_OPTION_INCLUDING_WINDOW: u32 = 1 << 3;
const K_CG_WINDOW_IMAGE_BEST_RESOLUTION: u32 = 1 << 3;
const K_CG_WINDOW_IMAGE_BOUNDS_IGNORE_FRAMING: u32 = 1;

struct Ax(AXUIElementRef);
impl Drop for Ax {
    fn drop(&mut self) {
        // SAFETY: we own a +1 reference.
        unsafe { CFRelease(self.0) };
    }
}

impl Ax {
    fn attr(&self, name: &str) -> Option<CFType> {
        let mut out: CFTypeRef = ptr::null();
        let n = CFString::new(name);
        // SAFETY: valid element and attribute name; `out` receives a +1 reference on success.
        let err =
            unsafe { AXUIElementCopyAttributeValue(self.0, n.as_concrete_TypeRef(), &mut out) };
        // SAFETY: +1 reference from a Copy function.
        (err == 0 && !out.is_null()).then(|| unsafe { CFType::wrap_under_create_rule(out) })
    }
    fn string(&self, name: &str) -> Option<String> {
        self.attr(name)?
            .downcast::<CFString>()
            .map(|s| s.to_string())
    }
    fn children(&self, name: &str) -> Vec<Ax> {
        let Some(v) = self.attr(name) else {
            return vec![];
        };
        let el = Ax({
            let r = v.as_CFTypeRef();
            // SAFETY: keep it alive as an element we own.
            unsafe { core_foundation_sys::base::CFRetain(r) };
            r
        });
        let Some(arr) = el.attr("AXChildren") else {
            return vec![];
        };
        let arr: CFArray<CFType> =
            unsafe { CFArray::wrap_under_get_rule(arr.as_CFTypeRef() as CFArrayRef) };
        arr.iter()
            .map(|c| {
                let r = c.as_CFTypeRef();
                // SAFETY: retain each child we hand out.
                unsafe { core_foundation_sys::base::CFRetain(r) };
                Ax(r)
            })
            .collect()
    }
    /// Direct children of this element.
    fn kids(&self) -> Vec<Ax> {
        let Some(arr) = self.attr("AXChildren") else {
            return vec![];
        };
        let arr: CFArray<CFType> =
            unsafe { CFArray::wrap_under_get_rule(arr.as_CFTypeRef() as CFArrayRef) };
        arr.iter()
            .map(|c| {
                let r = c.as_CFTypeRef();
                // SAFETY: retain each child we hand out.
                unsafe { core_foundation_sys::base::CFRetain(r) };
                Ax(r)
            })
            .collect()
    }

    /// macOS 26+ hosts system extras (Wi-Fi, Sound, Battery, Clock, Control Center) as
    /// `AXGroup/AXHostingView` wrappers around the real `AXMenuBarItem`. Unwrap them.
    fn unwrap_hosting(self) -> Ax {
        if self.string("AXSubrole").as_deref() == Some("AXHostingView") {
            if let Some(inner) = self
                .kids()
                .into_iter()
                .find(|k| k.string("AXRole").as_deref() == Some("AXMenuBarItem"))
            {
                return inner;
            }
        }
        self
    }

    fn frame(&self) -> Option<CGRect> {
        let mut r = CGRect::default();
        let p = self.attr("AXPosition")?;
        let s = self.attr("AXSize")?;
        // SAFETY: AXPosition/AXSize are AXValues of these types.
        unsafe {
            AXValueGetValue(
                p.as_CFTypeRef(),
                K_AX_VALUE_CGPOINT,
                &mut r.origin as *mut _ as *mut c_void,
            );
            AXValueGetValue(
                s.as_CFTypeRef(),
                K_AX_VALUE_CGSIZE,
                &mut r.size as *mut _ as *mut c_void,
            );
        }
        Some(r)
    }
    fn settable(&self, name: &str) -> bool {
        let mut out = 0u8;
        let n = CFString::new(name);
        // SAFETY: valid element and out pointer.
        unsafe {
            AXUIElementIsAttributeSettable(self.0, n.as_concrete_TypeRef(), &mut out) == 0
                && out != 0
        }
    }
    fn perform(&self, action: &str) -> AXError {
        let n = CFString::new(action);
        // SAFETY: valid element and action name.
        unsafe { AXUIElementPerformAction(self.0, n.as_concrete_TypeRef()) }
    }
}

struct Item {
    app: String,
    bundle: String,
    pid: i32,
    index: usize,
    title: String,
    desc: String,
    ident: String,
    frame: CGRect,
    position_settable: bool,
    ax: Ax,
}

fn enumerate() -> (Vec<Item>, f64, usize) {
    let t0 = Instant::now();
    let mut items = Vec::new();
    let apps = NSWorkspace::sharedWorkspace().runningApplications();
    let mut queried = 0;
    for app in apps.iter() {
        let pid = app.processIdentifier();
        if pid <= 0 {
            continue;
        }
        queried += 1;
        // SAFETY: creates a +1 element for that pid.
        let el = Ax(unsafe { AXUIElementCreateApplication(pid) });
        // Short timeout so a hung app can't stall the whole scan.
        unsafe { AXUIElementSetMessagingTimeout(el.0, 0.25) };
        let name = app
            .localizedName()
            .map(|s| s.to_string())
            .unwrap_or_default();
        let bundle = app
            .bundleIdentifier()
            .map(|s| s.to_string())
            .unwrap_or_default();
        for (index, c) in el.children("AXExtrasMenuBar").into_iter().enumerate() {
            let c = c.unwrap_hosting();
            items.push(Item {
                app: name.clone(),
                bundle: bundle.clone(),
                pid,
                index,
                title: c.string("AXTitle").unwrap_or_default(),
                desc: c.string("AXDescription").unwrap_or_default(),
                ident: c.string("AXIdentifier").unwrap_or_default(),
                frame: c.frame().unwrap_or_default(),
                position_settable: c.settable("AXPosition"),
                ax: c,
            });
        }
    }
    (items, t0.elapsed().as_secs_f64() * 1000.0, queried)
}

/// Layer-25 windows (status items) per owner pid, with their bounds.
fn status_windows() -> Vec<(i32, CGWindowID, CGRect, String)> {
    // SAFETY: returns a +1 CFArray of CFDictionary.
    let arr = unsafe { CGWindowListCopyWindowInfo(0, 0) }; // all windows, including off-screen
    let arr: CFArray<CFDictionary<CFString, CFType>> =
        unsafe { CFArray::wrap_under_create_rule(arr) };
    let num = |d: &CFDictionary<CFString, CFType>, k: &str| -> Option<f64> {
        d.find(CFString::new(k))
            .and_then(|v| v.downcast::<CFNumber>())
            .and_then(|n| n.to_f64())
    };
    let mut out = vec![];
    for d in arr.iter() {
        if num(&d, "kCGWindowLayer") != Some(25.0) {
            continue;
        }
        let pid = num(&d, "kCGWindowOwnerPID").unwrap_or(0.0) as i32;
        let id = num(&d, "kCGWindowNumber").unwrap_or(0.0) as CGWindowID;
        let onscreen = d.find(CFString::new("kCGWindowIsOnscreen")).is_some();
        let b = d.find(CFString::new("kCGWindowBounds")).map(|v| unsafe {
            CFDictionary::<CFString, CFType>::wrap_under_get_rule(v.as_CFTypeRef() as _)
        });
        let r = b.map(|b| CGRect {
            origin: CGPoint {
                x: num(&b, "X").unwrap_or(0.0),
                y: num(&b, "Y").unwrap_or(0.0),
            },
            size: CGSize {
                w: num(&b, "Width").unwrap_or(0.0),
                h: num(&b, "Height").unwrap_or(0.0),
            },
        });
        out.push((
            pid,
            id,
            r.unwrap_or_default(),
            if onscreen { "on".into() } else { "off".into() },
        ));
    }
    out
}

fn window_for(
    item: &Item,
    wins: &[(i32, CGWindowID, CGRect, String)],
) -> Option<(CGWindowID, String)> {
    wins.iter()
        .filter(|(pid, ..)| *pid == item.pid)
        .min_by(|a, b| {
            let d = |r: &CGRect| {
                (r.origin.x - item.frame.origin.x).abs() + (r.origin.y - item.frame.origin.y).abs()
            };
            d(&a.2).total_cmp(&d(&b.2))
        })
        .filter(|(_, _, r, _)| {
            (r.origin.x - item.frame.origin.x).abs() < 2.0
                && (r.size.w - item.frame.size.w).abs() < 2.0
        })
        .map(|(_, id, _, on)| (*id, on.clone()))
}

fn main() -> Result<()> {
    // SAFETY: no preconditions.
    if !unsafe { AXIsProcessTrusted() } {
        bail!("Accessibility permission is required (System Settings → Privacy & Security → Accessibility)");
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("list") | None => {
            let (items, ms, n) = enumerate();
            let wins = status_windows();
            println!(
                "scanned {n} apps in {ms:.1} ms, {} status items, {} layer-25 windows",
                items.len(),
                wins.len()
            );
            println!("app\tbundle\t#\ttitle\tdescription\tidentifier\tx\ty\tw\th\tAXPosition settable\twindow");
            for i in &items {
                let w = window_for(i, &wins)
                    .map(|(id, on)| format!("{id} ({on})"))
                    .unwrap_or("-".into());
                println!(
                    "{}\t{}\t{}\t{}\t{}\t{}\t{:.0}\t{:.0}\t{:.0}\t{:.0}\t{}\t{}",
                    i.app,
                    i.bundle,
                    i.index,
                    i.title,
                    i.desc,
                    i.ident,
                    i.frame.origin.x,
                    i.frame.origin.y,
                    i.frame.size.w,
                    i.frame.size.h,
                    i.position_settable,
                    w
                );
            }
            Ok(())
        }
        Some("capture") => {
            let dir = args.get(1).context("capture <dir>")?;
            std::fs::create_dir_all(dir)?;
            let (items, ..) = enumerate();
            let wins = status_windows();
            let (mut ok, mut empty) = (0, 0);
            for i in &items {
                let Some((id, on)) = window_for(i, &wins) else {
                    continue;
                };
                let t0 = Instant::now();
                // SAFETY: plain CoreGraphics call; returns a +1 CGImage or null.
                let img = unsafe {
                    CGWindowListCreateImage(
                        CGRect::default(), // CGRectNull would be better; zero rect + including-window = window bounds
                        K_CG_WINDOW_LIST_OPTION_INCLUDING_WINDOW,
                        id,
                        K_CG_WINDOW_IMAGE_BEST_RESOLUTION | K_CG_WINDOW_IMAGE_BOUNDS_IGNORE_FRAMING,
                    )
                };
                let us = t0.elapsed().as_micros();
                if img.is_null() {
                    empty += 1;
                    println!(
                        "{}#{} window {id} ({on}): CGWindowListCreateImage -> null ({us} µs)",
                        i.bundle, i.index
                    );
                } else {
                    // SAFETY: valid CGImage.
                    let (w, h) = unsafe { (CGImageGetWidth(img), CGImageGetHeight(img)) };
                    unsafe { CFRelease(img) };
                    ok += 1;
                    println!(
                        "{}#{} window {id} ({on}): {w}x{h} px in {us} µs",
                        i.bundle, i.index
                    );
                }
                // The CLI path (ScreenCaptureKit under the hood) for a PNG we can look at.
                let path = format!("{dir}/{}-{}.png", i.bundle.replace('.', "_"), i.index);
                let _ = Command::new("screencapture")
                    .args(["-x", "-o", &format!("-l{id}"), &path])
                    .status();
            }
            println!("CGWindowListCreateImage: {ok} images, {empty} null");
            Ok(())
        }
        Some("press") => {
            let bundle = args.get(1).context("press <bundle-id> [index]")?;
            let index: usize = args.get(2).map(|s| s.parse()).transpose()?.unwrap_or(0);
            let (items, ..) = enumerate();
            let item = items
                .iter()
                .find(|i| &i.bundle == bundle && i.index == index)
                .context("no such item")?;
            let t0 = Instant::now();
            let err = item.ax.perform("AXPress");
            println!(
                "AXPress -> {err} in {:.1} ms",
                t0.elapsed().as_secs_f64() * 1000.0
            );
            std::thread::sleep(std::time::Duration::from_millis(700));
            if let Some(out) = args.get(3) {
                let _ = Command::new("screencapture")
                    .args(["-x", "-R0,0,1800,500", out])
                    .status();
            }
            // Close whatever opened.
            let _ = Command::new("osascript")
                .args(["-e", "tell application \"System Events\" to key code 53"])
                .status();
            Ok(())
        }
        Some(other) => bail!("unknown command {other}"),
    }
}
