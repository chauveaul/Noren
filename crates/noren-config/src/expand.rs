//! `~` and environment variable expansion for path-like config values (`include`, image paths,
//! `menu-file`), standing in for the `wordexp(3)` call waybar makes.

use std::path::{Path, PathBuf};

/// Expands a leading `~` / `~/` and `$VAR` / `${VAR}` references. Unset variables expand to
/// nothing, as in the shell. `\$` keeps a literal dollar sign.
pub fn expand_vars(s: &str, var: &dyn Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(s.len());
    let rest = if s == "~" || s.starts_with("~/") {
        out.push_str(&var("HOME").unwrap_or_default());
        &s[1..]
    } else {
        s
    };
    let mut it = rest.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '\\' if it.peek() == Some(&'$') => {
                out.push('$');
                it.next();
            }
            '$' => match it.peek() {
                Some('{') => {
                    it.next();
                    let name: String = it.by_ref().take_while(|c| *c != '}').collect();
                    out.push_str(&var(&name).unwrap_or_default());
                }
                Some(c) if c.is_ascii_alphabetic() || *c == '_' => {
                    let mut name = String::new();
                    while let Some(c) = it
                        .peek()
                        .filter(|c| c.is_ascii_alphanumeric() || **c == '_')
                    {
                        name.push(*c);
                        it.next();
                    }
                    out.push_str(&var(&name).unwrap_or_default());
                }
                _ => out.push('$'),
            },
            c => out.push(c),
        }
    }
    out
}

/// The process environment, for [`expand_vars`].
pub fn process_var(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

/// Expands `s` into existing paths: `~` and variables first, then a relative path is taken
/// relative to `base`, then glob patterns (`*`, `?`, `[...]`) are matched (sorted, like
/// `wordexp`). A path without glob characters is returned whether or not it exists.
pub fn expand_path(
    s: &str,
    base: Option<&Path>,
    var: &dyn Fn(&str) -> Option<String>,
) -> Vec<PathBuf> {
    let expanded = expand_vars(s, var);
    let path = PathBuf::from(&expanded);
    let path = match base {
        Some(b) if path.is_relative() => b.join(path),
        _ => path,
    };
    let Some(text) = path.to_str() else {
        return vec![path];
    };
    if !text.contains(['*', '?', '[']) {
        return vec![path];
    }
    match glob::glob(text) {
        Ok(paths) => {
            let mut v: Vec<PathBuf> = paths.flatten().collect();
            v.sort();
            v
        }
        Err(_) => vec![path],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(name: &str) -> Option<String> {
        match name {
            "HOME" => Some("/Users/u".into()),
            "XDG_CONFIG_HOME" => Some("/Users/u/.config".into()),
            "THEME" => Some("dark".into()),
            _ => None,
        }
    }

    #[test]
    fn tilde_and_vars() {
        assert_eq!(expand_vars("~/x", &env), "/Users/u/x");
        assert_eq!(expand_vars("~", &env), "/Users/u");
        assert_eq!(expand_vars("a~b", &env), "a~b");
        assert_eq!(
            expand_vars("$XDG_CONFIG_HOME/waybar/$THEME.json", &env),
            "/Users/u/.config/waybar/dark.json"
        );
        assert_eq!(expand_vars("${THEME}s", &env), "darks");
        assert_eq!(expand_vars("$NOPE/x", &env), "/x");
        assert_eq!(expand_vars("cost \\$5 $", &env), "cost $5 $");
    }

    #[test]
    fn globs_and_relative_paths() {
        let dir = std::env::temp_dir().join(format!("noren-expand-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("mods")).unwrap();
        for f in ["b.json", "a.json", "c.txt"] {
            std::fs::write(dir.join("mods").join(f), "{}").unwrap();
        }
        let got = expand_path("mods/*.json", Some(&dir), &env);
        assert_eq!(got, vec![dir.join("mods/a.json"), dir.join("mods/b.json")]);
        assert_eq!(
            expand_path("missing.json", Some(&dir), &env),
            vec![dir.join("missing.json")]
        );
        assert!(expand_path("nothing/*.json", Some(&dir), &env).is_empty());
        assert_eq!(
            expand_path("/abs/x", Some(&dir), &env),
            vec![PathBuf::from("/abs/x")]
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
