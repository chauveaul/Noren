//! Menu-bar extras (NORE-366, see `docs/spikes/tray.md`): enumerate other apps' status items
//! through Accessibility, capture the composited menu bar with ScreenCaptureKit, and press
//! items. Blocking calls: run them on a worker thread.

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::mpsc;
use std::sync::Mutex;
use std::time::Duration;

use block2::RcBlock;
use objc2::msg_send;
use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyClass, AnyObject};
use objc2_app_kit::NSWorkspace;
use objc2_core_foundation::CGRect;
use objc2_foundation::{NSArray, NSString};

use crate::cf::{self, CFTypeRef, Owned};

type AxRef = CFTypeRef;

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXIsProcessTrustedWithOptions(options: CFTypeRef) -> u8;
    fn AXUIElementCreateApplication(pid: i32) -> AxRef;
    fn AXUIElementCopyAttributeValue(e: AxRef, attr: CFTypeRef, out: *mut CFTypeRef) -> i32;
    fn AXUIElementPerformAction(e: AxRef, action: CFTypeRef) -> i32;
    fn AXUIElementSetMessagingTimeout(e: AxRef, t: f32) -> i32;
    fn AXValueGetValue(v: CFTypeRef, ty: u32, out: *mut c_void) -> u8;
    static kAXTrustedCheckOptionPrompt: CFTypeRef;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRetain(cf: CFTypeRef) -> CFTypeRef;
    fn CFGetTypeID(cf: CFTypeRef) -> usize;
    fn CFStringGetTypeID() -> usize;
    fn CFDictionaryCreate(
        alloc: CFTypeRef,
        keys: *const CFTypeRef,
        values: *const CFTypeRef,
        n: isize,
        key_cb: *const c_void,
        value_cb: *const c_void,
    ) -> CFTypeRef;
    fn CFURLCreateFromFileSystemRepresentation(
        alloc: CFTypeRef,
        buf: *const u8,
        len: isize,
        dir: u8,
    ) -> CFTypeRef;
    static kCFBooleanTrue: CFTypeRef;
    static kCFBooleanFalse: CFTypeRef;
    static kCFTypeDictionaryKeyCallBacks: c_void;
    static kCFTypeDictionaryValueCallBacks: c_void;
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGPreflightScreenCaptureAccess() -> bool;
    fn CGRequestScreenCaptureAccess() -> bool;
    fn CGColorSpaceCreateDeviceRGB() -> CFTypeRef;
    fn CGBitmapContextCreate(
        data: *mut c_void,
        w: usize,
        h: usize,
        bits: usize,
        row: usize,
        cs: CFTypeRef,
        info: u32,
    ) -> CFTypeRef;
    fn CGBitmapContextCreateImage(ctx: CFTypeRef) -> CFTypeRef;
    fn CGContextDrawImage(ctx: CFTypeRef, rect: CGRect, img: CFTypeRef);
    fn CGImageGetWidth(img: CFTypeRef) -> usize;
    fn CGImageGetHeight(img: CFTypeRef) -> usize;
}

#[link(name = "ImageIO", kind = "framework")]
extern "C" {
    fn CGImageDestinationCreateWithURL(
        url: CFTypeRef,
        ty: CFTypeRef,
        count: usize,
        opts: CFTypeRef,
    ) -> CFTypeRef;
    fn CGImageDestinationAddImage(dest: CFTypeRef, img: CFTypeRef, props: CFTypeRef);
    fn CGImageDestinationFinalize(dest: CFTypeRef) -> bool;
}

// Loads the framework so its classes resolve.
#[link(name = "ScreenCaptureKit", kind = "framework")]
extern "C" {}

/// Premultiplied RGBA, 8 bits per channel, rows top to bottom.
const RGBA: u32 = 1 | (4 << 12);
const AX_POINT: u32 = 1;
const AX_SIZE: u32 = 2;

