//! Images for `background-image` and `-gtk-icontheme()` (NORE-184..186), rasterized at the
//! display's scale and cached:
//!
//! - files: PNG, JPEG, HEIC, PDF, ICNS … through AppKit (ImageIO); `.svg` through resvg, at
//!   the backing scale so they stay sharp;
//! - `sf:<symbol>`: an SF Symbol at the node's font size, tinted with its `color`;
//! - `app:<bundle id or path>`: an application's icon;
//! - `-gtk-icontheme("name")`: common freedesktop icon names mapped to SF Symbols.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use noren_css::Rgba;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send, AnyThread};
use objc2_app_kit::NSImage;
use objc2_core_foundation::{CFRetained, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGBitmapContextCreateImage, CGBlendMode, CGColorSpace, CGContext,
    CGImage, CGImageAlphaInfo,
};
use objc2_foundation::NSString;

#[derive(Clone, PartialEq, Eq, Hash)]
struct Key {
    source: String,
    /// Scale × 100.
    scale: u32,
    /// Symbol point size × 10 and tint, for `sf:` images.
    size: u32,
    tint: Option<[u8; 4]>,
}

/// The image cache.
#[derive(Default)]
pub struct Images {
    cache: HashMap<Key, Option<CFRetained<CGImage>>>,
}

/// freedesktop icon names → SF Symbols, for `-gtk-icontheme()` in waybar themes.
pub fn sf_for_icon_name(name: &str) -> Option<&'static str> {
    let n = name.trim_end_matches("-symbolic");
    Some(match n {
        "battery" | "battery-full" | "battery-good" => "battery.100",
        "battery-low" | "battery-caution" => "battery.25",
        "battery-empty" => "battery.0",
        "battery-full-charging" | "battery-good-charging" | "battery-low-charging" => {
            "battery.100.bolt"
        }
        "audio-volume-high" => "speaker.wave.3.fill",
        "audio-volume-medium" => "speaker.wave.2.fill",
        "audio-volume-low" => "speaker.wave.1.fill",
        "audio-volume-muted" => "speaker.slash.fill",
        "audio-headphones" => "headphones",
        "microphone-sensitivity-high" | "audio-input-microphone" => "mic.fill",
        "microphone-sensitivity-muted" => "mic.slash.fill",
        "network-wireless" | "network-wireless-signal-excellent" => "wifi",
        "network-wireless-offline" | "network-wireless-disconnected" => "wifi.slash",
        "network-wired" => "cable.connector",
        "network-offline" => "network.slash",
        "bluetooth" | "bluetooth-active" => "dot.radiowaves.left.and.right",
        "bluetooth-disabled" => "slash.circle",
        "display-brightness" => "sun.max.fill",
        "weather-clear" => "sun.max",
        "weather-few-clouds" => "cloud.sun",
        "weather-overcast" => "cloud",
        "weather-showers" => "cloud.rain",
        "weather-snow" => "cloud.snow",
        "media-playback-start" => "play.fill",
        "media-playback-pause" => "pause.fill",
        "media-playback-stop" => "stop.fill",
        "media-skip-forward" => "forward.fill",
        "media-skip-backward" => "backward.fill",
        "system-shutdown" => "power",
        "system-lock-screen" => "lock.fill",
        "notification" | "preferences-system-notifications" => "bell.fill",
        "notifications-disabled" => "bell.slash.fill",
        "keyboard" | "input-keyboard" => "keyboard",
        "cpu" | "computer" => "cpu",
        "drive-harddisk" => "internaldrive",
        "go-home" | "user-home" => "house.fill",
        "edit-find" | "system-search" => "magnifyingglass",
        "view-grid" => "square.grid.2x2",
        _ => return None,
    })
}

/// A path for a CSS URL: `file://`, `~`, relative to the style sheet's directory.
fn resolve(dir: Option<&Path>, url: &str) -> PathBuf {
    let path = url.strip_prefix("file://").unwrap_or(url);
    if let Some(rest) = path.strip_prefix("~/") {
        if let Some(h) = std::env::var_os("HOME") {
            return PathBuf::from(h).join(rest);
        }
    }
    let p = PathBuf::from(path);
    match dir {
        Some(d) if p.is_relative() => d.join(p),
        _ => p,
    }
}

fn cg_image_of(img: &NSImage) -> Option<CFRetained<CGImage>> {
    // SAFETY: null rect/context/hints ask for the best representation.
    let cg = unsafe { img.CGImageForProposedRect_context_hints(std::ptr::null_mut(), None, None) }?;
    // SAFETY: a valid CGImage; retaining it gives us our own reference.
    Some(unsafe { CFRetained::retain(std::ptr::NonNull::from(&*cg)) })
}

