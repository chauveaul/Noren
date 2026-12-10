//! Keyboard layouts as waybar's language modules describe them (`{long}`, `{short}`,
//! `{shortDescription}`, `{variant}`), from macOS input sources. Platform-free: the macOS
//! side reads the sources, this maps them.
//!
//! waybar gets these from the xkb registry ("English (Dvorak)" → `us`, `dvorak`, `en`). macOS
//! names layouts by id (`com.apple.keylayout.Dvorak`), so known Apple layouts map to their xkb
//! layout and variant; others fall back to their first language.

/// An input source as macOS reports it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SourceInfo {
    /// `com.apple.keylayout.US`.
    pub id: String,
    /// "U.S.", "Canadian French - CSA".
    pub name: String,
    /// BCP 47 languages, most relevant first.
    pub languages: Vec<String>,
}

/// waybar's layout fields.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Layout {
    /// `{long}` (and `{}`): the full name.
    pub long: String,
    /// `{short}`, also the CSS class: the xkb layout (`us`, `fr`, `ca`).
    pub short: String,
    /// `{shortDescription}`: the language (`en`, `fr`).
    pub short_description: String,
    /// `{variant}`: the xkb variant (`dvorak`, `mac`), often empty.
    pub variant: String,
}

/// Apple keyboard layouts (`com.apple.keylayout.<name>`) → xkb layout and variant.
const APPLE_LAYOUTS: &[(&str, &str, &str)] = &[
    ("ABC", "us", ""),
    ("US", "us", ""),
    ("USExtended", "us", "alt-intl"),
    ("USInternational-PC", "us", "intl"),
    ("Dvorak", "us", "dvorak"),
    ("DVORAK-QWERTYCMD", "us", "dvorak"),
    ("Dvorak-Left", "us", "dvorak-l"),
    ("Dvorak-Right", "us", "dvorak-r"),
    ("Colemak", "us", "colemak"),
    ("British", "gb", "mac"),
    ("British-PC", "gb", ""),
    ("Australian", "au", ""),
    ("Irish", "ie", ""),
    ("IrishExtended", "ie", ""),
    ("Canadian", "ca", "eng"),
    ("Canadian-CSA", "ca", "multix"),
    ("CanadianFrench-PC", "ca", "fr-legacy"),
    ("French", "fr", "mac"),
    ("French-numerical", "fr", "mac"),
    ("French-PC", "fr", ""),
    ("ABC-AZERTY", "fr", "mac"),
    ("Belgian", "be", ""),
    ("SwissFrench", "ch", "fr"),
    ("SwissGerman", "ch", ""),
    ("German", "de", "mac"),
    ("German-DIN-2137", "de", ""),
    ("ABC-QWERTZ", "de", "mac"),
    ("Austrian", "at", ""),
    ("Italian", "it", "mac"),
    ("Italian-Pro", "it", ""),
    ("Spanish", "es", "mac"),
    ("Spanish-ISO", "es", ""),
    ("Portuguese", "pt", "mac"),
    ("Brazilian", "br", ""),
    ("Brazilian-ABNT2", "br", ""),
    ("Brazilian-Pro", "br", ""),
    ("Dutch", "nl", "mac"),
    ("Danish", "dk", "mac"),
    ("Norwegian", "no", "mac"),
    ("Swedish", "se", ""),
    ("Swedish-Pro", "se", "mac"),
    ("Finnish", "fi", "mac"),
    ("Icelandic", "is", "mac_legacy"),
    ("Polish", "pl", ""),
    ("PolishPro", "pl", ""),
    ("Czech", "cz", ""),
    ("Czech-QWERTY", "cz", "qwerty"),
    ("Slovak", "sk", ""),
    ("Hungarian", "hu", ""),
    ("Romanian", "ro", ""),
    ("Croatian", "hr", ""),
    ("Slovenian", "si", ""),
    ("Estonian", "ee", ""),
    ("Latvian", "lv", ""),
    ("Lithuanian", "lt", ""),
    ("Russian", "ru", "mac"),
    ("RussianWin", "ru", ""),
    ("Russian-Phonetic", "ru", "phonetic"),
    ("Ukrainian", "ua", ""),
    ("Ukrainian-PC", "ua", ""),
    ("Bulgarian", "bg", ""),
    ("Serbian", "rs", ""),
    ("Greek", "gr", ""),
    ("Turkish", "tr", "f"),
    ("Turkish-QWERTY", "tr", ""),
    ("Turkish-QWERTY-PC", "tr", ""),
    ("Hebrew", "il", ""),
    ("Arabic", "ara", ""),
    ("Persian", "ir", ""),
    ("Hindi", "in", ""),
    ("Thai", "th", ""),
    ("Vietnamese", "vn", ""),
    ("2SetKorean", "kr", ""),
];

