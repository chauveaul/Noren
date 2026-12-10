//! tracing setup: `NOREN_LOG` or `RUST_LOG` (full `EnvFilter` directives) win over `--log-level`,
//! which wins over the default (`info`).

use anyhow::{Context, Result};
use tracing_subscriber::EnvFilter;

use crate::cli::LogLevel;

const ENV_VARS: &[&str] = &["NOREN_LOG", "RUST_LOG"];

pub fn init(level: Option<LogLevel>) -> Result<()> {
    let from_env = ENV_VARS
        .iter()
        .find_map(|v| std::env::var(v).ok().filter(|s| !s.is_empty()));
    let directives = filter_directives(from_env.as_deref(), level);
    let filter = EnvFilter::try_new(&directives)
        .with_context(|| format!("invalid log filter {directives:?}"))?;
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .with_target(false)
        .init();
    Ok(())
}

/// The filter string actually used, kept separate from `init` so it can be tested.
fn filter_directives(from_env: Option<&str>, level: Option<LogLevel>) -> String {
    if let Some(env) = from_env {
        return env.to_owned();
    }
    let level = match level.unwrap_or(LogLevel::Info) {
        LogLevel::Trace => "trace",
        LogLevel::Debug => "debug",
        LogLevel::Info => "info",
        LogLevel::Warning => "warn",
        LogLevel::Error | LogLevel::Critical => "error",
        LogLevel::Off => "off",
    };
    level.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_beats_flag_beats_default() {
        assert_eq!(
            filter_directives(Some("noren_css=trace"), Some(LogLevel::Error)),
            "noren_css=trace"
        );
        assert_eq!(filter_directives(None, Some(LogLevel::Warning)), "warn");
        assert_eq!(filter_directives(None, Some(LogLevel::Critical)), "error");
        assert_eq!(filter_directives(None, None), "info");
    }

    #[test]
    fn every_level_is_a_valid_filter() {
        for l in [
            LogLevel::Trace,
            LogLevel::Debug,
            LogLevel::Info,
            LogLevel::Warning,
            LogLevel::Error,
            LogLevel::Critical,
            LogLevel::Off,
        ] {
            assert!(EnvFilter::try_new(filter_directives(None, Some(l))).is_ok());
        }
    }
}