/// Draws `img` (`w`×`h` points) into a new bitmap at `scale`, tinted with `tint` if given.
fn rasterize(
    img: &CGImage,
    w: f64,
    h: f64,
    scale: f64,
    tint: Option<Rgba>,
) -> Option<CFRetained<CGImage>> {
    let (pw, ph) = (
        (w * scale).ceil().max(1.0) as usize,
        (h * scale).ceil().max(1.0) as usize,
    );
    let cs = CGColorSpace::new_device_rgb()?;
    // SAFETY: null data lets CoreGraphics allocate a 32-bit premultiplied BGRA buffer.
    let ctx = unsafe {
        CGBitmapContextCreate(
            std::ptr::null_mut(),
            pw,
            ph,
            8,
            0,
            Some(&cs),
            CGImageAlphaInfo::PremultipliedFirst.0 | (2 << 12),
        )
    }?;
    let c = Some(&*ctx);
    let rect = CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(pw as f64, ph as f64));
    CGContext::draw_image(c, rect, Some(img));
    if let Some(t) = tint {
        CGContext::set_blend_mode(c, CGBlendMode::SourceIn);
        CGContext::set_rgb_fill_color(c, t.r as f64, t.g as f64, t.b as f64, t.a as f64);
        CGContext::fill_rect(c, rect);
    }
    CGBitmapContextCreateImage(c)
}

/// An SVG rendered by resvg at `scale`.
fn svg(path: &Path, scale: f64) -> Option<CFRetained<CGImage>> {
    svg_data(&std::fs::read(path).ok()?, scale)
}

/// SVG text rendered by resvg at `scale` (`svg:<document>` sources: the graphs).
fn svg_data(data: &[u8], scale: f64) -> Option<CFRetained<CGImage>> {
    let tree = resvg::usvg::Tree::from_data(data, &resvg::usvg::Options::default()).ok()?;
    let size = tree.size();
    let (pw, ph) = (
        (size.width() as f64 * scale).ceil().max(1.0) as u32,
        (size.height() as f64 * scale).ceil().max(1.0) as u32,
    );
    let mut pixmap = resvg::tiny_skia::Pixmap::new(pw, ph)?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(scale as f32, scale as f32),
        &mut pixmap.as_mut(),
    );
    let cs = CGColorSpace::new_device_rgb()?;
    let mut data = pixmap.take();
    // SAFETY: `data` is a premultiplied RGBA buffer of pw×ph pixels that outlives the context;
    // the image is copied out by CGBitmapContextCreateImage.
    let ctx = unsafe {
        CGBitmapContextCreate(
            data.as_mut_ptr().cast(),
            pw as usize,
            ph as usize,
            8,
            pw as usize * 4,
            Some(&cs),
            CGImageAlphaInfo::PremultipliedLast.0,
        )
    }?;
    CGBitmapContextCreateImage(Some(&ctx))
}

/// An SF Symbol, `points` tall, tinted.
fn symbol(name: &str, points: f64, scale: f64, tint: Rgba) -> Option<CFRetained<CGImage>> {
    let ns_name = NSString::from_str(name);
    // SAFETY: +imageWithSystemSymbolName:accessibilityDescription: (macOS 11) returns nil for
    // unknown names; +configurationWithPointSize:weight: and -imageWithSymbolConfiguration:
    // likewise have no preconditions.
    let img: Option<Retained<NSImage>> = unsafe {
        let base: Option<Retained<NSImage>> = msg_send![class!(NSImage), imageWithSystemSymbolName: &*ns_name, accessibilityDescription: std::ptr::null::<AnyObject>()];
        let base = base?;
        let config: *mut AnyObject = msg_send![class!(NSImageSymbolConfiguration), configurationWithPointSize: points, weight: 0.0f64];
        if config.is_null() {
            Some(base)
        } else {
            let sized: Option<Retained<NSImage>> =
                msg_send![&*base, imageWithSymbolConfiguration: config];
            sized.or(Some(base))
        }
    };
    let img = img?;
    let size = img.size();
    let cg = cg_image_of(&img)?;
    rasterize(&cg, size.width, size.height, scale, Some(tint))
}

/// An application's icon by bundle id or path, `points` square.
fn app_icon(what: &str, points: f64, scale: f64) -> Option<CFRetained<CGImage>> {
    // SAFETY: NSWorkspace methods with valid string arguments; nil results are checked.
    let img: Option<Retained<NSImage>> = unsafe {
        let ws: *mut AnyObject = msg_send![class!(NSWorkspace), sharedWorkspace];
        if ws.is_null() {
            return None;
        }
        let path = if what.contains('/') {
            NSString::from_str(what)
        } else {
            let id = NSString::from_str(what);
            let url: *mut AnyObject = msg_send![ws, URLForApplicationWithBundleIdentifier: &*id];
            if url.is_null() {
                return None;
            }
            let p: Option<Retained<NSString>> = msg_send![url, path];
            p?
        };
        msg_send![ws, iconForFile: &*path]
    };
    let img = img?;
    let cg = cg_image_of(&img)?;
    rasterize(&cg, points, points, scale, None)
}

