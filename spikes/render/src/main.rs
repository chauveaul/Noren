//! M0 spike (NORE-33): can CALayer + CoreText text look like the menu bar, with Nerd Font glyphs,
//! at almost no idle cost?
//!
//! ```text
//! spike-render compare [--shot out.png]                 # side-by-side text paths (NORE-34/35/36)
//! spike-render bench --hz N --secs S [--path catext|coretext]   # CPU cost (NORE-37)
//! spike-render blur [--shot out.png]                    # vibrancy vs backdrop layer (NORE-38)
//! ```
//!
//! Throwaway code.

use std::process::Command;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2::{msg_send, AnyThread, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSColor, NSFont,
    NSFontAttributeName, NSFontDescriptor, NSForegroundColorAttributeName, NSPanel, NSScreen,
    NSTextField, NSView, NSVisualEffectBlendingMode, NSVisualEffectMaterial, NSVisualEffectState,
    NSVisualEffectView, NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_core_foundation::{CFAttributedString, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGBitmapContextCreateImage, CGColor, CGColorSpace, CGContext,
    CGImageAlphaInfo,
};
use objc2_core_text::CTLine;
use objc2_foundation::{
    NSArray, NSAttributedString, NSDate, NSDictionary, NSNumber, NSPoint, NSRect, NSRunLoop,
    NSSize, NSString,
};
use objc2_quartz_core::{CALayer, CATextLayer, CATransaction};

/// Clock, Wi-Fi, battery, terminal and Apple glyphs from Nerd Fonts' private-use area, plus emoji.
const SAMPLE: &str =
    "\u{f017} 12:34  \u{f1eb} Home 87%  \u{f240} 100%  \u{e795} kitty  \u{f179}  🔋✅  Thu 10 Dec";
const PANEL_W: f64 = 1200.0;
const ROW_H: f64 = 26.0;

fn main() -> Result<()> {
    let mtm = MainThreadMarker::new().context("main thread")?;
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    app.finishLaunching();

    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = |name: &str| {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    match args.first().map(String::as_str) {
        Some("compare") => compare(mtm, flag("--shot")),
        Some("bench") => bench(
            mtm,
            flag("--hz").unwrap_or("1".into()).parse()?,
            flag("--secs").unwrap_or("20".into()).parse()?,
            &flag("--path").unwrap_or("catext".into()),
        ),
        Some("blur") => blur(mtm, flag("--shot")),
        _ => bail!("usage: spike-render compare|bench|blur"),
    }
}

// ---------- shared helpers ----------

fn color(r: f64, g: f64, b: f64, a: f64) -> objc2_core_foundation::CFRetained<CGColor> {
    CGColor::new_srgb(r, g, b, a)
}

fn pump(secs: f64) {
    let until = Instant::now() + Duration::from_secs_f64(secs);
    let rl = NSRunLoop::currentRunLoop();
    while Instant::now() < until {
        rl.runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(0.02));
    }
}

/// A borderless panel near the top-left of the main screen, below the menu bar strip.
fn panel(
    mtm: MainThreadMarker,
    height: f64,
) -> (Retained<NSPanel>, Retained<CALayer>, f64, NSRect) {
    let screen = NSScreen::mainScreen(mtm).expect("screen");
    let f = screen.frame();
    let rect = NSRect::new(
        NSPoint::new(
            f.origin.x + 40.0,
            f.origin.y + f.size.height - 80.0 - height,
        ),
        NSSize::new(PANEL_W, height),
    );
    let p = NSPanel::initWithContentRect_styleMask_backing_defer(
        NSPanel::alloc(mtm),
        rect,
        NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel,
        NSBackingStoreType::Buffered,
        false,
    );
    p.setOpaque(false);
    p.setBackgroundColor(Some(&NSColor::clearColor()));
    p.setHasShadow(false);
    p.setLevel(25);
    p.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces | NSWindowCollectionBehavior::Stationary,
    );
    // SAFETY: we hold the panel for the whole run.
    unsafe { p.setReleasedWhenClosed(false) };
    let view = NSView::initWithFrame(
        NSView::alloc(mtm),
        NSRect::new(NSPoint::new(0.0, 0.0), rect.size),
    );
    view.setWantsLayer(true);
    let root = view.layer().expect("layer");
    root.setGeometryFlipped(true);
    p.setContentView(Some(&view));
    p.orderFrontRegardless();
    (p, root, screen.backingScaleFactor(), rect)
}

