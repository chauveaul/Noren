//! tracing setup (NORE-467): `NOREN_LOG` or `RUST_LOG` (full `EnvFilter` directives) win over
//! `--log-level`, which wins over the default (`info`). Output goes to:
//!
//! - `~/Library/Logs/noren/noren.log`, rotated at 2 MB (`noren.log.1`, `.2`, `.3` kept);
//! - the unified log (Console.app, subsystem `io.github.chauveaul.noren`), warnings and errors;
//! - stderr when it's a terminal (running `noren` by hand).
//!
//! A panic writes a crash report next to the log (NORE-465).

use std::fs::{File, OpenOptions};
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result};
use tracing::{field::Visit, Level};
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::layer::{Context as LayerContext, SubscriberExt};
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{EnvFilter, Layer};

use crate::cli::LogLevel;

const ENV_VARS: &[&str] = &["NOREN_LOG", "RUST_LOG"];
/// Rotate past this size.
const MAX_BYTES: u64 = 2 * 1024 * 1024;
/// Rotated files kept (`noren.log.1` … `.N`).
const KEEP: usize = 3;

/// `~/Library/Logs/noren`.
pub fn log_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Library/Logs/noren"))
}

pub fn init(level: Option<LogLevel>) -> Result<()> {
    let from_env = ENV_VARS
        .iter()
        .find_map(|v| std::env::var(v).ok().filter(|s| !s.is_empty()));
    let directives = filter_directives(from_env.as_deref(), level);
    let filter = EnvFilter::try_new(&directives)
        .with_context(|| format!("invalid log filter {directives:?}"))?;
    let file = log_dir().and_then(|d| Rotating::open(&d.join("noren.log")).ok());
    let stderr = std::io::stderr().is_terminal() || file.is_none();
    tracing_subscriber::registry()
        .with(filter)
        .with(stderr.then(|| {
            tracing_subscriber::fmt::layer()
                .with_writer(std::io::stderr)
                .with_target(false)
        }))
        .with(file.map(|f| {
            tracing_subscriber::fmt::layer()
                .with_writer(f)
                .with_ansi(false)
                .with_target(true)
        }))
        .with(OsLog)
        .init();
    install_panic_hook();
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

// ---------- rotating file ----------

struct RotatingInner {
    path: PathBuf,
    file: File,
    size: u64,
}

/// An append-only log file that rotates at [`MAX_BYTES`].
#[derive(Clone)]
pub struct Rotating(Arc<Mutex<RotatingInner>>);

impl Rotating {
    pub fn open(path: &Path) -> std::io::Result<Rotating> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let file = OpenOptions::new().create(true).append(true).open(path)?;
        let size = file.metadata().map(|m| m.len()).unwrap_or(0);
        Ok(Rotating(Arc::new(Mutex::new(RotatingInner {
            path: path.to_path_buf(),
            file,
            size,
        }))))
    }
}

fn rotated(path: &Path, n: usize) -> PathBuf {
    let mut p = path.as_os_str().to_owned();
    p.push(format!(".{n}"));
    PathBuf::from(p)
}

impl RotatingInner {
    fn rotate(&mut self) -> std::io::Result<()> {
        for n in (1..KEEP).rev() {
            let _ = std::fs::rename(rotated(&self.path, n), rotated(&self.path, n + 1));
        }
        let _ = std::fs::rename(&self.path, rotated(&self.path, 1));
        self.file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        self.size = 0;
        Ok(())
    }
}

impl Write for Rotating {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let mut f = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if f.size + buf.len() as u64 > MAX_BYTES {
            f.rotate()?;
        }
        let n = f.file.write(buf)?;
        f.size += n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .file
            .flush()
    }
}

impl<'a> MakeWriter<'a> for Rotating {
    type Writer = Rotating;
    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

// ---------- unified log ----------

/// Sends warnings and errors to os_log (the file has everything).
struct OsLog;

#[derive(Default)]
struct Message(String);

impl Visit for Message {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            self.0.insert_str(0, &format!("{value:?}"));
        } else {
            self.0.push_str(&format!(" {}={value:?}", field.name()));
        }
    }
}

impl<S: tracing::Subscriber> Layer<S> for OsLog {
    fn on_event(&self, event: &tracing::Event<'_>, _ctx: LayerContext<'_, S>) {
        let level = match *event.metadata().level() {
            Level::ERROR => noren_macos::oslog::Level::Error,
            Level::WARN => noren_macos::oslog::Level::Warn,
            _ => return,
        };
        let mut m = Message::default();
        event.record(&mut m);
        noren_macos::oslog::log(level, &format!("{}: {}", event.metadata().target(), m.0));
    }
}

// ---------- crash reports ----------

/// The crash report for a panic, as text.
pub fn crash_report(message: &str, location: &str, thread: &str, backtrace: &str) -> String {
    format!(
        "noren {} crashed\nthread: {thread}\nat: {location}\n\n{message}\n\nbacktrace:\n{backtrace}\n",
        env!("CARGO_PKG_VERSION")
    )
}

fn install_panic_hook() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let message = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "(non-string panic)".into());
        let location = info
            .location()
            .map(|l| format!("{}:{}", l.file(), l.line()))
            .unwrap_or_default();
        let thread = std::thread::current()
            .name()
            .unwrap_or("unnamed")
            .to_string();
        // Module tasks are isolated and restarted (NORE-464); the report still helps.
        tracing::error!(%thread, %location, "panic: {message}");
        if let Some(dir) = log_dir() {
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let bt = std::backtrace::Backtrace::force_capture().to_string();
            let _ = std::fs::create_dir_all(&dir);
            let _ = std::fs::write(
                dir.join(format!("crash-{stamp}.txt")),
                crash_report(&message, &location, &thread, &bt),
            );
        }
        default(info);
    }));
}

/// The newest crash report, for `noren doctor`.
pub fn latest_crash() -> Option<(PathBuf, std::time::SystemTime)> {
    std::fs::read_dir(log_dir()?)
        .ok()?
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("crash-"))
        .filter_map(|e| Some((e.path(), e.metadata().ok()?.modified().ok()?)))
        .max_by_key(|(_, t)| *t)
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

    #[test]
    fn rotates_and_keeps_three() {
        let dir = std::env::temp_dir().join(format!("noren-log-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("noren.log");
        let mut w = Rotating::open(&path).unwrap();
        let chunk = vec![b'x'; 1024 * 1024];
        for _ in 0..9 {
            w.write_all(&chunk).unwrap();
        }
        assert!(path.exists());
        assert!(rotated(&path, 1).exists() && rotated(&path, 3).exists());
        assert!(!rotated(&path, 4).exists(), "only {KEEP} kept");
        assert!(std::fs::metadata(&path).unwrap().len() <= MAX_BYTES);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn crash_reports_carry_the_essentials() {
        let r = crash_report(
            "index out of bounds",
            "src/x.rs:3",
            "main",
            "0: noren::main",
        );
        assert!(r.contains(env!("CARGO_PKG_VERSION")));
        assert!(
            r.contains("src/x.rs:3")
                && r.contains("index out of bounds")
                && r.contains("0: noren::main")
        );
    }
}
