//! Where noren looks for `config` and `style.css`.

use std::path::{Path, PathBuf};

/// Config file names tried in each directory, in waybar's order.
pub const CONFIG_NAMES: &[&str] = &["config", "config.jsonc"];
/// Style sheet names tried in each directory.
pub const STYLE_NAMES: &[&str] = &["style.css"];

/// The app directories searched under each base directory, most specific first.
const APP_DIRS: &[&str] = &["noren", "waybar"];

/// The environment the search depends on, injected so tests don't read the real one.
#[derive(Debug, Clone, Default)]
pub struct ConfigEnv {
    pub home: Option<PathBuf>,
    pub xdg_config_home: Option<PathBuf>,
    /// `$XDG_CONFIG_DIRS`, already split on `:`.
    pub xdg_config_dirs: Vec<PathBuf>,
}

impl ConfigEnv {
    pub fn from_process() -> Self {
        let abs = |v: std::ffi::OsString| Some(PathBuf::from(v)).filter(|p| p.is_absolute());
        Self {
            home: std::env::var_os("HOME").and_then(abs),
            xdg_config_home: std::env::var_os("XDG_CONFIG_HOME").and_then(abs),
            xdg_config_dirs: std::env::var_os("XDG_CONFIG_DIRS")
                .map(|v| {
                    std::env::split_paths(&v)
                        .filter(|p| p.is_absolute())
                        .collect()
                })
                .unwrap_or_default(),
        }
    }

    fn base_dirs(&self) -> Vec<PathBuf> {
        let mut bases = Vec::new();
        // waybar uses $XDG_CONFIG_HOME, defaulting to ~/.config. On macOS many dotfiles keep
        // ~/.config even when XDG_CONFIG_HOME is unset, so that default is the same here.
        match (&self.xdg_config_home, &self.home) {
            (Some(x), _) => bases.push(x.clone()),
            (None, Some(h)) => bases.push(h.join(".config")),
            (None, None) => {}
        }
        if let Some(h) = &self.home {
            let dot = h.join(".config");
            if !bases.contains(&dot) {
                bases.push(dot);
            }
        }
        if self.xdg_config_dirs.is_empty() {
            bases.push(PathBuf::from("/etc/xdg"));
        } else {
            bases.extend(self.xdg_config_dirs.iter().cloned());
        }
        // Homebrew's sysconfdir, where a cask/formula could ship a default config.
        bases.push(PathBuf::from("/opt/homebrew/etc/xdg"));
        bases
    }
}

/// Every candidate path for one of `names`, in priority order: for each base directory,
/// `noren/` before `waybar/`, and within a directory, `names` in order.
pub fn search_paths(env: &ConfigEnv, names: &[&str]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for base in env.base_dirs() {
        for app in APP_DIRS {
            for name in names {
                out.push(base.join(app).join(name));
            }
        }
    }
    out
}

/// Environment variable naming the config file, below `-c` and above the search (ADR-004).
pub const CONFIG_ENV: &str = "NOREN_CONFIG";

/// The style sheet names to try for the current appearance: `style-dark.css` or
/// `style-light.css` first, then `style.css` (ADR-002).
pub fn style_names(dark: bool) -> [&'static str; 2] {
    [
        if dark {
            "style-dark.css"
        } else {
            "style-light.css"
        },
        "style.css",
    ]
}

/// The config file: `-c`, then `$NOREN_CONFIG`, then the search paths.
pub fn resolve_config(
    cli: Option<&Path>,
    env: &ConfigEnv,
    var: &dyn Fn(&str) -> Option<String>,
    exists: impl Fn(&Path) -> bool,
) -> Option<PathBuf> {
    if let Some(p) = cli {
        return Some(p.to_path_buf());
    }
    if let Some(p) = var(CONFIG_ENV).filter(|p| !p.is_empty()) {
        return Some(PathBuf::from(crate::expand::expand_vars(&p, var)));
    }
    find_first(env, CONFIG_NAMES, exists)
}