/// The primary subtag of a BCP 47 tag: `zh-Hans` → `zh`, `hi_Latn` → `hi`.
fn primary(tag: &str) -> String {
    tag.split(['-', '_'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase()
}

/// Maps an input source to waybar's fields.
pub fn layout(s: &SourceInfo) -> Layout {
    let language = s.languages.first().map(|l| primary(l)).unwrap_or_default();
    let known =
        s.id.strip_prefix("com.apple.keylayout.")
            .and_then(|name| APPLE_LAYOUTS.iter().find(|(n, _, _)| *n == name));
    let (short, variant) = match known {
        Some((_, layout, variant)) => (layout.to_string(), variant.to_string()),
        // Input methods and unknown layouts: the language is the best short name there is.
        None => (language.clone(), String::new()),
    };
    Layout {
        long: s.name.clone(),
        short,
        short_description: language,
        variant,
    }
}

/// The layout named `name` (makiwm reports localized names), looked up among the enabled
/// sources; just the name when none matches.
pub fn layout_named(name: &str, enabled: &[SourceInfo]) -> Layout {
    match enabled.iter().find(|s| s.name == name) {
        Some(s) => layout(s),
        None => Layout {
            long: name.to_string(),
            ..Default::default()
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn src(id: &str, name: &str, langs: &[&str]) -> SourceInfo {
        SourceInfo {
            id: id.into(),
            name: name.into(),
            languages: langs.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn apple_layouts_map_to_xkb() {
        // This Mac's two layouts.
        let ca = layout(&src(
            "com.apple.keylayout.Canadian",
            "Canadian",
            &["en", "acf", "fr"],
        ));
        assert_eq!(
            ca,
            Layout {
                long: "Canadian".into(),
                short: "ca".into(),
                short_description: "en".into(),
                variant: "eng".into(),
            }
        );
        let pc = layout(&src(
            "com.apple.keylayout.CanadianFrench-PC",
            "Canadian – PC",
            &["fr", "en"],
        ));
        assert_eq!(
            (pc.short.as_str(), pc.short_description.as_str()),
            ("ca", "fr")
        );
        let dv = layout(&src("com.apple.keylayout.Dvorak", "Dvorak", &["en"]));
        assert_eq!((dv.short.as_str(), dv.variant.as_str()), ("us", "dvorak"));
    }

    #[test]
    fn input_methods_and_unknown_layouts_use_their_language() {
        let ja = layout(&src(
            "com.apple.inputmethod.Kotoeri.RomajiTyping.Japanese",
            "Hiragana",
            &["ja"],
        ));
        assert_eq!(
            (ja.short.as_str(), ja.short_description.as_str()),
            ("ja", "ja")
        );
        let zh = layout(&src(
            "com.apple.inputmethod.SCIM.ITABC",
            "Pinyin – Simplified",
            &["zh-Hans"],
        ));
        assert_eq!(zh.short, "zh");
        let odd = layout(&src("org.example.keylayout.Mine", "Mine", &[]));
        assert_eq!(odd.short, "");
        assert_eq!(odd.long, "Mine");
    }

    #[test]
    fn makiwm_names_resolve_through_enabled_sources() {
        let enabled = [
            src("com.apple.keylayout.US", "U.S.", &["en"]),
            src("com.apple.keylayout.French", "French", &["fr"]),
        ];
        assert_eq!(layout_named("French", &enabled).short, "fr");
        assert_eq!(layout_named("Klingon", &enabled).long, "Klingon");
    }
}