/// Accessibility (enumerate and press items); `prompt` shows the system dialog once.
pub fn accessibility(prompt: bool) -> bool {
    // SAFETY: a one-entry CF dictionary of CF constants, released after the call.
    unsafe {
        let key = kAXTrustedCheckOptionPrompt;
        let val = if prompt {
            kCFBooleanTrue
        } else {
            kCFBooleanFalse
        };
        let opts = Owned(CFDictionaryCreate(
            std::ptr::null(),
            &key,
            &val,
            1,
            (&raw const kCFTypeDictionaryKeyCallBacks).cast(),
            (&raw const kCFTypeDictionaryValueCallBacks).cast(),
        ));
        AXIsProcessTrustedWithOptions(opts.0) != 0
    }
}

/// Screen Recording (item icons); `request` shows the system dialog once.
pub fn screen_recording(request: bool) -> bool {
    // SAFETY: plain CoreGraphics calls.
    unsafe {
        if CGPreflightScreenCaptureAccess() {
            return true;
        }
        request && CGRequestScreenCaptureAccess()
    }
}

/// A rectangle in global points, top-left origin.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub fn overlap_x(&self, o: &Rect) -> f64 {
        (self.x + self.w).min(o.x + o.w) - self.x.max(o.x)
    }
}

/// One status item (or, with `role` `AXButton`, macOS's "Show Hidden Menu Bar Items"
/// chevron).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Extra {
    /// `bundle#index`, or `bundle#identifier` when the item has one.
    pub key: String,
    pub bundle: String,
    pub app: String,
    pub pid: i32,
    pub index: usize,
    pub role: String,
    pub title: String,
    pub description: String,
    pub identifier: String,
    pub frame: Rect,
}

struct Ax(AxRef);

// SAFETY: AXUIElements are CF objects, safe to use from any thread.
unsafe impl Send for Ax {}

impl Drop for Ax {
    fn drop(&mut self) {
        // SAFETY: we own one reference.
        unsafe { cf::CFRelease(self.0) };
    }
}

impl Ax {
    fn attr(&self, name: &str) -> Option<Owned> {
        self.attr_or_error(name).ok()
    }

    /// The attribute, or the AXError (0 with no value).
    fn attr_or_error(&self, name: &str) -> Result<Owned, i32> {
        let n = cf::string(name);
        let mut out: CFTypeRef = std::ptr::null();
        // SAFETY: valid element and name; `out` gets a +1 reference on success.
        let err = unsafe { AXUIElementCopyAttributeValue(self.0, n.0, &mut out) };
        if err == 0 && !out.is_null() {
            Ok(Owned(out))
        } else {
            Err(err)
        }
    }

    fn string(&self, name: &str) -> String {
        match self.attr(name) {
            // SAFETY: checked to be a CFString.
            Some(v) if unsafe { CFGetTypeID(v.0) == CFStringGetTypeID() } => unsafe {
                cf::to_string(v.0)
            },
            _ => String::new(),
        }
    }

    fn children(&self) -> Vec<Ax> {
        let Some(arr) = self.attr("AXChildren") else {
            return vec![];
        };
        // SAFETY: AXChildren is a CFArray of elements; each one is retained for the Ax.
        unsafe { cf::array_items(arr.0) }
            .into_iter()
            .map(|c| Ax(unsafe { CFRetain(c) }))
            .collect()
    }

    fn element(&self, name: &str) -> Result<Ax, i32> {
        let v = self.attr_or_error(name)?;
        let ax = Ax(v.0);
        std::mem::forget(v);
        Ok(ax)
    }

    fn frame(&self) -> Rect {
        let mut p = [0f64; 2];
        let mut s = [0f64; 2];
        // SAFETY: AXPosition/AXSize are AXValues holding a CGPoint/CGSize.
        unsafe {
            if let Some(v) = self.attr("AXPosition") {
                AXValueGetValue(v.0, AX_POINT, p.as_mut_ptr().cast());
            }
            if let Some(v) = self.attr("AXSize") {
                AXValueGetValue(v.0, AX_SIZE, s.as_mut_ptr().cast());
            }
        }
        Rect {
            x: p[0],
            y: p[1],
            w: s[0],
            h: s[1],
        }
    }