impl Images {
    /// The image for a CSS URL (or `sf:` / `app:` source) at `scale`. `color` tints symbols,
    /// `font_size` sizes symbols and app icons.
    pub fn load(
        &mut self,
        dir: Option<&Path>,
        url: &str,
        scale: f64,
        color: Rgba,
        font_size: f32,
    ) -> Option<CFRetained<CGImage>> {
        let is_symbol = url.starts_with("sf:");
        let key = Key {
            source: format!(
                "{}|{url}",
                dir.map(|d| d.to_string_lossy()).unwrap_or_default()
            ),
            scale: (scale * 100.0) as u32,
            size: if is_symbol || url.starts_with("app:") {
                (font_size * 10.0) as u32
            } else {
                0
            },
            tint: is_symbol.then(|| {
                [color.r, color.g, color.b, color.a].map(|v| (v.clamp(0.0, 1.0) * 255.0) as u8)
            }),
        };
        if let Some(c) = self.cache.get(&key) {
            return c.clone();
        }
        let img = if let Some(name) = url.strip_prefix("sf:") {
            symbol(name, font_size as f64, scale, color)
        } else if let Some(app) = url.strip_prefix("app:") {
            app_icon(app, (font_size as f64 * 1.25).round(), scale)
        } else {
            let path = resolve(dir, url);
            if path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("svg"))
            {
                svg(&path, scale)
            } else {
                NSImage::initWithContentsOfFile(
                    NSImage::alloc(),
                    &NSString::from_str(&path.to_string_lossy()),
                )
                .and_then(|i| cg_image_of(&i))
            }
        };
        if img.is_none() {
            tracing::warn!("background-image: can't load {url}");
        }
        if self.cache.len() > 256 {
            self.cache.clear();
        }
        self.cache.insert(key, img.clone());
        img
    }

    /// An image leaf's picture: `source` (`app:`, `sf:` or a path, `#template` to tint with
    /// `color`) as a `points`-square image at `scale`.
    pub fn icon(
        &mut self,
        source: &str,
        points: f32,
        aspect: f32,
        scale: f64,
        color: Rgba,
    ) -> Option<CFRetained<CGImage>> {
        let (src, template) = match source.strip_suffix("#template") {
            Some(s) => (s, true),
            None => (source, false),
        };
        let tinted = template || src.starts_with("sf:");
        let key = Key {
            source: format!("icon|{source}|{aspect}"),
            scale: (scale * 100.0) as u32,
            size: (points * 10.0) as u32,
            tint: tinted.then(|| {
                [color.r, color.g, color.b, color.a].map(|v| (v.clamp(0.0, 1.0) * 255.0) as u8)
            }),
        };
        if let Some(c) = self.cache.get(&key) {
            return c.clone();
        }
        let p = points as f64;
        let pw = p * aspect as f64;
        let tint = template.then_some(color);
        let img = if let Some(name) = src.strip_prefix("sf:") {
            symbol(name, p, scale, color)
        } else if let Some(doc) = src.strip_prefix("svg:") {
            svg_data(doc.as_bytes(), scale).and_then(|i| rasterize(&i, pw, p, scale, tint))
        } else if let Some(app) = src.strip_prefix("app:") {
            app_icon(app, p, scale).and_then(|i| match tint {
                Some(_) => rasterize(&i, p, p, scale, tint),
                None => Some(i),
            })
        } else {
            let path = Path::new(src);
            let raw = if path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("svg"))
            {
                svg(path, scale)
            } else {
                NSImage::initWithContentsOfFile(NSImage::alloc(), &NSString::from_str(src))
                    .and_then(|i| cg_image_of(&i))
            };
            raw.and_then(|i| rasterize(&i, pw, p, scale, tint))
        };
        if img.is_none() {
            tracing::debug!("image: can't load {source}");
        }
        if self.cache.len() > 512 {
            self.cache.clear();
        }
        self.cache.insert(key, img.clone());
        img
    }

    /// `-gtk-icontheme("name")`: the matching SF Symbol, if known.
    pub fn icon_theme(
        &mut self,
        name: &str,
        scale: f64,
        color: Rgba,
        font_size: f32,
    ) -> Option<CFRetained<CGImage>> {
        let sf = sf_for_icon_name(name)?;
        self.load(None, &format!("sf:{sf}"), scale, color, font_size)
    }

    pub fn clear(&mut self) {
        self.cache.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_names() {
        assert_eq!(
            sf_for_icon_name("audio-volume-muted-symbolic"),
            Some("speaker.slash.fill")
        );
        assert_eq!(sf_for_icon_name("battery"), Some("battery.100"));
        assert_eq!(sf_for_icon_name("nope"), None);
    }

    #[test]
    fn paths() {
        let d = Path::new("/cfg/noren");
        assert_eq!(
            resolve(Some(d), "icons/a.svg"),
            PathBuf::from("/cfg/noren/icons/a.svg")
        );
        assert_eq!(resolve(Some(d), "file:///x.png"), PathBuf::from("/x.png"));
        assert_eq!(resolve(None, "/abs.png"), PathBuf::from("/abs.png"));
    }

    #[test]
    fn svg_renders_at_scale() {
        let dir = std::env::temp_dir().join(format!("noren-svg-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("dot.svg");
        std::fs::write(&p, r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="12"><circle cx="6" cy="6" r="5" fill="red"/></svg>"#).unwrap();
        let img = svg(&p, 2.0).expect("renders");
        assert_eq!(
            (CGImage::width(Some(&img)), CGImage::height(Some(&img))),
            (32, 24)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
