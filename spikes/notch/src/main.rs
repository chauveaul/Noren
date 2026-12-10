//! M0 spike (NORE-26): where can a bar live at the top of a notched display?
//!
//! ```text
//! spike-notch screens                       # JSON dump of every NSScreen + menu bar settings
//! spike-notch panel [--level N] [--mode overlay|below] [--notch split|ignore]
//!                   [--height H] [--secs S] [--shot out.png] [--hover] [--behavior B]
//! ```
//!
//! `panel` shows a bar on every screen, optionally screenshots the top strip of the main
//! display, and with `--hover` moves the pointer to the top edge first so an auto-hidden system
//! menu bar slides in (then puts the pointer back).
//!
//! Throwaway code: it favors short over robust.

use std::process::Command;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSColor, NSPanel, NSScreen,
    NSView, NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_graphics::{CGColor, CGEvent, CGEventTapLocation, CGEventType, CGMouseButton};
use objc2_foundation::{NSDate, NSPoint, NSRect, NSRunLoop, NSSize, NSString, NSUserDefaults};
use objc2_quartz_core::{CALayer, CATextLayer, CATransaction};
use serde_json::json;

#[derive(Debug, Clone)]
struct Opts {
    level: isize,
    mode: String,
    notch: String,
    height: Option<f64>,
    secs: f64,
    shot: Option<String>,
    hover: bool,
    behavior: String,
    /// Space kept free on each side of the notch, for notch overlays such as VibeNotch (whose
    /// "live" ears are 74 pt wide). 0 cuts the segments exactly at the notch edges.
    notch_margin: f64,
    /// Upper bound on each split segment's width; `None` lets them run to the screen edge.
    max_segment: Option<f64>,
    /// Put a window of our own into a fullscreen Space and screenshot that Space.
    fullscreen: bool,
    /// Open Mission Control and screenshot it.
    mission_control: bool,
}

fn main() -> Result<()> {
    let mtm = MainThreadMarker::new().context("must run on the main thread")?;
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    // SAFETY: called once on the main thread before any window is shown.
    app.finishLaunching();

    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("screens") | None => {
            println!("{}", serde_json::to_string_pretty(&screens_json(mtm))?);
            Ok(())
        }
        Some("panel") => panel(mtm, parse_opts(&args[1..])?),
        Some(other) => bail!("unknown command {other}"),
    }
}

fn parse_opts(args: &[String]) -> Result<Opts> {
    let mut o = Opts {
        level: 25,
        mode: "overlay".into(),
        notch: "split".into(),
        height: None,
        secs: 3.0,
        shot: None,
        hover: false,
        behavior: "join-all,stationary,full-screen-aux".into(),
        notch_margin: 80.0,
        max_segment: None,
        fullscreen: false,
        mission_control: false,
    };
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut val = || it.next().cloned().context("missing value");
        match a.as_str() {
            "--level" => o.level = val()?.parse()?,
            "--mode" => o.mode = val()?,
            "--notch" => o.notch = val()?,
            "--height" => o.height = Some(val()?.parse()?),
            "--secs" => o.secs = val()?.parse()?,
            "--shot" => o.shot = Some(val()?),
            "--behavior" => o.behavior = val()?,
            "--hover" => o.hover = true,
            "--fullscreen" => o.fullscreen = true,
            "--mission-control" => o.mission_control = true,
            "--notch-margin" => o.notch_margin = val()?.parse()?,
            "--max-segment" => o.max_segment = Some(val()?.parse()?),
            _ => bail!("unknown flag {a}"),
        }
    }
    Ok(o)
}

fn rect_json(r: NSRect) -> serde_json::Value {
    json!({"x": r.origin.x, "y": r.origin.y, "w": r.size.width, "h": r.size.height})
}

fn screens_json(mtm: MainThreadMarker) -> serde_json::Value {
    let screens: Vec<_> = NSScreen::screens(mtm)
        .iter()
        .map(|s| {
            let f = s.frame();
            let v = s.visibleFrame();
            let inset = s.safeAreaInsets();
            json!({
                "name": s.localizedName().to_string(),
                "display_id": s.CGDirectDisplayID(),
                "scale": s.backingScaleFactor(),
                "frame": rect_json(f),
                "visible_frame": rect_json(v),
                "menu_bar_gap_top": (f.origin.y + f.size.height) - (v.origin.y + v.size.height),
                "safe_area_insets": {"top": inset.top, "left": inset.left, "bottom": inset.bottom, "right": inset.right},
                "aux_top_left": rect_json(s.auxiliaryTopLeftArea()),
                "aux_top_right": rect_json(s.auxiliaryTopRightArea()),
                "notch": notch_rect(&s).map(rect_json),
                "max_fps": s.maximumFramesPerSecond(),
            })
        })
        .collect();
    let defaults = NSUserDefaults::standardUserDefaults();
    let get = |k: &str| {
        defaults
            .objectForKey(&NSString::from_str(k))
            .map(|o| format!("{o:?}"))
    };
    json!({
        "screens": screens,
        "menu_bar_prefs": {
            "_HIHideMenuBar": get("_HIHideMenuBar"),
            "AppleMenuBarVisibleInFullscreen": get("AppleMenuBarVisibleInFullscreen"),
        }
    })
}