fn screenshot(mtm: MainThreadMarker, rect: NSRect, path: &str) {
    let screen = NSScreen::mainScreen(mtm).expect("screen");
    let top = screen.frame().size.height;
    // screencapture uses top-left coordinates.
    let r = format!(
        "-R{},{},{},{}",
        rect.origin.x,
        top - rect.origin.y - rect.size.height,
        rect.size.width,
        rect.size.height
    );
    let _ = Command::new("screencapture")
        .args(["-x", &r, path])
        .status();
    eprintln!("screenshot -> {path}");
}

/// The bar font: SF (system font) with an explicit cascade list that puts a Nerd Font first for
/// glyphs SF lacks. `cascade = false` gives plain SF and shows what fallback does on its own.
fn bar_font(size: f64, cascade: bool) -> Retained<NSFont> {
    let base = NSFont::systemFontOfSize(size);
    if !cascade {
        return base;
    }
    let nerd =
        NSFontDescriptor::fontDescriptorWithName_size(&NSString::from_str("Hack Nerd Font"), size);
    let list = NSArray::from_retained_slice(&[nerd]);
    // SAFETY: NSFontCascadeListAttribute takes an NSArray of NSFontDescriptor.
    let key = unsafe { objc2_app_kit::NSFontCascadeListAttribute };
    let attrs: Retained<NSDictionary<NSString, AnyObject>> = NSDictionary::from_retained_objects(
        &[key],
        &[Retained::into_super(Retained::into_super(list))],
    );
    // SAFETY: attribute keys and values have the types AppKit expects.
    let desc = unsafe {
        base.fontDescriptor()
            .fontDescriptorByAddingAttributes(&attrs)
    };
    NSFont::fontWithDescriptor_size(&desc, size).expect("font")
}

fn attributed(text: &str, font: &NSFont) -> Retained<NSAttributedString> {
    // SAFETY: standard AppKit attribute keys with matching value types.
    let (fk, ck) = unsafe { (NSFontAttributeName, NSForegroundColorAttributeName) };
    let white = NSColor::whiteColor();
    let font_obj: &AnyObject = font.as_ref();
    let color_obj: &AnyObject = white.as_ref();
    let attrs: Retained<NSDictionary<NSString, AnyObject>> =
        NSDictionary::from_slices(&[fk, ck], &[font_obj, color_obj]);
    // SAFETY: valid string and attributes dictionary.
    unsafe {
        NSAttributedString::initWithString_attributes(
            NSAttributedString::alloc(),
            &NSString::from_str(text),
            Some(&attrs),
        )
    }
}

fn text_layer(text: &str, font: &NSFont, scale: f64, frame: CGRect) -> Retained<CATextLayer> {
    let t = CATextLayer::new();
    t.setContentsScale(scale);
    let s = attributed(text, font);
    // SAFETY: CATextLayer accepts NSAttributedString.
    unsafe { t.setString(Some(&s)) };
    t.setFrame(frame);
    t
}

