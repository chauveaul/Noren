//! GTK theme colors from macOS system colors (NORE-135). `@theme_selected_bg_color` follows the
//! accent color, `@theme_fg_color` the label color, and so on, resolved for the current
//! appearance. Re-read them when the appearance or accent color changes
//! ([`crate::events::Observer::appearance`]).

use std::cell::RefCell;
use std::collections::HashMap;

use block2::StackBlock;
use noren_css::{ColorExpr, ColorScheme, Rgba};
use objc2::rc::Retained;
use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSAppearance, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSApplication, NSColor,
    NSColorSpace,
};
use objc2_foundation::NSArray;

/// Which GTK theme color each system color stands in for.
fn mapping() -> Vec<(&'static [&'static str], Retained<NSColor>)> {
    vec![
        (
            &["theme_fg_color", "theme_unfocused_fg_color", "wm_title"][..],
            NSColor::labelColor(),
        ),
        (
            &["theme_text_color", "theme_unfocused_text_color"],
            NSColor::textColor(),
        ),
        (
            &[
                "theme_bg_color",
                "theme_unfocused_bg_color",
                "insensitive_bg_color",
                "wm_bg",
                "wm_unfocused_bg",
            ],
            NSColor::windowBackgroundColor(),
        ),
        (
            &[
                "theme_base_color",
                "theme_unfocused_base_color",
                "insensitive_base_color",
                "content_view_bg",
                "text_view_bg",
            ],
            NSColor::controlBackgroundColor(),
        ),
        (
            &[
                "theme_selected_bg_color",
                "theme_unfocused_selected_bg_color",
            ],
            NSColor::controlAccentColor(),
        ),
        (
            &[
                "theme_selected_fg_color",
                "theme_unfocused_selected_fg_color",
            ],
            NSColor::alternateSelectedControlTextColor(),
        ),
        (
            &[
                "insensitive_fg_color",
                "unfocused_insensitive_color",
                "wm_unfocused_title",
            ],
            NSColor::tertiaryLabelColor(),
        ),
        (
            &[
                "borders",
                "unfocused_borders",
                "wm_borders",
                "wm_unfocused_borders",
            ],
            NSColor::separatorColor(),
        ),
        (&["warning_color"], NSColor::systemOrangeColor()),
        (&["error_color"], NSColor::systemRedColor()),
        (&["success_color"], NSColor::systemGreenColor()),
    ]
}

fn to_rgba(c: &NSColor) -> Option<Rgba> {
    let c = c.colorUsingColorSpace(&NSColorSpace::sRGBColorSpace())?;
    Some(Rgba {
        r: c.redComponent() as f32,
        g: c.greenComponent() as f32,
        b: c.blueComponent() as f32,
        a: c.alphaComponent() as f32,
    })
}

/// `NOREN_APPEARANCE=dark|light` pins noren's appearance, whatever the system's: for trying a
/// theme in the other mode, and the gallery screenshots (NORE-522). Call before reading colors.
pub fn apply_appearance_override(mtm: MainThreadMarker) {
    let name = match std::env::var("NOREN_APPEARANCE").as_deref() {
        // SAFETY: the appearance name constants are valid NSStrings.
        Ok("dark") => unsafe { NSAppearanceNameDarkAqua },
        // SAFETY: as above.
        Ok("light") => unsafe { NSAppearanceNameAqua },
        _ => return,
    };
    let app = NSApplication::sharedApplication(mtm);
    app.setAppearance(NSAppearance::appearanceNamed(name).as_deref());
}

/// Dark or light, from the app's effective appearance.
pub fn scheme(mtm: MainThreadMarker) -> ColorScheme {
    let app = NSApplication::sharedApplication(mtm);
    // SAFETY: the appearance name constants are valid NSStrings.
    let names = unsafe { NSArray::from_slice(&[NSAppearanceNameAqua, NSAppearanceNameDarkAqua]) };
    match app
        .effectiveAppearance()
        .bestMatchFromAppearancesWithNames(&names)
    {
        // SAFETY: as above.
        Some(n) if &*n == unsafe { NSAppearanceNameDarkAqua } => ColorScheme::Dark,
        _ => ColorScheme::Light,
    }
}

/// The theme colors for the current appearance, starting from noren's Adwaita defaults so names
/// without a system equivalent (`wm_button_*`) still resolve.
pub fn theme_colors(mtm: MainThreadMarker) -> HashMap<String, ColorExpr> {
    let scheme = scheme(mtm);
    let mut out = noren_css::theme::defaults(scheme);
    let appearance: Retained<NSAppearance> =
        NSApplication::sharedApplication(mtm).effectiveAppearance();
    let resolved: RefCell<Vec<(&'static str, Rgba)>> = RefCell::new(vec![]);
    let block = StackBlock::new(|| {
        for (names, color) in mapping() {
            if let Some(c) = to_rgba(&color) {
                resolved.borrow_mut().extend(names.iter().map(|n| (*n, c)));
            }
        }
    });
    // Dynamic system colors resolve against the current drawing appearance.
    appearance.performAsCurrentDrawingAppearance(&block);
    for (name, c) in resolved.into_inner() {
        out.insert(name.to_string(), ColorExpr::Rgba(c));
    }
    out
}