/// The notch (camera housing) in screen coordinates: the gap between the two auxiliary areas.
fn notch_rect(s: &NSScreen) -> Option<NSRect> {
    let l = s.auxiliaryTopLeftArea();
    let r = s.auxiliaryTopRightArea();
    if l.size.width <= 0.0 || r.size.width <= 0.0 {
        return None;
    }
    let x0 = l.origin.x + l.size.width;
    let x1 = r.origin.x;
    (x1 > x0).then(|| {
        NSRect::new(
            NSPoint::new(x0, l.origin.y),
            NSSize::new(x1 - x0, l.size.height),
        )
    })
}

fn color(r: f64, g: f64, b: f64, a: f64) -> objc2_core_foundation::CFRetained<CGColor> {
    CGColor::new_srgb(r, g, b, a)
}

fn behavior(spec: &str) -> NSWindowCollectionBehavior {
    let mut b = NSWindowCollectionBehavior::empty();
    for part in spec.split(',') {
        b |= match part.trim() {
            "join-all" => NSWindowCollectionBehavior::CanJoinAllSpaces,
            "stationary" => NSWindowCollectionBehavior::Stationary,
            "full-screen-aux" => NSWindowCollectionBehavior::FullScreenAuxiliary,
            "ignores-cycle" => NSWindowCollectionBehavior::IgnoresCycle,
            "move-to-active" => NSWindowCollectionBehavior::MoveToActiveSpace,
            "" | "none" => NSWindowCollectionBehavior::empty(),
            other => panic!("unknown behavior {other}"),
        };
    }
    b
}

struct Bar {
    panel: Retained<NSPanel>,
}

fn make_bar(mtm: MainThreadMarker, screen: &NSScreen, o: &Opts) -> Bar {
    let f = screen.frame();
    let v = screen.visibleFrame();
    let inset_top = screen.safeAreaInsets().top;
    // Menu bar strip height: the notch height on notched screens, else the visibleFrame gap,
    // else the classic 24 pt.
    let strip = if inset_top > 0.0 {
        inset_top
    } else {
        let gap = (f.origin.y + f.size.height) - (v.origin.y + v.size.height);
        if gap > 0.0 {
            gap
        } else {
            24.0
        }
    };
    let h = o.height.unwrap_or(strip);
    let top = f.origin.y + f.size.height;
    let y = match o.mode.as_str() {
        "below" => top - strip - h,
        _ => top - h, // overlay / replace
    };
    let rect = NSRect::new(NSPoint::new(f.origin.x, y), NSSize::new(f.size.width, h));

    let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
        NSPanel::alloc(mtm),
        rect,
        NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel,
        NSBackingStoreType::Buffered,
        false,
    );
    panel.setOpaque(false);
    panel.setBackgroundColor(Some(&NSColor::clearColor()));
    panel.setHasShadow(false);
    // Order matters: setFloatingPanel(true) resets the level to NSFloatingWindowLevel (3).
    panel.setFloatingPanel(true);
    panel.setLevel(o.level);
    panel.setCollectionBehavior(behavior(&o.behavior));
    panel.setHidesOnDeactivate(false);
    // SAFETY: we keep our own strong reference; AppKit must not release it on close.
    unsafe { panel.setReleasedWhenClosed(false) };

    let view = NSView::initWithFrame(
        NSView::alloc(mtm),
        NSRect::new(NSPoint::new(0.0, 0.0), rect.size),
    );
    view.setWantsLayer(true);
    let root = view.layer().expect("layer-backed view");
    root.setGeometryFlipped(true);

    let scale = screen.backingScaleFactor();
    let segments: Vec<(f64, f64, &str)> = match (o.notch.as_str(), notch_rect(screen)) {
        ("split", Some(n)) => {
            let nx0 = (n.origin.x - f.origin.x - o.notch_margin).max(0.0);
            let nx1 = (n.origin.x - f.origin.x + n.size.width + o.notch_margin).min(f.size.width);
            // Segments hug the notch side and grow outward, capped at `max_segment`.
            let (l0, r1) = match o.max_segment {
                Some(m) => ((nx0 - m).max(0.0), (nx1 + m).min(f.size.width)),
                None => (0.0, f.size.width),
            };
            vec![(l0, nx0, "left of notch"), (nx1, r1, "right of notch")]
        }
        _ => vec![(0.0, f.size.width, "full width")],
    };
    let label = format!("level {} · {} · {}", o.level, o.mode, o.notch);
    for (i, (x0, x1, which)) in segments.iter().enumerate() {
        let slab = CALayer::new();
        let pad = 4.0;
        slab.setFrame(CGRect::new(
            CGPoint::new(x0 + pad, 2.0),
            CGSize::new((x1 - x0 - 2.0 * pad).max(0.0), h - 4.0),
        ));
        let c = if i == 0 {
            color(0.30, 0.55, 0.95, 0.92)
        } else {
            color(0.95, 0.45, 0.30, 0.92)
        };
        slab.setBackgroundColor(Some(&c));
        slab.setCornerRadius(((h - 4.0) / 2.0).min(10.0));
        root.addSublayer(&slab);

        let text = CATextLayer::new();
        text.setContentsScale(scale);
        let s = NSString::from_str(&format!("noren · {which} · {label}"));
        // SAFETY: NSString is a valid `string` value for CATextLayer.
        unsafe { text.setString(Some(&s)) };
        text.setFontSize(13.0);
        text.setForegroundColor(Some(&color(1.0, 1.0, 1.0, 1.0)));
        text.setFrame(CGRect::new(
            CGPoint::new(x0 + 14.0, (h - 17.0) / 2.0),
            CGSize::new((x1 - x0 - 20.0).max(0.0), 17.0),
        ));
        root.addSublayer(&text);
    }
    panel.setContentView(Some(&view));
    panel.orderFrontRegardless();
    Bar { panel }
}