    /// macOS 26+ wraps system items in `AXGroup/AXHostingView`; the real item is inside.
    fn unwrap_hosting(self) -> Ax {
        if self.string("AXSubrole") == "AXHostingView" {
            if let Some(inner) = self
                .children()
                .into_iter()
                .find(|k| k.string("AXRole") == "AXMenuBarItem")
            {
                return inner;
            }
        }
        self
    }
}

/// The elements of the last scan, by key, for [`press`].
static ELEMENTS: Mutex<Option<HashMap<String, (i32, Ax)>>> = Mutex::new(None);

/// A running app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct App {
    pub pid: i32,
    pub bundle: String,
    pub name: String,
}

pub fn running_apps() -> Vec<App> {
    NSWorkspace::sharedWorkspace()
        .runningApplications()
        .iter()
        .filter(|a| a.processIdentifier() > 0)
        .map(|a| App {
            pid: a.processIdentifier(),
            bundle: a
                .bundleIdentifier()
                .map(|s| s.to_string())
                .unwrap_or_default(),
            name: a.localizedName().map(|s| s.to_string()).unwrap_or_default(),
        })
        .collect()
}

/// `kAXErrorCannotComplete`: the app didn't answer in time (busy, or tracking a menu).
const AX_CANNOT_COMPLETE: i32 = -25204;

/// `app`'s status items (and remembers them for [`press`]). Up to `timeout` per AX message.
/// `None` when the app didn't answer in time: that says nothing about its items.
pub fn extras_of(app: &App, timeout: f32) -> Option<Vec<Extra>> {
    // SAFETY: a +1 element for that pid.
    let el = Ax(unsafe { AXUIElementCreateApplication(app.pid) });
    // SAFETY: a valid element.
    unsafe { AXUIElementSetMessagingTimeout(el.0, timeout) };
    let mut out = vec![];
    let mut keep = vec![];
    let bar = match el.element("AXExtrasMenuBar") {
        Ok(ax) => Some(ax),
        Err(AX_CANNOT_COMPLETE) => return None,
        Err(_) => None,
    };
    if let Some(bar) = bar {
        let children = match bar.attr_or_error("AXChildren") {
            Err(AX_CANNOT_COMPLETE) => return None,
            _ => bar.children(),
        };
        for (index, c) in children.into_iter().enumerate() {
            let c = c.unwrap_hosting();
            let identifier = c.string("AXIdentifier");
            let bundle = if app.bundle.is_empty() {
                app.name.clone()
            } else {
                app.bundle.clone()
            };
            let key = if identifier.is_empty() {
                format!("{bundle}#{index}")
            } else {
                format!("{bundle}#{identifier}")
            };
            out.push(Extra {
                key: key.clone(),
                bundle,
                app: app.name.clone(),
                pid: app.pid,
                index,
                role: c.string("AXRole"),
                title: c.string("AXTitle"),
                description: c.string("AXDescription"),
                identifier,
                frame: c.frame(),
            });
            keep.push((key, c));
        }
    }
    let mut map = ELEMENTS.lock().unwrap_or_else(|e| e.into_inner());
    let map = map.get_or_insert_with(HashMap::new);
    map.retain(|_, (pid, _)| *pid != app.pid);
    for (k, ax) in keep {
        map.insert(k, (app.pid, ax));
    }
    Some(out)
}

/// Drops the remembered elements of apps that quit.
pub fn forget(pid: i32) {
    if let Some(m) = ELEMENTS.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        m.retain(|_, (p, _)| *p != pid);
    }
}

/// Clicks an item: `AXPress`, or `AXShowMenu` for `menu`. The app opens its menu under the
/// item's real position in the system menu bar. Blocks until the menu closes or a short
/// timeout (the app stops answering while its menu tracks), so run it on its own thread.
pub fn press(key: &str, menu: bool) -> bool {
    let el = {
        let map = ELEMENTS.lock().unwrap_or_else(|e| e.into_inner());
        let Some((_, ax)) = map.as_ref().and_then(|m| m.get(key)) else {
            return false;
        };
        // SAFETY: retained for the Ax we hand to the call below.
        Ax(unsafe { CFRetain(ax.0) })
    };
    let action = cf::string(if menu { "AXShowMenu" } else { "AXPress" });
    // SAFETY: a valid element and action name.
    let err = unsafe {
        AXUIElementSetMessagingTimeout(el.0, 0.3);
        AXUIElementPerformAction(el.0, action.0)
    };
    // -25204 (cannot complete) is the normal outcome: the app is busy tracking its menu.
    err == 0 || err == -25204
}

