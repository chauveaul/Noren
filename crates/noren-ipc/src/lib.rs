//! The control protocol between a running bar and `noren msg` (see `docs/adr/005-ipc.md`).
//!
//! Transport: a Unix domain socket, one JSON value per line in each direction. Every request gets
//! exactly one reply line. The signals waybar users bind to (`SIGUSR1` toggles the bar, `SIGUSR2`
//! reloads) map onto the same requests, see [`Request::from_signal`].

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Environment variable that overrides the socket path, for both the bar and `noren msg`.
pub const SOCKET_ENV: &str = "NOREN_SOCKET";

/// A request sent by `noren msg` (or any client) to the running bar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Request {
    /// Report the running version.
    Version,
    /// Re-read config and style (waybar: `SIGUSR2`).
    Reload,
    /// Toggle bar visibility (waybar: `SIGUSR1`).
    Toggle {
        /// Only this bar (its `id`/`name`); all bars when `None`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bar: Option<String>,
    },
    Show {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bar: Option<String>,
    },
    Hide {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bar: Option<String>,
    },
    /// Change `mode` (dock / hide / invisible / overlay) at runtime, like waybar's `bar_id` IPC.
    SetMode { bar: Option<String>, mode: String },
    /// Re-run custom modules that set `"signal": n`. Stands in for waybar's `SIGRTMIN+n`, which
    /// macOS does not have.
    Signal { number: u8 },
}

impl Request {
    /// The request a classic waybar signal stands for, if any.
    pub fn from_signal(signal: i32) -> Option<Self> {
        match signal {
            libc::SIGUSR1 => Some(Self::Toggle { bar: None }),
            libc::SIGUSR2 => Some(Self::Reload),
            _ => None,
        }
    }
}

/// The bar's answer to one [`Request`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reply {
    Ok(Response),
    Err(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Response {
    Handled,
    Version(String),
}

#[derive(Debug, thiserror::Error)]
pub enum CodecError {
    #[error("malformed message: {0}")]
    Json(#[from] serde_json::Error),
}

/// Encodes one message as a single line (no embedded newlines, trailing `\n`).
pub fn encode_line<T: Serialize>(msg: &T) -> String {
    // serde_json never emits raw newlines in compact mode; strings escape them.
    let mut line = serde_json::to_string(msg).expect("protocol types always serialize");
    line.push('\n');
    line
}

/// Decodes one line produced by [`encode_line`].
pub fn decode_line<'a, T: Deserialize<'a>>(line: &'a str) -> Result<T, CodecError> {
    Ok(serde_json::from_str(line.trim_end_matches(['\r', '\n']))?)
}

/// Where the bar listens: `$NOREN_SOCKET`, else `$TMPDIR/noren-<uid>.sock` (the per-user, 0700
/// temp dir on macOS), else `/tmp/noren-<uid>.sock`.
pub fn default_socket_path() -> PathBuf {
    socket_path_from(
        std::env::var_os(SOCKET_ENV).map(PathBuf::from),
        std::env::var_os("TMPDIR").map(PathBuf::from),
        // SAFETY: getuid has no preconditions and cannot fail.
        unsafe { libc::getuid() },
    )
}

fn socket_path_from(explicit: Option<PathBuf>, tmpdir: Option<PathBuf>, uid: u32) -> PathBuf {
    if let Some(p) = explicit.filter(|p| !p.as_os_str().is_empty()) {
        return p;
    }
    let name = format!("noren-{uid}.sock");
    match tmpdir.filter(|d| d.is_absolute()) {
        // sockaddr_un.sun_path is 104 bytes on macOS; fall back if TMPDIR is unusually long.
        Some(dir) if fits_sun_path(&dir.join(&name)) => dir.join(name),
        _ => Path::new("/tmp").join(name),
    }
}

fn fits_sun_path(path: &Path) -> bool {
    path.as_os_str().len() < 104
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_roundtrip_as_single_lines() {
        let reqs = [
            Request::Version,
            Request::Reload,
            Request::Toggle { bar: None },
            Request::Hide {
                bar: Some("bar-0".into()),
            },
            Request::SetMode {
                bar: None,
                mode: "overlay".into(),
            },
            Request::Signal { number: 8 },
        ];
        for req in reqs {
            let line = encode_line(&req);
            assert_eq!(line.matches('\n').count(), 1, "{line:?}");
            assert_eq!(decode_line::<Request>(&line).unwrap(), req);
        }
    }

    #[test]
    fn wire_format_is_stable() {
        assert_eq!(encode_line(&Request::Reload), "\"reload\"\n");
        assert_eq!(
            encode_line(&Request::Toggle { bar: None }),
            "{\"toggle\":{}}\n"
        );
        assert_eq!(
            encode_line(&Reply::Ok(Response::Handled)),
            "{\"ok\":\"handled\"}\n"
        );
    }

    #[test]
    fn waybar_signals_map_to_requests() {
        assert_eq!(
            Request::from_signal(libc::SIGUSR1),
            Some(Request::Toggle { bar: None })
        );
        assert_eq!(Request::from_signal(libc::SIGUSR2), Some(Request::Reload));
        assert_eq!(Request::from_signal(libc::SIGHUP), None);
    }

    #[test]
    fn socket_path_precedence() {
        let tmp = PathBuf::from("/var/folders/ab/xyz/T");
        assert_eq!(
            socket_path_from(Some("/run/x.sock".into()), Some(tmp.clone()), 501),
            PathBuf::from("/run/x.sock")
        );
        assert_eq!(
            socket_path_from(None, Some(tmp.clone()), 501),
            tmp.join("noren-501.sock")
        );
        assert_eq!(
            socket_path_from(Some("".into()), None, 501),
            PathBuf::from("/tmp/noren-501.sock")
        );
        let long = PathBuf::from(format!("/{}", "a".repeat(120)));
        assert_eq!(
            socket_path_from(None, Some(long), 501),
            PathBuf::from("/tmp/noren-501.sock")
        );
    }
}
