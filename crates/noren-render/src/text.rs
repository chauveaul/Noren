//! Labels: CSS font + Pango markup → CoreText line → bitmap (NORE-177/178/180/181), and the
//! measurer the layout uses (NORE-160/161).

use std::cell::Cell;
use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use noren_core::layout::Measure;
use noren_css::computed::ComputedStyle;
use noren_css::properties::{decoration, FontStyle};
use noren_css::{NodeId, Rgba};
use noren_format::markup::{self, Attrs, Run, Size, Underline};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AnyThread, MainThreadMarker};
use objc2_app_kit::{
    NSBaselineOffsetAttributeName, NSColor, NSFont, NSFontAttributeName,
    NSFontCascadeListAttribute, NSFontDescriptor, NSFontFeatureSettingsAttribute, NSFontManager,
    NSFontTraitMask, NSForegroundColorAttributeName, NSKernAttributeName,
};
use objc2_core_foundation::{CFAttributedString, CFRetained, CFString, CGFloat, CGRect, CGSize};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGBitmapContextCreateImage, CGColor, CGColorSpace, CGContext, CGImage,
    CGImageAlphaInfo,
};
use objc2_core_text::{kCTFontOpenTypeFeatureTag, kCTFontOpenTypeFeatureValue, CTLine};
use objc2_foundation::{
    NSArray, NSAttributedString, NSDictionary, NSMutableAttributedString, NSNumber, NSString,
};

/// What a label shows, as the module set it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Label {
    pub text: String,
    /// Parse `text` as Pango markup (waybar labels always do).
    pub markup: bool,
    /// `min-length`: at least this many characters wide (NORE-160).
    pub min_length: Option<usize>,
    /// `max-length`: at most this many characters wide, ellipsized at the end.
    pub max_length: Option<usize>,
    /// `align`: horizontal position of the text in the label, 0 left … 1 right (NORE-161).
    pub align: Option<f32>,
    /// `rotate`, degrees counter-clockwise (0/90/180/270).
    pub rotate: u16,
    /// An image leaf (GtkImage) instead of text: `app:<bundle id>`, `sf:<symbol>` or a file
    /// path, with `#template` at the end to tint it with the CSS `color`.
    pub image: Option<String>,
    /// The image's size in points; the font size when unset.
    pub image_size: Option<f32>,
    /// The image's width / height; square when unset.
    pub image_aspect: Option<f32>,
}

/// Pango points → CSS px: GTK renders at 96 dpi, so markup `size="12pt"` is 16px.
const PT: f32 = 96.0 / 72.0;

#[derive(Clone, PartialEq, Eq, Hash)]
struct FontKey {
    families: Vec<String>,
    size: u32,
    weight: u16,
    italic: bool,
    /// OpenType feature settings, later entries winning.
    features: Vec<(String, u32)>,
}

/// A shaped line plus what CoreText doesn't draw itself.
struct Shaped {
    line: CFRetained<CTLine>,
    width: f64,
    ascent: f64,
    descent: f64,
    /// (utf16 start, utf16 end, kind, color, base font for metrics)
    decos: Vec<(usize, usize, Deco, Rgba, Retained<NSFont>)>,
}

#[derive(Clone, Copy, PartialEq)]
enum Deco {
    Background,
    Underline,
    DoubleUnderline,
    Strike,
}

/// A rasterized label.
#[derive(Clone)]
pub struct Rendered {
    pub image: Option<CFRetained<CGImage>>,
    /// Layer frame relative to the text origin, points: the bitmap includes room for text-shadow.
    pub frame: CGRect,
    /// The text's own size (without shadow room).
    pub size: (f64, f64),
}

/// Font resolution, shaping and the rasterized-label cache. One per process.
pub struct TextEngine {
    mtm: MainThreadMarker,
    fonts: HashMap<FontKey, Retained<NSFont>>,
    char_width: HashMap<FontKey, f64>,
    cache: HashMap<u64, Rendered>,
    warned: Cell<bool>,
}

const CACHE_LIMIT: usize = 1024;

impl TextEngine {
    pub fn new(mtm: MainThreadMarker) -> TextEngine {
        TextEngine {
            mtm,
            fonts: HashMap::new(),
            char_width: HashMap::new(),
            cache: HashMap::new(),
            warned: Cell::new(false),
        }
    }

    /// Drop cached fonts and bitmaps (style reload, appearance change).
    pub fn clear(&mut self) {
        self.fonts.clear();
        self.char_width.clear();
        self.cache.clear();
    }

