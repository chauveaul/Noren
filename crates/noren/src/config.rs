//! Finding and loading the config and style for the running bar: CLI paths, `$NOREN_CONFIG`,
//! the XDG search (ADR-004) and the bundled defaults when nothing is found (NORE-199).

use std::path::{Path, PathBuf};

use noren_config::{ConfigEnv, Loaded, Severity};
use noren_css::Stylesheet;
use serde_json::Value;

/// Where the config and style come from, re-resolved on reload and appearance changes.
#[derive(Debug, Clone)]
pub struct Sources {
    pub cli_config: Option<PathBuf>,
    pub cli_style: Option<PathBuf>,
    /// waybar's `-b`: only bars whose `id` (or `name`) matches.
    pub bar_filter: Option<String>,
    pub env: ConfigEnv,
}

impl Sources {
    pub fn new(
        cli_config: Option<PathBuf>,
        cli_style: Option<PathBuf>,
        bar_filter: Option<String>,
    ) -> Self {
        Sources {
            cli_config,
            cli_style,
            bar_filter,
            env: ConfigEnv::from_process(),
        }
    }

    /// The config file, or `None` for the bundled default.
    pub fn config_path(&self) -> Option<PathBuf> {
        noren_config::resolve_config(
            self.cli_config.as_deref(),
            &self.env,
            &noren_config::expand::process_var,
            Path::is_file,
        )
    }

    /// The style sheet for the appearance, or `None` for the bundled default.
    pub fn style_path(&self, config: Option<&Path>, dark: bool) -> Option<PathBuf> {
        noren_config::resolve_style(
            self.cli_style.as_deref(),
            config,
            &self.env,
            dark,
            Path::is_file,
        )
    }
}

/// Loads the config at `path` (or the bundled default) with its includes, applies `-b`, and
/// logs include warnings and validation findings.
pub fn load(
    path: Option<&Path>,
    bar_filter: Option<&str>,
) -> Result<Loaded, noren_config::LoadError> {
    let mut loaded = match path {
        Some(p) => noren_config::load(p, &noren_config::expand::process_var)?,
        None => Loaded {
            value: noren_config::load::parse_str(
                noren_config::DEFAULT_CONFIG,
                Path::new("<default config>"),
            )?,
            files: vec![],
            warnings: vec![],
        },
    };
    for w in &loaded.warnings {
        tracing::warn!("{w}");
    }
    for d in noren_config::validate(&loaded.value, &|k| noren_modules::find(k).is_some()) {
        match d.severity {
            Severity::Error => tracing::error!("{}: {}", d.location, d.message),
            Severity::Warning => tracing::warn!("{}: {}", d.location, d.message),
            Severity::Info => tracing::debug!("{}: {}", d.location, d.message),
        }
    }
    if let Some(id) = bar_filter {
        loaded.value = filter_bars(loaded.value, id);
    }
    Ok(loaded)
}

/// Keeps only the bars whose `id` (or, failing that, `name`) is `id`.
pub fn filter_bars(config: Value, id: &str) -> Value {
    let matches = |b: &Value| {
        b.get("id")
            .or_else(|| b.get("name"))
            .and_then(Value::as_str)
            == Some(id)
    };
    match config {
        Value::Array(bars) => {
            let kept: Vec<Value> = bars.into_iter().filter(matches).collect();
            if kept.is_empty() {
                tracing::warn!("no bar has id {id:?} (-b)");
            }
            Value::Array(kept)
        }
        bar if matches(&bar) => bar,
        _ => {
            tracing::warn!("the bar's id isn't {id:?} (-b); no bar to show");
            Value::Array(vec![])
        }
    }
}

/// Loads a style sheet (or the bundled default), logging its diagnostics.
pub fn load_style(path: Option<&Path>) -> Stylesheet {
    let sheet = match path {
        Some(p) => match Stylesheet::load(p) {
            Ok(s) => s,
            Err(e) => {
                tracing::error!("can't read {}: {e}; using the default style", p.display());
                Stylesheet::parse(noren_config::DEFAULT_STYLE, None)
            }
        },
        None => {
            tracing::info!("no style.css found; using the default style");
            Stylesheet::parse(noren_config::DEFAULT_STYLE, None)
        }
    };
    for d in &sheet.diagnostics {
        match d.severity {
            noren_css::Severity::Error => tracing::error!("{d}"),
            noren_css::Severity::Warning => tracing::warn!("{d}"),
            noren_css::Severity::Info => tracing::debug!("{d}"),
        }
    }
    sheet
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn bar_filter() {
        let c = json!([{"id": "a"}, {"name": "b"}, {"id": "c", "name": "b"}]);
        assert_eq!(filter_bars(c.clone(), "b"), json!([{"name": "b"}]));
        assert_eq!(filter_bars(c, "zz"), json!([]));
        assert_eq!(filter_bars(json!({"id": "x"}), "x"), json!({"id": "x"}));
        assert_eq!(filter_bars(json!({"id": "x"}), "y"), json!([]));
    }

    #[test]
    fn bundled_defaults_are_clean() {
        let v =
            noren_config::load::parse_str(noren_config::DEFAULT_CONFIG, Path::new("d")).unwrap();
        assert!(v.is_object());
        let s = Stylesheet::parse(noren_config::DEFAULT_STYLE, None);
        let bad: Vec<_> = s
            .diagnostics_at_least(noren_css::Severity::Warning)
            .collect();
        assert!(bad.is_empty(), "{bad:#?}");
    }
}
