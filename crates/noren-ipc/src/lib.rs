//! The control protocol between a running bar and `noren msg` (see `docs/adr/005-ipc.md`).
//!
//! Transport: a Unix domain socket, one JSON value per line in each direction. Every request gets
//! exactly one reply line. The signals waybar users bind to (`SIGUSR1` toggles the bar, `SIGUSR2`
//! reloads) map onto the same requests, see [`Request::from_signal`].

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Environment variable that overrides the socket path, for both the bar and `noren msg`.
pub const SOCKET_ENV: &str = "NOREN_SOCKET";

/// The protocol version, bumped when a request or response gains a field or variant (the
/// protocol only grows: old clients keep working). `noren msg protocol` prints it.
pub const PROTOCOL_VERSION: u32 = 3;

/// A request sent by `noren msg` (or any client) to the running bar.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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
    /// The protocol version ([`PROTOCOL_VERSION`]).
    Protocol,
    /// Re-read now: every module, or those whose config name (`battery#bat2`) or type
    /// (`battery`) is `module`.
    Update {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        module: Option<String>,
    },
    /// Push output to a `custom` module, as if its script printed `value` (a JSON object with
    /// `text`, `tooltip`, `class`, `alt`, `percentage`).
    Set {
        module: String,
        value: serde_json::Value,
    },
    /// Run a module's internal action (the `actions` map's values, e.g. `mode`).
    Action { module: String, action: String },
    /// Open a module's `menu-file` menu at the pointer, as its `menu` click would (protocol 3).
    Menu {
        module: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bar: Option<String>,
    },
    /// The running modules.
    List,
    /// Bars and modules with their current output.
    State,
    /// One bar's style tree with ids, classes and states, for CSS debugging.
    Inspect {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bar: Option<String>,
        /// Selector coverage instead of the tree: which rules match nothing (NORE-425).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        selectors: bool,
    },
    /// Keep the connection open and receive one [`Event`] line per module update.
    Subscribe,
    /// The debug overlay: outline every box (leaves magenta, boxes cyan).
    Debug { layout: bool },
    /// Write a bar, drawn offscreen, to a PNG at `path` (an absolute path the bar's process
    /// can write).
    Screenshot { path: String, bar: Option<String> },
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
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reply {
    Ok(Response),
    Err(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Response {
    Handled,
    Version(String),
    Protocol(u32),
    Modules(Vec<ModuleState>),
    State(State),
    /// An indented tree dump.
    Tree(String),
    /// `subscribe` accepted: [`Event`] lines follow.
    Subscribed,
}

/// A running module and what it shows.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ModuleState {
    /// The config name: `custom/media`, `battery#bat2`.
    pub name: String,
    /// The bars (`id`, `name` or display) showing it.
    pub bars: Vec<String>,
    pub visible: bool,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tooltip: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub classes: Vec<String>,
    /// Updates in the last minute (how chatty the module is).
    #[serde(default)]
    pub updates_per_minute: u32,
}

/// A bar's state.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct BarState {
    /// `id`, else `name`, else `bar-<n>`.
    pub id: String,
    pub display: String,
    pub visible: bool,
    pub mode: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct State {
    pub version: String,
    pub protocol: u32,
    pub config: Option<PathBuf>,
    pub style: Option<PathBuf>,
    /// The config or style error shown in the bar, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub bars: Vec<BarState>,
    pub modules: Vec<ModuleState>,
}

/// A `subscribe` stream line.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Event {
    /// A module's output changed.
    Module(ModuleState),
    /// Config or style reloaded (`error` set when it failed and the last good one stays).
    Reloaded {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    /// A bar was shown or hidden.
    Visibility { bar: String, visible: bool },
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
            Request::Protocol,
            Request::Update {
                module: Some("battery".into()),
            },
            Request::Set {
                module: "custom/x".into(),
                value: serde_json::json!({"text": "hi"}),
            },
            Request::Action {
                module: "clock".into(),
                action: "mode".into(),
            },
            Request::List,
            Request::State,
            Request::Inspect {
                bar: None,
                selectors: false,
            },
            Request::Inspect {
                bar: None,
                selectors: true,
            },
            Request::Menu {
                module: "custom/power".into(),
                bar: None,
            },
            Request::Subscribe,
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
        assert_eq!(
            encode_line(&Request::Set {
                module: "custom/x".into(),
                value: serde_json::json!({"text": "a"})
            }),
            "{\"set\":{\"module\":\"custom/x\",\"value\":{\"text\":\"a\"}}}\n"
        );
        assert_eq!(
            encode_line(&Request::Update { module: None }),
            "{\"update\":{}}\n"
        );
        let ev = Event::Visibility {
            bar: "main".into(),
            visible: false,
        };
        assert_eq!(
            encode_line(&ev),
            "{\"visibility\":{\"bar\":\"main\",\"visible\":false}}\n"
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