    fn font(&mut self, key: &FontKey) -> Retained<NSFont> {
        if let Some(f) = self.fonts.get(key) {
            return f.clone();
        }
        let f = resolve_font(self.mtm, key);
        self.fonts.insert(key.clone(), f.clone());
        f
    }

    fn style_key(style: &ComputedStyle) -> FontKey {
        FontKey {
            families: style.font_family.clone(),
            size: (style.font_size.max(1.0) * 64.0) as u32,
            weight: style.font_weight,
            italic: style.font_style != FontStyle::Normal,
            features: style.font_features.clone(),
        }
    }

    /// Pango's approximate character width for `min-length`/`max-length`: the advance of
    /// "0" in the label's font.
    fn char_width(&mut self, style: &ComputedStyle) -> f64 {
        let key = Self::style_key(style);
        if let Some(w) = self.char_width.get(&key) {
            return *w;
        }
        let runs = [Run {
            text: "0".into(),
            attrs: Attrs::default(),
        }];
        let w = self.shape(&runs, style).width;
        self.char_width.insert(key, w);
        w
    }

    fn runs(&self, label: &Label) -> Vec<Run> {
        if label.markup {
            match markup::parse(&label.text) {
                Ok(r) => return r,
                Err(e) => {
                    if !self.warned.replace(true) {
                        tracing::warn!("{e} in {:?}; showing it as plain text (further markup errors are not logged)", label.text);
                    }
                }
            }
        }
        vec![Run {
            text: label.text.clone(),
            attrs: Attrs::default(),
        }]
    }

    fn shape(&mut self, runs: &[Run], style: &ComputedStyle) -> Shaped {
        let s = NSMutableAttributedString::new();
        let mut decos = vec![];
        let mut at = 0usize;
        for run in runs {
            let a = &run.attrs;
            let size = match a.size {
                Some(Size::Points(p)) => p * PT,
                Some(Size::Scale(f)) => style.font_size * f,
                None => style.font_size,
            };
            let mut families = style.font_family.clone();
            if let Some(f) = &a.family {
                families.insert(0, f.clone());
            }
            if a.monospace && a.family.is_none() {
                families.insert(0, "monospace".into());
            }
            let key = FontKey {
                families,
                size: (size.max(1.0) * 64.0) as u32,
                weight: a.weight.unwrap_or(style.font_weight),
                italic: a.italic.unwrap_or(style.font_style != FontStyle::Normal),
                features: style
                    .font_features
                    .iter()
                    .chain(&a.font_features)
                    .cloned()
                    .collect(),
            };
            let font = self.font(&key);
            let mut color = a
                .foreground
                .map(|c| Rgba {
                    r: c.r,
                    g: c.g,
                    b: c.b,
                    a: c.a,
                })
                .unwrap_or(style.color);
            if let Some(al) = a.alpha {
                color.a *= al;
            }
            let ns_color = NSColor::colorWithSRGBRed_green_blue_alpha(
                color.r as f64,
                color.g as f64,
                color.b as f64,
                color.a as f64,
            );
            let kern = a
                .letter_spacing
                .map(|l| l * PT)
                .unwrap_or(style.letter_spacing);
            let rise = a.rise * PT;

            let text = NSString::from_str(&run.text);
            let len16 = run.text.encode_utf16().count();
            // SAFETY: AppKit attribute keys with the value types AppKit documents.
            let (fk, ck, kk, bk) = unsafe {
                (
                    NSFontAttributeName,
                    NSForegroundColorAttributeName,
                    NSKernAttributeName,
                    NSBaselineOffsetAttributeName,
                )
            };
            let kern_n = NSNumber::new_f64(kern as f64);
            let rise_n = NSNumber::new_f64(rise as f64);
            let vals: [&AnyObject; 4] = [
                font.as_ref(),
                ns_color.as_ref(),
                kern_n.as_ref(),
                rise_n.as_ref(),
            ];
            let dict: Retained<NSDictionary<NSString, AnyObject>> =
                NSDictionary::from_slices(&[fk, ck, kk, bk], &vals);
            // SAFETY: valid string and attribute dictionary.
            let piece = unsafe {
                NSAttributedString::initWithString_attributes(
                    NSAttributedString::alloc(),
                    &text,
                    Some(&dict),
                )
            };
            s.appendAttributedString(&piece);

            let range = (at, at + len16);
            if let Some(bg) = a.background {
                decos.push((
                    range.0,
                    range.1,
                    Deco::Background,
                    Rgba {
                        r: bg.r,
                        g: bg.g,
                        b: bg.b,
                        a: bg.a,
                    },
                    font.clone(),
                ));
            }
            let css_line = style.text_decoration_line;
            let deco_color = |c: Option<markup::MarkupColor>| {
                c.map(|c| Rgba {
                    r: c.r,
                    g: c.g,
                    b: c.b,
                    a: c.a,
                })
                .or(style.text_decoration_color)
                .unwrap_or(color)
            };
            let underline = match a.underline {
                Some(u) => u,
                None if css_line & decoration::UNDERLINE != 0 => Underline::Single,
                None => Underline::None,
            };
            match underline {
                Underline::None => {}
                Underline::Double => decos.push((
                    range.0,
                    range.1,
                    Deco::DoubleUnderline,
                    deco_color(a.underline_color),
                    font.clone(),
                )),
                _ => decos.push((
                    range.0,
                    range.1,
                    Deco::Underline,
                    deco_color(a.underline_color),
                    font.clone(),
                )),
            }
            if a.strikethrough
                .unwrap_or(css_line & decoration::LINE_THROUGH != 0)
            {
                decos.push((
                    range.0,
                    range.1,
                    Deco::Strike,
                    deco_color(a.strikethrough_color),
                    font.clone(),
                ));
            }
            at = range.1;
        }
        // SAFETY: NSAttributedString is toll-free bridged to CFAttributedString.
        let cf: &CFAttributedString =
            unsafe { &*(Retained::as_ptr(&s) as *const CFAttributedString) };
        // SAFETY: a valid attributed string.
        let line = unsafe { CTLine::with_attributed_string(cf) };
        let (mut ascent, mut descent, mut leading) = (0.0, 0.0, 0.0);
        // SAFETY: valid out-pointers.
        let width = unsafe { line.typographic_bounds(&mut ascent, &mut descent, &mut leading) };
        // Empty labels keep the font's line height, like GTK.
        if runs.iter().all(|r| r.text.is_empty()) {
            let f = self.font(&Self::style_key(style));
            ascent = f.ascender();
            descent = -f.descender();
        }
        Shaped {
            line,
            width,
            ascent,
            descent,
            decos,
        }
    }