/// A capture of the composited menu bar: premultiplied RGBA pixels.
#[derive(Debug, Clone, Default)]
pub struct Shot {
    pub rgba: Vec<u8>,
    pub width: usize,
    pub height: usize,
    /// Where the window is, in global points.
    pub frame: Rect,
}

impl Shot {
    /// The pixels under `r` (global points), as (rgba, width, height).
    pub fn crop(&self, r: &Rect) -> Option<(Vec<u8>, usize, usize)> {
        if self.frame.w <= 0.0 || self.width == 0 {
            return None;
        }
        let s = self.width as f64 / self.frame.w;
        let x0 = ((r.x - self.frame.x) * s).round().max(0.0) as usize;
        let x1 = (((r.x + r.w) - self.frame.x) * s)
            .round()
            .min(self.width as f64) as usize;
        let y0 = ((r.y - self.frame.y) * s).round().max(0.0) as usize;
        let y1 = (((r.y + r.h) - self.frame.y) * s)
            .round()
            .min(self.height as f64) as usize;
        if x1 <= x0 || y1 <= y0 {
            return None;
        }
        let (w, h) = (x1 - x0, y1 - y0);
        let mut out = Vec::with_capacity(w * h * 4);
        for y in y0..y1 {
            let row = (y * self.width + x0) * 4;
            out.extend_from_slice(&self.rgba[row..row + w * 4]);
        }
        Some((out, w, h))
    }
}

fn wait<T>(rx: mpsc::Receiver<T>) -> Option<T> {
    rx.recv_timeout(Duration::from_secs(3)).ok()
}

/// Wraps a retained `*mut AnyObject` for sending out of a completion handler.
struct SendObj(Option<Retained<AnyObject>>);
// SAFETY: ScreenCaptureKit's results are immutable and usable from any thread.
unsafe impl Send for SendObj {}

/// Menu-bar windows (`SCWindow`s at most 50 points tall) owned by `com.apple.MenuBarAgent`,
/// widest first. (WindowServer's own ownerless copies never answer a capture.)
fn menu_bar_windows() -> Vec<(Retained<AnyObject>, Rect, isize, String)> {
    let Some(cls) = AnyClass::get(c"SCShareableContent") else {
        return vec![];
    };
    let (tx, rx) = mpsc::channel();
    let block = RcBlock::new(move |content: *mut AnyObject, _err: *mut AnyObject| {
        // SAFETY: the handler's content argument, retained to outlive the block.
        let _ = tx.send(SendObj(unsafe { Retained::retain(content) }));
    });
    // SAFETY: a documented class method with a (SCShareableContent?, NSError?) handler.
    unsafe {
        let _: () = msg_send![cls, getShareableContentExcludingDesktopWindows: false,
            onScreenWindowsOnly: false, completionHandler: &*block];
    }
    let Some(SendObj(Some(content))) = wait(rx) else {
        return vec![];
    };
    // SAFETY: SCShareableContent.windows is an NSArray<SCWindow>.
    let windows: Retained<NSArray<AnyObject>> = unsafe { msg_send![&content, windows] };
    let mut out = vec![];
    for w in windows.iter() {
        // SAFETY: SCWindow properties.
        let (frame, layer, owner): (CGRect, isize, String) = unsafe {
            let frame: CGRect = msg_send![&*w, frame];
            let layer: isize = msg_send![&*w, windowLayer];
            let app: Option<Retained<AnyObject>> = msg_send![&*w, owningApplication];
            let owner = app
                .and_then(|a| {
                    let b: Option<Retained<NSString>> = msg_send![&a, bundleIdentifier];
                    b
                })
                .map(|s| s.to_string())
                .unwrap_or_default();
            (frame, layer, owner)
        };
        let r = Rect {
            x: frame.origin.x,
            y: frame.origin.y,
            w: frame.size.width,
            h: frame.size.height,
        };
        if r.h > 0.0 && r.h <= 50.0 && r.w >= 200.0 && owner == "com.apple.MenuBarAgent" {
            out.push((w.clone(), r, layer, owner));
        }
    }
    out.sort_by(|a, b| b.1.w.total_cmp(&a.1.w));
    out
}

