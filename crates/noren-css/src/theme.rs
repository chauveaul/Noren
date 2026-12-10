//! GTK theme colors (`@theme_bg_color`, `@borders`, …). Waybar themes reference these without
//! defining them because GTK's theme provides them. noren supplies Adwaita's values as
//! defaults; `noren-macos` overrides them with system colors (accent, label, separator) and
//! updates them live when the appearance or accent color changes.

use std::collections::HashMap;

use crate::color::{ColorExpr, Rgba};
use crate::stylesheet::ColorScheme;

/// Adwaita (GTK 3.24) values: (name, dark, light).
const ADWAITA: &[(&str, u32, u32)] = &[
    ("theme_fg_color", 0xeeeeec, 0x2e3436),
    ("theme_text_color", 0xffffff, 0x000000),
    ("theme_bg_color", 0x353535, 0xf6f5f4),
    ("theme_base_color", 0x2d2d2d, 0xffffff),
    ("theme_selected_bg_color", 0x15539e, 0x3584e4),
    ("theme_selected_fg_color", 0xffffff, 0xffffff),
    ("insensitive_bg_color", 0x323232, 0xfaf9f8),
    ("insensitive_fg_color", 0x919190, 0x929595),
    ("insensitive_base_color", 0x2d2d2d, 0xffffff),
    ("theme_unfocused_fg_color", 0xeeeeec, 0x2e3436),
    ("theme_unfocused_text_color", 0xffffff, 0x000000),
    ("theme_unfocused_bg_color", 0x353535, 0xf6f5f4),
    ("theme_unfocused_base_color", 0x2d2d2d, 0xfcfcfc),
    ("theme_unfocused_selected_bg_color", 0x15539e, 0x3584e4),
    ("theme_unfocused_selected_fg_color", 0xffffff, 0xffffff),
    ("unfocused_insensitive_color", 0x919190, 0xcdc7c2),
    ("borders", 0x1b1b1b, 0xcdc7c2),
    ("unfocused_borders", 0x1c1c1c, 0xcdc7c2),
    ("warning_color", 0xc3c3c3, 0xf57900),
    ("error_color", 0xcc0000, 0xcc0000),
    ("success_color", 0x26ab62, 0x33d17a),
    ("content_view_bg", 0x2d2d2d, 0xffffff),
    ("text_view_bg", 0x1e1e1e, 0xffffff),
    ("wm_title", 0xeeeeec, 0x2e3436),
    ("wm_unfocused_title", 0x919190, 0x929595),
    ("wm_highlight", 0x303030, 0xffffff),
    ("wm_borders", 0x1b1b1b, 0xcdc7c2),
    ("wm_unfocused_borders", 0x1c1c1c, 0xcdc7c2),
    ("wm_bg", 0x353535, 0xf6f5f4),
    ("wm_unfocused_bg", 0x353535, 0xf6f5f4),
    ("wm_button_hover_color_a", 0x454545, 0xffffff),
    ("wm_button_hover_color_b", 0x353535, 0xf6f5f4),
    ("wm_button_active_color_a", 0x2a2a2a, 0xd6d1cd),
    ("wm_button_active_color_b", 0x2a2a2a, 0xd6d1cd),
    ("wm_button_active_color_c", 0x2a2a2a, 0xd6d1cd),
];

pub fn is_theme_color(name: &str) -> bool {
    ADWAITA.iter().any(|(n, _, _)| *n == name)
}

/// Default theme colors for a scheme. `noren-macos` overrides entries with system colors.
pub fn defaults(scheme: ColorScheme) -> HashMap<String, ColorExpr> {
    ADWAITA
        .iter()
        .map(|&(name, dark, light)| {
            let v = if scheme == ColorScheme::Dark {
                dark
            } else {
                light
            };
            let c = Rgba::from_u8((v >> 16) as u8, (v >> 8) as u8, v as u8, 1.0);
            (name.to_string(), ColorExpr::Rgba(c))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_cover_every_name() {
        let d = defaults(ColorScheme::Dark);
        assert_eq!(d.len(), ADWAITA.len());
        assert!(is_theme_color("theme_bg_color"));
        assert!(!is_theme_color("bg"));
        assert_eq!(
            d["theme_bg_color"],
            ColorExpr::Rgba(Rgba::from_u8(0x35, 0x35, 0x35, 1.0))
        );
    }
}