    /// The label's natural size in points, unrotated (what the layout allocates).
    pub fn measure(&mut self, label: &Label, style: &ComputedStyle) -> (f32, f32) {
        if label.image.is_some() {
            let side = label.image_size.unwrap_or(style.font_size).max(0.0).ceil();
            let aspect = label.image_aspect.unwrap_or(1.0).max(0.05);
            return ((side * aspect).ceil(), side);
        }
        let runs = self.runs(label);
        let (mut w, mut h) = (0.0f64, 0.0f64);
        for line in markup::split_lines(&runs) {
            let shaped = self.shape(&line, style);
            w = w.max(shaped.width);
            h += shaped.ascent + shaped.descent;
        }
        let cw = self.char_width(style);
        if let Some(max) = label.max_length {
            w = w.min(max as f64 * cw);
        }
        if let Some(min) = label.min_length {
            w = w.max(min as f64 * cw);
        }
        (w.ceil() as f32, h.ceil() as f32)
    }

    /// Rasterize the label for a content box `max_width` points wide at `scale`, ellipsizing
    /// when it doesn't fit (NORE-180). Cached by content, style and size (NORE-181).
    pub fn render(
        &mut self,
        label: &Label,
        style: &ComputedStyle,
        max_width: f64,
        scale: f64,
    ) -> Rendered {
        let key = {
            let mut h = DefaultHasher::new();
            label.text.hash(&mut h);
            label.markup.hash(&mut h);
            format!(
                "{:?}{}{}{}{:?}{:?}{}{:?}{:?}{:?}",
                style.font_family,
                style.font_size,
                style.font_weight,
                style.letter_spacing,
                style.font_style,
                style.color,
                style.text_decoration_line,
                style.text_decoration_color,
                style.text_shadow,
                style.font_features
            )
            .hash(&mut h);
            ((max_width * 4.0) as i64).hash(&mut h);
            ((scale * 4.0) as i64).hash(&mut h);
            h.finish()
        };
        if let Some(r) = self.cache.get(&key) {
            return r.clone();
        }
        let runs = self.runs(label);
        // Each line ellipsizes on its own (NORE-179).
        let lines: Vec<Shaped> = markup::split_lines(&runs)
            .into_iter()
            .map(|mut line| {
                let mut shaped = self.shape(&line, style);
                if shaped.width > max_width + 0.5 && max_width > 0.0 {
                    line = markup::ellipsize_to_width(&line, max_width as f32, |r| {
                        self.shape(r, style).width as f32
                    });
                    shaped = self.shape(&line, style);
                }
                shaped
            })
            .collect();
        let r = rasterize(&lines, style, scale);
        if self.cache.len() >= CACHE_LIMIT {
            self.cache.clear();
        }
        self.cache.insert(key, r.clone());
        r
    }
}