fn capture_window(window: &AnyObject, frame: Rect, scale: f64) -> Option<Shot> {
    let filter_cls = AnyClass::get(c"SCContentFilter")?;
    let config_cls = AnyClass::get(c"SCStreamConfiguration")?;
    let shots = AnyClass::get(c"SCScreenshotManager")?;
    let (pw, ph) = ((frame.w * scale) as usize, (frame.h * scale) as usize);
    let (tx, rx) = mpsc::channel::<usize>();
    let block = RcBlock::new(move |img: *const c_void, _err: *mut AnyObject| {
        if !img.is_null() {
            // SAFETY: retain the handler's CGImage to outlive the block.
            let _ = tx.send(unsafe { CFRetain(img) } as usize);
        }
    });
    // SAFETY: documented ScreenCaptureKit initializers, setters and class method.
    unsafe {
        let a: Allocated<AnyObject> = msg_send![filter_cls, alloc];
        let filter: Option<Retained<AnyObject>> =
            msg_send![a, initWithDesktopIndependentWindow: window];
        let filter = filter?;
        let config: Retained<AnyObject> = msg_send![config_cls, new];
        let _: () = msg_send![&config, setWidth: pw];
        let _: () = msg_send![&config, setHeight: ph];
        let _: () = msg_send![&config, setShowsCursor: false];
        let _: () = msg_send![&config, setIgnoreShadowsSingleWindow: true];
        let _: () = msg_send![shots, captureImageWithFilter: &*filter,
            configuration: &*config, completionHandler: &*block];
    }
    let img = Owned(wait(rx)? as CFTypeRef);
    // SAFETY: a valid CGImage drawn into a bitmap context over our own buffer.
    unsafe {
        let (w, h) = (CGImageGetWidth(img.0), CGImageGetHeight(img.0));
        let mut rgba = vec![0u8; w * h * 4];
        let cs = Owned(CGColorSpaceCreateDeviceRGB());
        let ctx = Owned(CGBitmapContextCreate(
            rgba.as_mut_ptr().cast(),
            w,
            h,
            8,
            w * 4,
            cs.0,
            RGBA,
        ));
        if ctx.0.is_null() {
            return None;
        }
        CGContextDrawImage(
            ctx.0,
            CGRect::new(
                Default::default(),
                objc2_core_foundation::CGSize::new(w as f64, h as f64),
            ),
            img.0,
        );
        drop(ctx);
        Some(Shot {
            rgba,
            width: w,
            height: h,
            frame,
        })
    }
}

/// The window [`capture_menu_bar`] picked last time.
static PICKED: Mutex<Option<u32>> = Mutex::new(None);

fn window_id(w: &AnyObject) -> u32 {
    // SAFETY: SCWindow.windowID.
    unsafe { msg_send![w, windowID] }
}

/// Captures the composited menu bar (it's rendered even while auto-hidden). MenuBarAgent keeps
/// several full-width copies, some stale: the first time (or with `rescore`) every one covering
/// the most `items` is captured and the one with the most drawn pixels inside them is kept;
/// afterwards only that window is captured. Needs Screen Recording.
pub fn capture_menu_bar(items: &[Rect], scale: f64, rescore: bool) -> Option<Shot> {
    let wins = menu_bar_windows();
    let picked = *PICKED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(id) = picked.filter(|_| !rescore) {
        if let Some((w, r, ..)) = wins.iter().find(|w| window_id(&w.0) == id) {
            if let Some(s) = capture_window(w, *r, scale) {
                return Some(s);
            }
        }
    }
    let covered = |r: &Rect| items.iter().filter(|i| i.overlap_x(r) >= i.w * 0.9).count();
    let best = wins.iter().map(|w| covered(&w.1)).max()?;
    let ink = |s: &Shot| -> usize {
        items
            .iter()
            .filter_map(|i| s.crop(i))
            .map(|(px, ..)| px.chunks_exact(4).filter(|p| p[3] > 32).count())
            .sum()
    };
    let (id, shot) = wins
        .iter()
        .filter(|w| covered(&w.1) == best)
        .filter_map(|(w, r, ..)| Some((window_id(w), capture_window(w, *r, scale)?)))
        .max_by_key(|(_, s)| ink(s))?;
    *PICKED.lock().unwrap_or_else(|e| e.into_inner()) = Some(id);
    Some(shot)
}