/// Draws `text` with CTLineDraw into a bitmap at `scale` and returns a layer showing it.
fn coretext_layer(text: &str, font: &NSFont, scale: f64, origin: CGPoint) -> Retained<CALayer> {
    let s = attributed(text, font);
    // SAFETY: NSAttributedString is toll-free bridged to CFAttributedString.
    let cf: &CFAttributedString = unsafe { &*(Retained::as_ptr(&s) as *const CFAttributedString) };
    // SAFETY: valid attributed string.
    let line = unsafe { CTLine::with_attributed_string(cf) };
    let (mut ascent, mut descent, mut leading) = (0.0, 0.0, 0.0);
    // SAFETY: out-pointers are valid.
    let width = unsafe { line.typographic_bounds(&mut ascent, &mut descent, &mut leading) };
    let (w, h) = (width.ceil() + 2.0, (ascent + descent).ceil() + 2.0);
    let (pw, ph) = ((w * scale) as usize, (h * scale) as usize);
    let cs = CGColorSpace::new_device_rgb().expect("colorspace");
    // SAFETY: null data lets CoreGraphics allocate; parameters describe a 32-bit BGRA buffer.
    let ctx = unsafe {
        CGBitmapContextCreate(
            std::ptr::null_mut(),
            pw,
            ph,
            8,
            0,
            Some(&cs),
            CGImageAlphaInfo::PremultipliedFirst.0 | (2 << 12), // kCGBitmapByteOrder32Little
        )
    }
    .expect("bitmap context");
    CGContext::scale_ctm(Some(&ctx), scale, scale);
    CGContext::set_should_smooth_fonts(Some(&ctx), true);
    CGContext::set_should_subpixel_position_fonts(Some(&ctx), true);
    CGContext::set_text_position(Some(&ctx), 1.0, descent + 1.0);
    // SAFETY: line and context are valid.
    unsafe { line.draw(&ctx) };
    let image = CGBitmapContextCreateImage(Some(&ctx)).expect("image");
    let layer = CALayer::new();
    layer.setContentsScale(scale);
    // SAFETY: CGImage is a valid `contents` value.
    unsafe {
        let obj: &AnyObject =
            &*(objc2_core_foundation::CFRetained::as_ptr(&image).as_ptr() as *const AnyObject);
        layer.setContents(Some(obj));
    }
    layer.setFrame(CGRect::new(origin, CGSize::new(w, h)));
    layer
}

fn label(root: &CALayer, text: &str, scale: f64, x: f64, y: f64) {
    let small = NSFont::systemFontOfSize(10.0);
    root.addSublayer(&text_layer(
        text,
        &small,
        scale,
        CGRect::new(CGPoint::new(x, y + 6.0), CGSize::new(190.0, 14.0)),
    ));
}

// ---------- compare (NORE-34, 35, 36) ----------

fn compare(mtm: MainThreadMarker, shot: Option<String>) -> Result<()> {
    let rows = 6.0;
    let (p, root, scale, rect) = panel(mtm, ROW_H * rows * 2.0 + 20.0);
    let cascade = bar_font(13.0, true);
    let plain = bar_font(13.0, false);

    // Left half: straight on the (transparent) window over the desktop. Right half: on a slab.
    for (col, x0) in [(0, 0.0), (1, 600.0)] {
        if col == 1 {
            let slab = CALayer::new();
            slab.setFrame(CGRect::new(
                CGPoint::new(x0, 0.0),
                CGSize::new(600.0, rect.size.height),
            ));
            slab.setBackgroundColor(Some(&color(0.12, 0.12, 0.14, 0.85)));
            slab.setCornerRadius(10.0);
            root.addSublayer(&slab);
        }
        let mut y = 6.0;
        let mut row = |name: &str, layer: Retained<CALayer>| {
            label(&root, name, scale, x0 + 8.0, y);
            let mut f = layer.frame();
            f.origin = CGPoint::new(x0 + 200.0, y + 4.0);
            layer.setFrame(f);
            root.addSublayer(&layer);
            y += ROW_H * 2.0;
        };
        let text = &SAMPLE[..SAMPLE.find("  Thu").unwrap_or(SAMPLE.len())];
        let fr = CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(390.0, 18.0));
        row(
            "CATextLayer, cascade",
            Retained::into_super(text_layer(text, &cascade, scale, fr)),
        );
        row(
            "CoreText bitmap, cascade",
            coretext_layer(text, &cascade, scale, CGPoint::new(0.0, 0.0)),
        );
        row(
            "CATextLayer, no cascade",
            Retained::into_super(text_layer(text, &plain, scale, fr)),
        );
        row(
            "CATextLayer, contentsScale 1",
            Retained::into_super(text_layer(text, &cascade, 1.0, fr)),
        );
        row(
            "CoreText bitmap @1x",
            coretext_layer(text, &cascade, 1.0, CGPoint::new(0.0, 0.0)),
        );
        // AppKit's own text rendering as the "native" reference.
        let tf = NSTextField::labelWithAttributedString(&attributed(text, &cascade), mtm);
        tf.setFrame(NSRect::new(
            NSPoint::new(x0 + 200.0, rect.size.height - y - 22.0),
            NSSize::new(390.0, 18.0),
        ));
        tf.setDrawsBackground(false);
        p.contentView().unwrap().addSubview(&tf);
        label(&root, "NSTextField (AppKit)", scale, x0 + 8.0, y);
    }
    CATransaction::flush();
    pump(1.0);
    if let Some(path) = shot {
        screenshot(mtm, rect, &path);
    }
    p.orderOut(None);
    Ok(())
}