fn cg(c: Rgba) -> CFRetained<CGColor> {
    CGColor::new_srgb(c.r as f64, c.g as f64, c.b as f64, c.a as f64)
}

/// Draw a shaped line into a bitmap (the M0 spike's crisp-text recipe: premultiplied BGRA at
/// the backing scale, font smoothing and subpixel positioning on).
fn rasterize(lines: &[Shaped], style: &ComputedStyle, scale: f64) -> Rendered {
    let tw = lines.iter().map(|s| s.width).fold(0.0, f64::max).ceil();
    let th = lines
        .iter()
        .map(|s| s.ascent + s.descent)
        .sum::<f64>()
        .ceil();
    let shadow = style.text_shadow.iter().find(|sh| !sh.inset);
    // Room around the text for its shadow.
    let (pl, pt, pr, pb) = match shadow {
        Some(sh) => {
            let b = sh.blur as f64 + sh.spread.max(0.0) as f64;
            (
                (b - sh.x as f64).max(0.0).ceil(),
                (b - sh.y as f64).max(0.0).ceil(),
                (b + sh.x as f64).max(0.0).ceil(),
                (b + sh.y as f64).max(0.0).ceil(),
            )
        }
        None => (0.0, 0.0, 0.0, 0.0),
    };
    let (w, h) = (tw + pl + pr, th + pt + pb);
    let frame = CGRect::new(
        objc2_core_foundation::CGPoint::new(-pl, -pt),
        CGSize::new(w, h),
    );
    if tw <= 0.0 || th <= 0.0 {
        return Rendered {
            image: None,
            frame,
            size: (tw, th),
        };
    }
    let (pw, ph) = ((w * scale).ceil() as usize, (h * scale).ceil() as usize);
    let Some(cs) = CGColorSpace::new_device_rgb() else {
        return Rendered {
            image: None,
            frame,
            size: (tw, th),
        };
    };
    // SAFETY: null data lets CoreGraphics allocate; the parameters describe a 32-bit BGRA buffer.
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
    };
    let Some(ctx) = ctx else {
        return Rendered {
            image: None,
            frame,
            size: (tw, th),
        };
    };
    let c = Some(&*ctx);
    CGContext::scale_ctm(c, scale, scale);
    CGContext::set_should_smooth_fonts(c, true);
    CGContext::set_should_subpixel_position_fonts(c, true);
    // CoreGraphics is y-up: lines go down from the top of the text box.
    let mut top = pb + th;
    for s in lines {
        draw_line(c, &ctx, s, style, shadow, pl, top, scale);
        top -= s.ascent + s.descent;
    }
    let image = CGBitmapContextCreateImage(c);
    Rendered {
        image,
        frame,
        size: (tw, th),
    }
}

