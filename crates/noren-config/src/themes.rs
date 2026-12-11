//! The bundled themes (themes/*.css, NORE-517): `noren theme list|print|apply`.

/// A theme: its name, one line about it, and its style sheet.
pub struct Theme {
    pub name: &'static str,
    pub about: &'static str,
    pub css: &'static str,
}

pub const THEMES: &[Theme] = &[
    Theme {
        name: "default",
        about: "the system's look: vibrancy, its colors and accent, light and dark",
        css: crate::DEFAULT_STYLE,
    },
    Theme {
        name: "native",
        about: "like macOS's menu bar: one vibrant strip, menu-style highlights",
        css: include_str!("../../../themes/native.css"),
    },
    Theme {
        name: "noren-mono",
        about: "monochrome blurred islands, after the NixOS waybar it came from",
        css: include_str!("../../../themes/noren-mono.css"),
    },
    Theme {
        name: "minimal",
        about: "text on nothing: no backgrounds, dim when inactive",
        css: include_str!("../../../themes/minimal.css"),
    },
    Theme {
        name: "catppuccin",
        about: "Catppuccin pills: Mocha in dark mode, Latte in light",
        css: include_str!("../../../themes/catppuccin.css"),
    },
    Theme {
        name: "gruvbox",
        about: "Gruvbox pills, dark and light",
        css: include_str!("../../../themes/gruvbox.css"),
    },
    Theme {
        name: "nord",
        about: "Nord pills: Polar Night in dark mode, Snow Storm in light",
        css: include_str!("../../../themes/nord.css"),
    },
    Theme {
        name: "tokyonight",
        about: "Tokyo Night pills: Night in dark mode, Day in light",
        css: include_str!("../../../themes/tokyonight.css"),
    },
];

pub fn find(name: &str) -> Option<&'static Theme> {
    THEMES.iter().find(|t| t.name == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_theme_file_is_bundled() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../themes");
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let name = e.path().file_stem().unwrap().to_string_lossy().to_string();
            assert!(find(&name).is_some(), "themes/{name}.css isn't in THEMES");
        }
        assert!(find("default").is_some_and(|t| t.css.contains("@theme_fg_color")));
    }
}
