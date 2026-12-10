//! noren's own user-facing text, localized (NORE-486). Messages live in Fluent files,
//! `locales/<lang>/noren.ftl`, compiled in. This reads the subset noren uses: comments,
//! `id = text` messages (indented lines continue them) and `{ $var }` placeables, so moving to
//! fluent-rs later needs no change to the files.
//!
//! The language is picked once at start ([`set_languages`]): `NOREN_LANG`, then macOS's
//! preferred languages, then English.

use std::collections::HashMap;
use std::sync::OnceLock;

const LOCALES: &[(&str, &str)] = &[
    ("en", include_str!("../locales/en/noren.ftl")),
    ("fr", include_str!("../locales/fr/noren.ftl")),
];

/// A parsed `.ftl` file: message id → pattern.
pub fn parse(src: &str) -> HashMap<String, String> {
    let mut out: HashMap<String, String> = HashMap::new();
    let mut current: Option<String> = None;
    for line in src.lines() {
        if line.starts_with('#') || line.trim().is_empty() {
            current = None;
            continue;
        }
        if line.starts_with(' ') {
            if let Some(id) = &current {
                let v = out.entry(id.clone()).or_default();
                if !v.is_empty() {
                    v.push('\n');
                }
                v.push_str(line.trim());
            }
            continue;
        }
        if let Some((id, value)) = line.split_once('=') {
            let id = id.trim().to_string();
            out.insert(id.clone(), value.trim().to_string());
            current = Some(id);
        }
    }
    out
}

/// `pattern` with `{ $name }` placeables filled from `args` (unknown ones are left as written).
pub fn format(pattern: &str, args: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(pattern.len());
    let mut rest = pattern;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let Some(end) = rest[start..].find('}') else {
            out.push_str(&rest[start..]);
            return out;
        };
        let inner = rest[start + 1..start + end].trim();
        match inner
            .strip_prefix('$')
            .and_then(|n| args.iter().find(|(k, _)| *k == n))
        {
            Some((_, v)) => out.push_str(v),
            None => out.push_str(&rest[start..=start + end]),
        }
        rest = &rest[start + end + 1..];
    }
    out.push_str(rest);
    out
}

struct Catalog {
    lang: &'static str,
    messages: HashMap<String, String>,
    english: HashMap<String, String>,
}

static CATALOG: OnceLock<Catalog> = OnceLock::new();

/// The first of `preferred` (BCP 47 tags such as `fr-CH`, or `fr_FR.UTF-8`) noren has, else
/// English.
pub fn pick(preferred: &[String]) -> &'static str {
    preferred
        .iter()
        .filter_map(|tag| {
            let lang = tag
                .split(['-', '_', '.'])
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            LOCALES.iter().find(|(l, _)| *l == lang).map(|(l, _)| *l)
        })
        .next()
        .unwrap_or("en")
}

/// Chooses the language, once; later calls are ignored. Without a call, English.
pub fn set_languages(preferred: &[String]) {
    let lang = pick(preferred);
    let _ = CATALOG.set(load(lang));
}

fn load(lang: &'static str) -> Catalog {
    let src = |l: &str| LOCALES.iter().find(|(x, _)| *x == l).map(|(_, s)| *s);
    Catalog {
        lang,
        messages: parse(src(lang).unwrap_or("")),
        english: parse(src("en").unwrap_or("")),
    }
}

/// The language in use.
pub fn language() -> &'static str {
    CATALOG.get_or_init(|| load("en")).lang
}

/// Message `id` with `args`, in the chosen language, else English, else the id itself.
pub fn tr(id: &str, args: &[(&str, &str)]) -> String {
    let c = CATALOG.get_or_init(|| load("en"));
    match c.messages.get(id).or_else(|| c.english.get(id)) {
        Some(p) => format(p, args),
        None => id.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn vars(p: &str) -> BTreeSet<String> {
        p.split('{')
            .skip(1)
            .filter_map(|s| s.split('}').next())
            .map(|s| s.trim().to_string())
            .collect()
    }

    #[test]
    fn every_locale_has_every_message_with_the_same_variables() {
        let en = parse(LOCALES[0].1);
        assert!(en.len() > 20);
        for (lang, src) in &LOCALES[1..] {
            let other = parse(src);
            let missing: Vec<_> = en.keys().filter(|k| !other.contains_key(*k)).collect();
            let extra: Vec<_> = other.keys().filter(|k| !en.contains_key(*k)).collect();
            assert!(
                missing.is_empty() && extra.is_empty(),
                "{lang}: missing {missing:?}, extra {extra:?}"
            );
            for (id, p) in &en {
                assert_eq!(vars(p), vars(&other[id]), "{lang}: {id}");
            }
        }
    }

    #[test]
    fn parses_and_formats() {
        let m = parse("# c\na = one { $x } two\nb =\n    multi\n    line\n");
        assert_eq!(m["a"], "one { $x } two");
        assert_eq!(m["b"], "multi\nline");
        assert_eq!(format(&m["a"], &[("x", "1")]), "one 1 two");
        assert_eq!(format("{ $y } {", &[]), "{ $y } {");
    }

    #[test]
    fn picks_languages() {
        let v = |s: &[&str]| s.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(pick(&v(&["fr-CH", "en"])), "fr");
        assert_eq!(pick(&v(&["de-DE", "fr_FR.UTF-8"])), "fr");
        assert_eq!(pick(&v(&["ja"])), "en");
        assert_eq!(pick(&[]), "en");
    }
}