// ---------- bench (NORE-37) ----------

fn cpu_seconds_self() -> f64 {
    // SAFETY: getrusage writes into the provided struct.
    let mut ru: libc::rusage = unsafe { std::mem::zeroed() };
    unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut ru) };
    let tv = |t: libc::timeval| t.tv_sec as f64 + t.tv_usec as f64 / 1e6;
    tv(ru.ru_utime) + tv(ru.ru_stime)
}

fn cpu_seconds_of(pid: &str) -> Option<f64> {
    let out = Command::new("ps")
        .args(["-o", "cputime=", "-p", pid])
        .output()
        .ok()?;
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    // [[hh:]mm:]ss.xx
    let mut total = 0.0;
    for part in s.split(':') {
        total = total * 60.0 + part.parse::<f64>().ok()?;
    }
    Some(total)
}

fn bench(mtm: MainThreadMarker, hz: f64, secs: f64, path: &str) -> Result<()> {
    let (p, root, scale, _rect) = panel(mtm, 30.0);
    let font = bar_font(13.0, true);
    let ws_pid = String::from_utf8_lossy(
        &Command::new("pgrep")
            .arg("-x")
            .arg("WindowServer")
            .output()?
            .stdout,
    )
    .trim()
    .to_string();

    let text_l = text_layer(
        "",
        &font,
        scale,
        CGRect::new(CGPoint::new(10.0, 6.0), CGSize::new(400.0, 18.0)),
    );
    root.addSublayer(&text_l);
    let mut ct_l: Option<Retained<CALayer>> = None;
    pump(1.0);

    let (cpu0, ws0, t0) = (cpu_seconds_self(), cpu_seconds_of(&ws_pid), Instant::now());
    let period = Duration::from_secs_f64(1.0 / hz);
    let mut next = Instant::now();
    let mut n = 0u64;
    while t0.elapsed().as_secs_f64() < secs {
        let text = format!("\u{f017} {:>8.3}s  frame {n}", t0.elapsed().as_secs_f64());
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        match path {
            "coretext" => {
                if let Some(old) = ct_l.take() {
                    old.removeFromSuperlayer();
                }
                let l = coretext_layer(&text, &font, scale, CGPoint::new(10.0, 6.0));
                root.addSublayer(&l);
                ct_l = Some(l);
            }
            _ => {
                let s = attributed(&text, &font);
                // SAFETY: CATextLayer accepts NSAttributedString.
                unsafe { text_l.setString(Some(&s)) };
            }
        }
        CATransaction::commit();
        n += 1;
        next += period;
        let wait = next.saturating_duration_since(Instant::now()).as_secs_f64();
        NSRunLoop::currentRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(wait));
    }
    let wall = t0.elapsed().as_secs_f64();
    let cpu = cpu_seconds_self() - cpu0;
    let ws = cpu_seconds_of(&ws_pid).zip(ws0).map(|(a, b)| a - b);
    println!(
        "path={path} hz={hz} secs={wall:.1} updates={n} self_cpu={:.3}s ({:.2}% of one core) windowserver_cpu={}",
        cpu,
        100.0 * cpu / wall,
        ws.map(|w| format!("{w:.2}s ({:.2}%)", 100.0 * w / wall)).unwrap_or("n/a".into())
    );
    p.orderOut(None);
    Ok(())
}

// ---------- blur (NORE-38) ----------