/// Writes premultiplied RGBA as a PNG.
pub fn write_png(path: &std::path::Path, rgba: &mut [u8], w: usize, h: usize) -> bool {
    use std::os::unix::ffi::OsStrExt;
    if rgba.len() != w * h * 4 || w == 0 || h == 0 {
        return false;
    }
    let bytes = path.as_os_str().as_bytes();
    // SAFETY: a bitmap context over the caller's buffer, an image from it, and an ImageIO
    // destination at a file URL; all owned and released here.
    unsafe {
        let cs = Owned(CGColorSpaceCreateDeviceRGB());
        let ctx = Owned(CGBitmapContextCreate(
            rgba.as_mut_ptr().cast(),
            w,
            h,
            8,
            w * 4,
            cs.0,
            RGBA,
        ));
        if ctx.0.is_null() {
            return false;
        }
        let img = Owned(CGBitmapContextCreateImage(ctx.0));
        let url = Owned(CFURLCreateFromFileSystemRepresentation(
            std::ptr::null(),
            bytes.as_ptr(),
            bytes.len() as isize,
            0,
        ));
        let ty = cf::string("public.png");
        let dest = Owned(CGImageDestinationCreateWithURL(
            url.0,
            ty.0,
            1,
            std::ptr::null(),
        ));
        if dest.0.is_null() || img.0.is_null() {
            return false;
        }
        CGImageDestinationAddImage(dest.0, img.0, std::ptr::null());
        CGImageDestinationFinalize(dest.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crops_by_points() {
        let shot = Shot {
            rgba: (0..8 * 2 * 4).map(|i| i as u8).collect(),
            width: 8,
            height: 2,
            frame: Rect {
                x: 100.0,
                y: 0.0,
                w: 4.0,
                h: 1.0,
            },
        };
        let (px, w, h) = shot
            .crop(&Rect {
                x: 101.0,
                y: 0.0,
                w: 2.0,
                h: 1.0,
            })
            .unwrap();
        assert_eq!((w, h), (4, 2));
        assert_eq!(&px[..4], &[8, 9, 10, 11]);
        assert!(shot
            .crop(&Rect {
                x: 0.0,
                y: 0.0,
                w: 2.0,
                h: 1.0
            })
            .is_none());
    }

    /// `cargo test -p noren-macos tray::tests::live -- --ignored --nocapture`
    #[test]
    #[ignore = "needs Accessibility and Screen Recording"]
    fn live() {
        // SAFETY: connects this test process to the WindowServer, as the bar's app does.
        let _: Option<Retained<AnyObject>> =
            unsafe { msg_send![AnyClass::get(c"NSApplication").unwrap(), sharedApplication] };
        println!("ax {} sr {}", accessibility(false), screen_recording(false));
        let mut items = vec![];
        for app in running_apps() {
            for e in extras_of(&app, 0.25).unwrap_or_default() {
                println!(
                    "{:<50} {:<12} {:?} {:?}",
                    e.key, e.role, e.frame, e.description
                );
                items.push(e.frame);
            }
        }
        let t = std::time::Instant::now();
        capture_menu_bar(&items, 2.0, false);
        println!("scored in {:?}", t.elapsed());
        let t = std::time::Instant::now();
        let shot = capture_menu_bar(&items, 2.0, false);
        println!("cached in {:?}", t.elapsed());
        if let Some(mut s) = shot {
            println!("shot {:?} {}x{}", s.frame, s.width, s.height);
            let (w, h) = (s.width, s.height);
            write_png(
                std::path::Path::new("/tmp/noren-tray-shot.png"),
                &mut s.rgba,
                w,
                h,
            );
        }
    }
}