/// Draws one shaped line whose box top is at `top` (y-up), with its decorations.
#[allow(clippy::too_many_arguments)]
fn draw_line(
    c: Option<&CGContext>,
    ctx: &CGContext,
    s: &Shaped,
    style: &ComputedStyle,
    shadow: Option<&noren_css::ComputedShadow>,
    base_x: f64,
    top: f64,
    scale: f64,
) {
    let _ = style;
    let lh = s.ascent + s.descent;
    let bottom = top - lh;
    let baseline = bottom + s.descent;
    let x_at = |i: usize| -> CGFloat {
        // SAFETY: valid line; index within the string (CoreText clamps otherwise).
        base_x
            + unsafe {
                s.line
                    .offset_for_string_index(i as isize, std::ptr::null_mut())
            }
    };
    for (a, b, kind, color, _) in &s.decos {
        if *kind == Deco::Background {
            CGContext::set_rgb_fill_color(
                c,
                color.r as f64,
                color.g as f64,
                color.b as f64,
                color.a as f64,
            );
            CGContext::fill_rect(
                c,
                CGRect::new(
                    objc2_core_foundation::CGPoint::new(x_at(*a), bottom),
                    CGSize::new(x_at(*b) - x_at(*a), lh),
                ),
            );
        }
    }
    if let Some(sh) = shadow {
        // Shadow parameters live in device space, unaffected by the CTM.
        CGContext::set_shadow_with_color(
            c,
            CGSize::new(sh.x as f64 * scale, -(sh.y as f64) * scale),
            sh.blur as f64 * scale,
            Some(&cg(sh.color)),
        );
    }
    CGContext::set_text_position(c, base_x, baseline);
    // SAFETY: line and context are valid.
    unsafe { s.line.draw(ctx) };
    CGContext::set_shadow_with_color(c, CGSize::new(0.0, 0.0), 0.0, None);
    for (a, b, kind, color, font) in &s.decos {
        let (x0, x1) = (x_at(*a), x_at(*b));
        let thick = font.underlineThickness().max(1.0 / scale);
        let ys: Vec<f64> = match kind {
            Deco::Background => continue,
            Deco::Underline => vec![baseline + font.underlinePosition() - thick / 2.0],
            Deco::DoubleUnderline => vec![
                baseline + font.underlinePosition() - thick / 2.0,
                baseline + font.underlinePosition() - thick * 2.5,
            ],
            Deco::Strike => vec![baseline + font.xHeight() / 2.0 - thick / 2.0],
        };
        CGContext::set_rgb_fill_color(
            c,
            color.r as f64,
            color.g as f64,
            color.b as f64,
            color.a as f64,
        );
        for y in ys {
            CGContext::fill_rect(
                c,
                CGRect::new(
                    objc2_core_foundation::CGPoint::new(x0, y),
                    CGSize::new(x1 - x0, thick),
                ),
            );
        }
    }
}

/// AppKit's 0–15 weight scale for `NSFontManager`.
fn appkit_weight(css: u16) -> isize {
    match css {
        0..=149 => 2,
        150..=249 => 3,
        250..=349 => 4,
        350..=449 => 5,
        450..=549 => 6,
        550..=649 => 8,
        650..=749 => 9,
        750..=849 => 10,
        _ => 11,
    }
}

/// `NSFontWeight` for system fonts.
fn system_weight(css: u16) -> CGFloat {
    match css {
        0..=149 => -0.8,
        150..=249 => -0.6,
        250..=349 => -0.4,
        350..=449 => 0.0,
        450..=549 => 0.23,
        550..=649 => 0.3,
        650..=749 => 0.4,
        750..=849 => 0.56,
        _ => 0.62,
    }
}

/// One CSS family at a size/weight/style, or `None` if it isn't installed.
fn one_font(
    mtm: MainThreadMarker,
    family: &str,
    size: CGFloat,
    weight: u16,
    italic: bool,
) -> Option<Retained<NSFont>> {
    let fm = NSFontManager::sharedFontManager(mtm);
    let generic = |f: Retained<NSFont>| {
        if italic {
            fm.convertFont_toHaveTrait(&f, NSFontTraitMask::ItalicFontMask)
        } else {
            f
        }
    };
    match family.to_ascii_lowercase().as_str() {
        "system-ui" | "sans-serif" | "sans" | "-apple-system" | "blinkmacsystemfont"
        | "ui-sans-serif" | "sf pro" | "sf pro text" | "sf pro display" => Some(generic(
            NSFont::systemFontOfSize_weight(size, system_weight(weight)),
        )),
        "monospace" | "ui-monospace" | "sf mono" => Some(generic(
            NSFont::monospacedSystemFontOfSize_weight(size, system_weight(weight)),
        )),
        "serif" | "ui-serif" => one_font(mtm, "New York", size, weight, italic)
            .or_else(|| one_font(mtm, "Times", size, weight, italic)),
        _ => {
            let traits = if italic {
                NSFontTraitMask::ItalicFontMask
            } else {
                NSFontTraitMask(0)
            };
            let name = NSString::from_str(family);
            fm.fontWithFamily_traits_weight_size(&name, traits, appkit_weight(weight), size)
                .or_else(|| {
                    fm.fontWithFamily_traits_weight_size(
                        &name,
                        NSFontTraitMask(0),
                        appkit_weight(weight),
                        size,
                    )
                })
                // A PostScript or full name ("JetBrainsMonoNF-Regular").
                .or_else(|| NSFont::fontWithName_size(&name, size))
        }
    }
}