fn blur(mtm: MainThreadMarker, shot: Option<String>) -> Result<()> {
    // A sharp, high-contrast backdrop window right behind the test panel, so blur is visible.
    let (bg, bg_root, _, _) = panel(mtm, 60.0);
    bg.setLevel(24);
    for i in 0..60 {
        let stripe = CALayer::new();
        stripe.setFrame(CGRect::new(
            CGPoint::new(i as f64 * 20.0, 0.0),
            CGSize::new(10.0, 60.0),
        ));
        let c = if i % 2 == 0 {
            color(1.0, 0.85, 0.1, 1.0)
        } else {
            color(0.1, 0.4, 1.0, 1.0)
        };
        stripe.setBackgroundColor(Some(&c));
        bg_root.addSublayer(&stripe);
    }
    let (p, root, scale, rect) = panel(mtm, 60.0);
    let font = bar_font(13.0, true);
    let content = p.contentView().unwrap();

    // (a) NSVisualEffectView, rounded by its layer (cornerRadius + masksToBounds).
    let ve = NSVisualEffectView::initWithFrame(
        NSVisualEffectView::alloc(mtm),
        NSRect::new(NSPoint::new(10.0, 10.0), NSSize::new(360.0, 40.0)),
    );
    ve.setMaterial(NSVisualEffectMaterial::HUDWindow);
    ve.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
    ve.setState(NSVisualEffectState::Active);
    ve.setWantsLayer(true);
    if let Some(l) = ve.layer() {
        l.setCornerRadius(12.0);
        l.setMasksToBounds(true);
    }
    content.addSubview_positioned_relativeTo(&ve, objc2_app_kit::NSWindowOrderingMode::Below, None);

    // (b) CABackdropLayer (private) with a gaussian blur CAFilter, rounded by cornerRadius.
    let backdrop_ok = (|| -> Option<()> {
        let cls = AnyClass::get(c"CABackdropLayer")?;
        let filter_cls = AnyClass::get(c"CAFilter")?;
        // SAFETY: private but long-stable classes; messages match their known signatures.
        unsafe {
            let layer: Retained<CALayer> = msg_send![cls, layer];
            let blur: Retained<AnyObject> =
                msg_send![filter_cls, filterWithType: &*NSString::from_str("gaussianBlur")];
            let _: () = msg_send![&blur, setValue: &*NSNumber::new_f64(18.0), forKey: &*NSString::from_str("inputRadius")];
            let filters = NSArray::from_retained_slice(&[blur]);
            let _: () = msg_send![&layer, setFilters: &*filters];
            let _: () = msg_send![&layer, setWindowServerAware: true];
            layer.setFrame(CGRect::new(
                CGPoint::new(400.0, 10.0),
                CGSize::new(360.0, 40.0),
            ));
            layer.setCornerRadius(12.0);
            layer.setMasksToBounds(true);
            root.addSublayer(&layer);
        }
        Some(())
    })();

    // (c) no blur, plain translucent slab for comparison.
    let plain = CALayer::new();
    plain.setFrame(CGRect::new(
        CGPoint::new(790.0, 10.0),
        CGSize::new(360.0, 40.0),
    ));
    plain.setBackgroundColor(Some(&color(0.1, 0.1, 0.12, 0.55)));
    plain.setCornerRadius(12.0);
    root.addSublayer(&plain);

    // Labels live in a view above the effect view (sublayers of the root view sit below subviews).
    let overlay = NSView::initWithFrame(
        NSView::alloc(mtm),
        NSRect::new(NSPoint::new(0.0, 0.0), rect.size),
    );
    overlay.setWantsLayer(true);
    content.addSubview(&overlay);
    let labels = overlay.layer().unwrap();
    for (x, name) in [
        (20.0, "NSVisualEffectView (hudWindow)"),
        (
            410.0,
            if backdrop_ok.is_some() {
                "CABackdropLayer + gaussianBlur"
            } else {
                "CABackdropLayer unavailable"
            },
        ),
        (800.0, "no blur, 55% slab"),
    ] {
        labels.addSublayer(&text_layer(
            name,
            &font,
            scale,
            CGRect::new(CGPoint::new(x, 20.0), CGSize::new(340.0, 18.0)),
        ));
    }
    CATransaction::flush();
    pump(1.2);
    if let Some(path) = shot {
        screenshot(mtm, rect, &path);
    }
    p.orderOut(None);
    bg.orderOut(None);
    Ok(())
}