/// The style sheet: `-s`, then the config's own directory, then the search paths. In each
/// directory the appearance-specific sheet comes before `style.css`.
pub fn resolve_style(
    cli: Option<&Path>,
    config: Option<&Path>,
    env: &ConfigEnv,
    dark: bool,
    exists: impl Fn(&Path) -> bool,
) -> Option<PathBuf> {
    if let Some(p) = cli {
        return Some(p.to_path_buf());
    }
    let names = style_names(dark);
    if let Some(dir) = config.and_then(Path::parent) {
        if let Some(p) = names.iter().map(|n| dir.join(n)).find(|p| exists(p)) {
            return Some(p);
        }
    }
    find_first(env, &names, exists)
}

/// The first candidate that exists, if any.
pub fn find_first(
    env: &ConfigEnv,
    names: &[&str],
    exists: impl Fn(&Path) -> bool,
) -> Option<PathBuf> {
    search_paths(env, names).into_iter().find(|p| exists(p))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env() -> ConfigEnv {
        ConfigEnv {
            home: Some("/Users/u".into()),
            ..Default::default()
        }
    }

    #[test]
    fn noren_dir_wins_over_waybar_dir() {
        let paths = search_paths(&env(), CONFIG_NAMES);
        assert_eq!(paths[0], PathBuf::from("/Users/u/.config/noren/config"));
        assert_eq!(
            paths[1],
            PathBuf::from("/Users/u/.config/noren/config.jsonc")
        );
        assert_eq!(paths[2], PathBuf::from("/Users/u/.config/waybar/config"));
        assert!(paths.contains(&PathBuf::from("/etc/xdg/waybar/config.jsonc")));
    }

    #[test]
    fn falls_back_to_waybar_config() {
        let found = find_first(&env(), CONFIG_NAMES, |p| p.ends_with("waybar/config.jsonc"));
        assert_eq!(
            found,
            Some(PathBuf::from("/Users/u/.config/waybar/config.jsonc"))
        );
    }

    #[test]
    fn xdg_config_home_is_searched_before_dot_config() {
        let e = ConfigEnv {
            xdg_config_home: Some("/x".into()),
            ..env()
        };
        let paths = search_paths(&e, STYLE_NAMES);
        assert_eq!(paths[0], PathBuf::from("/x/noren/style.css"));
        assert_eq!(paths[2], PathBuf::from("/Users/u/.config/noren/style.css"));
    }

    #[test]
    fn config_and_style_resolution() {
        let none = |_: &str| None;
        let cfg = resolve_config(
            None,
            &env(),
            &|k: &str| {
                (k == "NOREN_CONFIG")
                    .then(|| "~/dots/bar.jsonc".to_string())
                    .or_else(|| (k == "HOME").then(|| "/Users/u".to_string()))
            },
            |_| false,
        );
        assert_eq!(cfg, Some(PathBuf::from("/Users/u/dots/bar.jsonc")));
        let cli = Path::new("/x/c");
        assert_eq!(
            resolve_config(Some(cli), &env(), &none, |_| true).as_deref(),
            Some(cli)
        );
        assert_eq!(resolve_config(None, &env(), &none, |_| false), None);

        let dots = Path::new("/d/config");
        let has = |p: &Path| p == Path::new("/d/style.css") || p.ends_with("noren/style-dark.css");
        assert_eq!(
            resolve_style(None, Some(dots), &env(), true, has),
            Some(PathBuf::from("/d/style.css")),
            "the config's directory comes first"
        );
        assert_eq!(
            resolve_style(None, None, &env(), true, has),
            Some(PathBuf::from("/Users/u/.config/noren/style-dark.css"))
        );
        assert_eq!(
            resolve_style(None, None, &env(), false, |p| p
                .ends_with("waybar/style.css")),
            Some(PathBuf::from("/Users/u/.config/waybar/style.css"))
        );
    }

    #[test]
    fn xdg_config_dirs_replace_etc_xdg() {
        let e = ConfigEnv {
            xdg_config_dirs: vec!["/opt/cfg".into()],
            ..env()
        };
        let paths = search_paths(&e, STYLE_NAMES);
        assert!(paths.contains(&PathBuf::from("/opt/cfg/waybar/style.css")));
        assert!(!paths.iter().any(|p| p.starts_with("/etc/xdg")));
    }
}