/// Whether a CSS `font-family` name resolves to a font: an installed family, or a generic
/// name (`monospace`, `system-ui`, …) that always does (`noren doctor`, NORE-427).
pub fn font_installed(mtm: MainThreadMarker, family: &str) -> bool {
    one_font(mtm, family, 13.0, 400, false).is_some()
}

/// The CSS `font-family` list → the first installed family, with the others as a cascade list
/// so glyphs missing from it (Nerd Font icons, CJK) come from the next family before the
/// system fallback.
fn resolve_font(mtm: MainThreadMarker, key: &FontKey) -> Retained<NSFont> {
    let size = key.size as CGFloat / 64.0;
    let mut found: Vec<Retained<NSFont>> = key
        .families
        .iter()
        .filter_map(|f| one_font(mtm, f, size, key.weight, key.italic))
        .collect();
    if found.is_empty() {
        found.push(NSFont::systemFontOfSize_weight(
            size,
            system_weight(key.weight),
        ));
    }
    let base = found.remove(0);
    let mut keys: Vec<&NSString> = vec![];
    let mut values: Vec<Retained<AnyObject>> = vec![];
    if !found.is_empty() {
        let list = NSArray::from_retained_slice(
            &found.iter().map(|f| f.fontDescriptor()).collect::<Vec<_>>(),
        );
        // SAFETY: NSFontCascadeListAttribute takes an NSArray of NSFontDescriptor.
        keys.push(unsafe { NSFontCascadeListAttribute });
        values.push(Retained::into_super(Retained::into_super(list)));
    }
    if let Some(settings) = feature_settings(&key.features) {
        // SAFETY: NSFontFeatureSettingsAttribute takes an NSArray of feature dictionaries.
        keys.push(unsafe { NSFontFeatureSettingsAttribute });
        values.push(settings);
    }
    if keys.is_empty() {
        return base;
    }
    let attrs: Retained<NSDictionary<NSString, AnyObject>> =
        NSDictionary::from_retained_objects(&keys, &values);
    // SAFETY: attribute keys and values have the types AppKit expects.
    let desc: Retained<NSFontDescriptor> = unsafe {
        base.fontDescriptor()
            .fontDescriptorByAddingAttributes(&attrs)
    };
    NSFont::fontWithDescriptor_size(&desc, size).unwrap_or(base)
}

/// `font-feature-settings` / markup `font_features` as CoreText OpenType feature dictionaries
/// (`{CTFeatureOpenTypeTag: "tnum", CTFeatureOpenTypeValue: 1}`). The last setting of a tag wins.
fn feature_settings(features: &[(String, u32)]) -> Option<Retained<AnyObject>> {
    let mut last: Vec<(&str, u32)> = vec![];
    for (tag, v) in features {
        last.retain(|(t, _)| *t != tag.as_str());
        last.push((tag, *v));
    }
    if last.is_empty() {
        return None;
    }
    // SAFETY: CFString constants are toll-free bridged to NSString.
    let (tk, vk): (&NSString, &NSString) = unsafe {
        (
            &*(kCTFontOpenTypeFeatureTag as *const CFString as *const NSString),
            &*(kCTFontOpenTypeFeatureValue as *const CFString as *const NSString),
        )
    };
    let dicts: Vec<Retained<NSDictionary<NSString, AnyObject>>> = last
        .into_iter()
        .map(|(tag, v)| {
            let t = NSString::from_str(tag);
            let n = NSNumber::new_u32(v);
            let vals: [&AnyObject; 2] = [t.as_ref(), n.as_ref()];
            NSDictionary::from_slices(&[tk, vk], &vals)
        })
        .collect();
    Some(Retained::into_super(Retained::into_super(
        NSArray::from_retained_slice(&dicts),
    )))
}

/// The layout's [`Measure`] for labels; nodes without a label measure as empty.
pub struct Measurer<'a> {
    pub engine: &'a mut TextEngine,
    pub labels: &'a HashMap<NodeId, Label>,
}

impl Measure for Measurer<'_> {
    fn measure(&mut self, node: NodeId, style: &ComputedStyle) -> (f32, f32) {
        match self.labels.get(&node) {
            Some(l) => self.engine.measure(l, style),
            None => (0.0, 0.0),
        }
    }
}