fn pump(secs: f64) {
    let until = Instant::now() + Duration::from_secs_f64(secs);
    let rl = NSRunLoop::currentRunLoop();
    while Instant::now() < until {
        rl.runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(0.05));
    }
}

fn move_mouse(x: f64, y: f64) {
    let ev = CGEvent::new_mouse_event(
        None,
        CGEventType::MouseMoved,
        CGPoint::new(x, y),
        CGMouseButton::Left,
    );
    if let Some(ev) = ev {
        CGEvent::post(CGEventTapLocation::HIDEventTap, Some(&ev));
    }
}

fn mouse_location() -> CGPoint {
    let ev = CGEvent::new(None);
    ev.map(|e| CGEvent::location(Some(&e)))
        .unwrap_or(CGPoint::new(0.0, 0.0))
}

fn panel(mtm: MainThreadMarker, o: Opts) -> Result<()> {
    let bars: Vec<Bar> = NSScreen::screens(mtm)
        .iter()
        .map(|s| make_bar(mtm, &s, &o))
        .collect();
    CATransaction::flush();
    pump(0.8);

    // Keep the test window alive until the end of the run.
    let _fs_window = if o.fullscreen {
        let app = NSApplication::sharedApplication(mtm);
        app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
        let w = unsafe {
            objc2_app_kit::NSWindow::initWithContentRect_styleMask_backing_defer(
                objc2_app_kit::NSWindow::alloc(mtm),
                NSRect::new(NSPoint::new(200.0, 200.0), NSSize::new(600.0, 400.0)),
                NSWindowStyleMask::Titled | NSWindowStyleMask::Resizable,
                NSBackingStoreType::Buffered,
                false,
            )
        };
        // SAFETY: we keep `w` alive in `_fs_window`.
        unsafe { w.setReleasedWhenClosed(false) };
        w.setCollectionBehavior(NSWindowCollectionBehavior::FullScreenPrimary);
        w.setBackgroundColor(Some(&NSColor::systemGreenColor()));
        #[allow(deprecated)]
        app.activateIgnoringOtherApps(true);
        w.makeKeyAndOrderFront(None);
        pump(0.5);
        w.toggleFullScreen(None);
        pump(2.5);
        Some(w)
    } else {
        None
    };
    if o.mission_control {
        let _ = Command::new("open")
            .args(["-b", "com.apple.exposelauncher"])
            .status();
        pump(1.5);
    }

    let restore = if o.hover {
        let p = mouse_location();
        // Sweep up to the top edge, left of the notch, to trigger the menu bar reveal.
        for y in [60.0, 30.0, 10.0, 2.0, 0.0, 0.0] {
            move_mouse(300.0, y);
            pump(0.12);
        }
        pump(1.2);
        Some(p)
    } else {
        None
    };

    if let Some(path) = &o.shot {
        let main = NSScreen::mainScreen(mtm).context("no main screen")?;
        let w = main.frame().size.width;
        let status = Command::new("screencapture")
            .args(["-x", &format!("-R0,0,{w},80"), path])
            .status()?;
        eprintln!("screencapture -> {path}: {status}");
    }
    let windows = Command::new("swift")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../tools/windows.swift"
        ))
        .arg("--top")
        .output();
    if let Ok(out) = windows {
        eprint!("{}", String::from_utf8_lossy(&out.stdout));
    }

    if let Some(p) = restore {
        move_mouse(p.x, p.y);
    }
    if o.mission_control {
        let _ = Command::new("open")
            .args(["-b", "com.apple.exposelauncher"])
            .status();
        pump(1.0);
    }
    if let Some(w) = &_fs_window {
        w.toggleFullScreen(None);
        pump(1.5);
        w.orderOut(None);
    }
    let remaining = (o.secs - 2.0).max(0.0);
    pump(remaining);
    for b in &bars {
        b.panel.orderOut(None);
    }
    Ok(())
}
