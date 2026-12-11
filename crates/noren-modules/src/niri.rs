//! A client for niri's IPC, which makiwm speaks (NORE-256): one JSON request line, one reply
//! line, or `"EventStream"` for a stream of events.
//!
//! noren talks to makiwm with its own serde types: makiwm's `niri-ipc` crate is GPL-3.0
//! (ADR-005, deny.toml). Only the fields the modules use are modelled; unknown fields and
//! events are ignored, so newer makiwm versions keep working.
//!
//! [`subscribe`] gives every `niri/*` module one shared, live [`State`]: the first subscriber
//! starts a task that connects, reads the event stream and reconnects with backoff when makiwm
//! restarts or isn't running yet (`connected: false` meanwhile).

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

use serde::Deserialize;
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt};

/// The socket: `$NIRI_SOCKET`, `$MAKIWM_SOCKET`, else makiwm's default
/// `/tmp/makiwm-<uid>.sock`. noren usually starts from launchd without makiwm's environment,
/// so the default path matters (NORE-258).
pub fn socket_path() -> Option<PathBuf> {
    ["NIRI_SOCKET", "MAKIWM_SOCKET"]
        .iter()
        .find_map(|k| std::env::var_os(k).filter(|v| !v.is_empty()))
        .map(PathBuf::from)
        .or_else(|| {
            // SAFETY: getuid has no preconditions.
            let uid = unsafe { libc::getuid() };
            let p = PathBuf::from(format!("/tmp/makiwm-{uid}.sock"));
            p.exists().then_some(p)
        })
}

/// Sends one request (`"Outputs"`, `{"Action": …}`) and returns the reply's `Ok` value.
pub fn request(req: &Value) -> Option<Value> {
    let path = socket_path()?;
    let mut s = UnixStream::connect(path).ok()?;
    s.set_read_timeout(Some(Duration::from_millis(500))).ok()?;
    s.set_write_timeout(Some(Duration::from_millis(500))).ok()?;
    let mut line = req.to_string();
    line.push('\n');
    s.write_all(line.as_bytes()).ok()?;
    let mut reply = String::new();
    BufReader::new(&s).read_line(&mut reply).ok()?;
    let v: Value = serde_json::from_str(&reply).ok()?;
    v.get("Ok").cloned()
}

/// An output as the compositor names and places it (logical, top-left origin).
#[derive(Debug, Clone, PartialEq)]
pub struct Output {
    pub name: String,
    pub model: String,
    pub rect: Option<(f64, f64, f64, f64)>,
}

/// Parses an `Outputs` reply.
pub fn parse_outputs(ok: &Value) -> Vec<Output> {
    let Some(map) = ok.get("Outputs").and_then(Value::as_object) else {
        return vec![];
    };
    let mut out: Vec<Output> = map
        .iter()
        .map(|(key, o)| {
            let s = |k: &str| {
                o.get(k)
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string()
            };
            let name = Some(s("name"))
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| key.clone());
            let rect = o.get("logical").and_then(|l| {
                let f = |k: &str| l.get(k).and_then(Value::as_f64);
                Some((f("x")?, f("y")?, f("width")?, f("height")?))
            });
            Output {
                name,
                model: s("model"),
                rect,
            }
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// The connected outputs, or empty when no compositor answers.
pub fn outputs() -> Vec<Output> {
    request(&Value::String("Outputs".into()))
        .map(|ok| parse_outputs(&ok))
        .unwrap_or_default()
}

/// A workspace (niri's `Workspace`).
#[derive(Debug, Clone, PartialEq, Deserialize, Default)]
#[serde(default)]
pub struct Workspace {
    pub id: u64,
    /// 1-based index on its output.
    pub idx: u32,
    pub name: Option<String>,
    pub output: Option<String>,
    pub is_urgent: bool,
    /// Shown on its output.
    pub is_active: bool,
    /// The one workspace with keyboard focus.
    pub is_focused: bool,
    pub active_window_id: Option<u64>,
}

impl Workspace {
    /// waybar's `{value}`: the name, or the index for unnamed workspaces.
    pub fn value(&self) -> String {
        self.name.clone().unwrap_or_else(|| self.idx.to_string())
    }
}

/// A window (niri's `Window`).
#[derive(Debug, Clone, PartialEq, Deserialize, Default)]
#[serde(default)]
pub struct Window {
    pub id: u64,
    pub title: Option<String>,
    /// makiwm: the app's bundle id.
    pub app_id: Option<String>,
    pub pid: Option<i32>,
    pub workspace_id: Option<u64>,
    pub is_focused: bool,
    pub is_floating: bool,
    pub is_urgent: bool,
    pub layout: Option<WindowLayout>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Default)]
#[serde(default)]
pub struct WindowLayout {
    /// (column, row), 1-based, for tiled windows.
    pub pos_in_scrolling_layout: Option<(usize, usize)>,
}

impl Window {
    /// Column and row in the scrolling layout, for ordering.
    pub fn position(&self) -> Option<(usize, usize)> {
        self.layout.as_ref()?.pos_in_scrolling_layout
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize, Default)]
#[serde(default)]
pub struct KeyboardLayouts {
    pub names: Vec<String>,
    pub current_idx: usize,
}

/// The compositor's state as the event stream describes it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct State {
    /// Connected and past the first full state.
    pub connected: bool,
    pub workspaces: Vec<Workspace>,
    pub windows: Vec<Window>,
    pub keyboard: Option<KeyboardLayouts>,
    pub overview_open: bool,
}

impl State {
    pub fn focused_window(&self) -> Option<&Window> {
        self.windows.iter().find(|w| w.is_focused)
    }

    /// Applies one event line. Returns false for events that change nothing noren shows.
    pub fn apply(&mut self, ev: &Value) -> bool {
        let Some((kind, body)) = ev.as_object().and_then(|o| o.iter().next()) else {
            return false;
        };
        let u = |k: &str| body.get(k).and_then(Value::as_u64);
        let b = |k: &str| body.get(k).and_then(Value::as_bool).unwrap_or(false);
        let parse = |k: &str| body.get(k).cloned().unwrap_or(Value::Null);
        match kind.as_str() {
            "WorkspacesChanged" => {
                self.workspaces = serde_json::from_value(parse("workspaces")).unwrap_or_default();
            }
            "WorkspaceUrgencyChanged" => {
                let id = u("id");
                for w in &mut self.workspaces {
                    if Some(w.id) == id {
                        w.is_urgent = b("urgent");
                    }
                }
            }
            "WorkspaceActivated" => {
                let Some(id) = u("id") else { return false };
                let output = self
                    .workspaces
                    .iter()
                    .find(|w| w.id == id)
                    .and_then(|w| w.output.clone());
                let focused = b("focused");
                for w in &mut self.workspaces {
                    if w.output == output {
                        w.is_active = w.id == id;
                    }
                    if focused {
                        w.is_focused = w.id == id;
                    }
                }
            }
            "WorkspaceActiveWindowChanged" => {
                let id = u("workspace_id");
                for w in &mut self.workspaces {
                    if Some(w.id) == id {
                        w.active_window_id = u("active_window_id");
                    }
                }
            }
            "WindowsChanged" => {
                self.windows = serde_json::from_value(parse("windows")).unwrap_or_default();
            }
            "WindowOpenedOrChanged" => {
                let Ok(win) = serde_json::from_value::<Window>(parse("window")) else {
                    return false;
                };
                if win.is_focused {
                    for w in &mut self.windows {
                        w.is_focused = false;
                    }
                }
                match self.windows.iter_mut().find(|w| w.id == win.id) {
                    Some(w) => *w = win,
                    None => self.windows.push(win),
                }
            }
            "WindowClosed" => {
                let id = u("id");
                self.windows.retain(|w| Some(w.id) != id);
            }
            "WindowFocusChanged" => {
                let id = u("id");
                for w in &mut self.windows {
                    w.is_focused = Some(w.id) == id;
                }
            }
            "WindowUrgencyChanged" => {
                let id = u("id");
                for w in &mut self.windows {
                    if Some(w.id) == id {
                        w.is_urgent = b("urgent");
                    }
                }
            }
            "WindowLayoutsChanged" => {
                let Some(changes) = body.get("changes").and_then(Value::as_array) else {
                    return false;
                };
                let mut any = false;
                for c in changes {
                    let (Some(id), Some(layout)) = (c.get(0).and_then(Value::as_u64), c.get(1))
                    else {
                        continue;
                    };
                    let layout: WindowLayout =
                        serde_json::from_value(layout.clone()).unwrap_or_default();
                    if let Some(w) = self.windows.iter_mut().find(|w| w.id == id) {
                        // Only the order matters to noren, not sizes.
                        if w.position() != layout.pos_in_scrolling_layout {
                            w.layout = Some(layout);
                            any = true;
                        }
                    }
                }
                return any;
            }
            "KeyboardLayoutsChanged" => {
                self.keyboard = serde_json::from_value(parse("keyboard_layouts")).ok();
            }
            "KeyboardLayoutSwitched" => {
                let Some(k) = &mut self.keyboard else {
                    return false;
                };
                k.current_idx = u("idx").unwrap_or(0) as usize;
            }
            "OverviewOpenedOrClosed" => self.overview_open = b("is_open"),
            _ => return false,
        }
        true
    }
}

/// Sends one request asynchronously (actions from clicks) and returns the reply's `Ok` value.
pub async fn send(req: Value) -> Result<Value, String> {
    let path = socket_path().ok_or("makiwm isn't running (no niri socket)")?;
    send_to(&path, req).await
}

/// [`send`] to a given socket.
pub async fn send_to(path: &std::path::Path, req: Value) -> Result<Value, String> {
    let io = async {
        let mut s = tokio::net::UnixStream::connect(path).await?;
        let mut line = req.to_string();
        line.push('\n');
        s.write_all(line.as_bytes()).await?;
        let mut reply = String::new();
        tokio::io::BufReader::new(s).read_line(&mut reply).await?;
        Ok::<_, std::io::Error>(reply)
    };
    let reply = tokio::time::timeout(Duration::from_secs(2), io)
        .await
        .map_err(|_| "makiwm didn't answer".to_string())?
        .map_err(|e| e.to_string())?;
    let v: Value = serde_json::from_str(&reply).map_err(|e| e.to_string())?;
    match (v.get("Ok"), v.get("Err")) {
        (Some(ok), _) => Ok(ok.clone()),
        (_, Some(e)) => Err(e.as_str().unwrap_or("error").to_string()),
        _ => Err(format!("unexpected reply {v}")),
    }
}

/// Runs an action (`{"FocusWorkspace": {"reference": {"Id": 3}}}`), logging failures.
pub async fn action(action: Value) {
    let req = serde_json::json!({ "Action": action });
    if let Err(e) = send(req.clone()).await {
        tracing::warn!("niri action {req}: {e}");
    }
}

/// The shared, live compositor state. Must be called inside the tokio runtime.
pub fn subscribe() -> crate::schedule::Subscription<State> {
    subscribe_at(None)
}

/// [`subscribe`] to a given socket (tests), or the discovered one.
pub fn subscribe_at(path: Option<PathBuf>) -> crate::schedule::Subscription<State> {
    let key = format!(
        "niri|{}",
        path.as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default()
    );
    crate::schedule::subscribe(&key, State::default(), move |tx| stream(path, tx))
}

/// The provider task: connect, stream events into `tx`, reconnect with backoff.
async fn stream(path: Option<PathBuf>, tx: tokio::sync::watch::Sender<State>) {
    let mut delay = Duration::from_millis(500);
    let mut logged = false;
    loop {
        let target = path.clone().or_else(socket_path);
        let result = match &target {
            Some(p) => read_events(p, &tx).await,
            None => Err("no niri socket".to_string()),
        };
        let was = tx.borrow().connected;
        if was {
            tx.send_modify(|s| s.connected = false);
            delay = Duration::from_millis(500);
            tracing::info!("makiwm disconnected; reconnecting");
        } else if !logged {
            tracing::info!(
                "makiwm isn't reachable ({}); niri modules will wait for it",
                result.err().unwrap_or_default()
            );
            logged = true;
        }
        tokio::time::sleep(delay).await;
        delay = (delay * 2).min(Duration::from_secs(10));
    }
}

async fn read_events(
    path: &std::path::Path,
    tx: &tokio::sync::watch::Sender<State>,
) -> Result<(), String> {
    let mut s = tokio::net::UnixStream::connect(path)
        .await
        .map_err(|e| e.to_string())?;
    s.write_all(b"\"EventStream\"\n")
        .await
        .map_err(|e| e.to_string())?;
    let mut lines = tokio::io::BufReader::new(s).lines();
    // The first line is the reply to the request.
    let first = lines.next_line().await.map_err(|e| e.to_string())?;
    if !first.is_some_and(|l| l.contains("Ok")) {
        return Err("makiwm refused the event stream".into());
    }
    let mut state = State::default();
    let mut ready = false;
    while let Some(line) = lines.next_line().await.map_err(|e| e.to_string())? {
        let Ok(ev) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let changed = state.apply(&ev);
        // The stream starts with the full state: publish once both lists have arrived.
        if !ready && ev.get("WindowsChanged").is_some() {
            ready = true;
            state.connected = true;
            tx.send_replace(state.clone());
            continue;
        }
        if ready && changed {
            tx.send_replace(state.clone());
        }
    }
    Ok(())
}

/// The space noren's bars take along one display's edges (NORE-432), for makiwm's
/// `SetExclusiveZone`: distances from each edge of the display, in points.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ZoneClaim {
    /// The display's name and frame (global, top-left origin), matched to a makiwm output.
    pub display: String,
    pub frame: (f64, f64, f64, f64),
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
    pub left: f64,
}

/// The `SetExclusiveZone` requests for `claims` on makiwm's `outputs`. Outputs claimed before
/// (`sent`) and not now get zeros, which drops them. Returns the requests and the outputs now
/// claimed.
pub fn zone_requests(
    claims: &[ZoneClaim],
    outputs: &[Output],
    sent: &[String],
) -> (Vec<Value>, Vec<String>) {
    let mut reqs = vec![];
    let mut now = vec![];
    for c in claims {
        let Some(o) = match_output(outputs, c.frame, &c.display) else {
            continue;
        };
        reqs.push(serde_json::json!({"SetExclusiveZone": {
            "output": o.name, "top": c.top, "right": c.right, "bottom": c.bottom, "left": c.left,
        }}));
        now.push(o.name.clone());
    }
    for name in sent.iter().filter(|n| !now.contains(n)) {
        reqs.push(serde_json::json!({"SetExclusiveZone": {"output": name}}));
    }
    (reqs, now)
}

/// Keeps `claims` reserved in makiwm for as long as noren runs: one connection holds them
/// (makiwm drops a connection's zones when it closes, so a crash gives the space back), every
/// change is sent again, and a restarted makiwm gets them on reconnect. A makiwm without
/// `SetExclusiveZone` (before 0.4.12) is told once and left alone until it restarts.
pub async fn hold_exclusive_zones(claims: tokio::sync::watch::Receiver<Vec<ZoneClaim>>) {
    hold_exclusive_zones_at(None, claims).await
}

/// [`hold_exclusive_zones`] on a given socket (tests), or the discovered one.
pub async fn hold_exclusive_zones_at(
    path: Option<PathBuf>,
    mut claims: tokio::sync::watch::Receiver<Vec<ZoneClaim>>,
) {
    let mut delay = Duration::from_millis(500);
    let mut told_unsupported = false;
    loop {
        let target = path.clone().or_else(socket_path);
        let stream = match &target {
            Some(p) => tokio::net::UnixStream::connect(p).await.ok(),
            None => None,
        };
        if let Some(s) = stream {
            match zone_session(s, &mut claims, &mut told_unsupported).await {
                Ok(()) => return, // noren is shutting down (the sender is gone)
                Err(e) => {
                    tracing::debug!("exclusive zones: {e}");
                    delay = Duration::from_millis(500);
                }
            }
        }
        // Wait for makiwm, but wake for claim changes too (and stop when noren does).
        tokio::select! {
            _ = tokio::time::sleep(delay) => {}
            changed = claims.changed() => if changed.is_err() { return },
        }
        delay = (delay * 2).min(Duration::from_secs(10));
    }
}

/// One connection: send the claims, then resend on every change until makiwm hangs up.
/// `Ok` when the claims' sender is dropped.
async fn zone_session(
    s: tokio::net::UnixStream,
    claims: &mut tokio::sync::watch::Receiver<Vec<ZoneClaim>>,
    told_unsupported: &mut bool,
) -> Result<(), String> {
    let (r, mut w) = s.into_split();
    let mut lines = tokio::io::BufReader::new(r).lines();
    let mut sent: Vec<String> = vec![];
    let mut supported = true;
    loop {
        let current = claims.borrow_and_update().clone();
        if supported && (!current.is_empty() || !sent.is_empty()) {
            let outputs = ask(&mut w, &mut lines, &Value::String("Outputs".into())).await?;
            let outputs = outputs.get("Ok").map(parse_outputs).unwrap_or_default();
            let (reqs, now) = zone_requests(&current, &outputs, &sent);
            for req in &reqs {
                let reply = ask(&mut w, &mut lines, req).await?;
                if let Some(e) = reply.get("Err").and_then(Value::as_str) {
                    if e.contains("SetExclusiveZone") || e.contains("unknown variant") {
                        if !*told_unsupported {
                            tracing::info!(
                                "makiwm doesn't take exclusive zones (it needs 0.4.12); \
                                 windows may tile under the bar, see docs/window-managers.md"
                            );
                            *told_unsupported = true;
                        }
                        supported = false;
                        break;
                    }
                    tracing::warn!("makiwm refused {req}: {e}");
                }
            }
            if supported {
                tracing::debug!(?now, "exclusive zones sent to makiwm");
                sent = now;
            }
        }
        // Idle until the claims change or makiwm goes away.
        tokio::select! {
            changed = claims.changed() => if changed.is_err() { return Ok(()) },
            line = lines.next_line() => match line {
                Ok(Some(_)) => {} // nothing is expected unprompted; ignore
                _ => return Err("makiwm closed the connection".into()),
            },
        }
    }
}

type ReplyLines = tokio::io::Lines<tokio::io::BufReader<tokio::net::unix::OwnedReadHalf>>;

/// One request and its reply on an open connection.
async fn ask(
    w: &mut tokio::net::unix::OwnedWriteHalf,
    lines: &mut ReplyLines,
    req: &Value,
) -> Result<Value, String> {
    let mut line = req.to_string();
    line.push('\n');
    w.write_all(line.as_bytes())
        .await
        .map_err(|e| e.to_string())?;
    let reply = lines
        .next_line()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("makiwm closed the connection")?;
    serde_json::from_str(&reply).map_err(|e| e.to_string())
}

/// The output matching a display at `frame` (global, top-left origin) named `name`: same
/// logical rect, else the same name or model.
pub fn match_output<'a>(
    outputs: &'a [Output],
    frame: (f64, f64, f64, f64),
    name: &str,
) -> Option<&'a Output> {
    let close = |a: f64, b: f64| (a - b).abs() < 1.0;
    outputs
        .iter()
        .find(|o| {
            o.rect.is_some_and(|r| {
                close(r.0, frame.0)
                    && close(r.1, frame.1)
                    && close(r.2, frame.2)
                    && close(r.3, frame.3)
            })
        })
        .or_else(|| outputs.iter().find(|o| o.name == name || o.model == name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parse_and_match() {
        let ok = json!({"Outputs": {
            "Built-in Retina Display": {"name": "Built-in Retina Display", "model": "Built-in Retina Display",
                "logical": {"x": 0, "y": 0, "width": 1800, "height": 1169, "scale": 2.0}},
            "DP-1": {"name": "DP-1", "model": "DELL U2723QE",
                "logical": {"x": 1800, "y": -200, "width": 2560, "height": 1440}},
            "HDMI-A-1": {"name": "HDMI-A-1", "model": "LG", "logical": null}
        }});
        let outs = parse_outputs(&ok);
        assert_eq!(outs.len(), 3);
        assert_eq!(
            match_output(&outs, (1800.0, -200.0, 2560.0, 1440.0), "DELL U2723QE (1)")
                .unwrap()
                .name,
            "DP-1"
        );
        assert_eq!(
            match_output(&outs, (0.0, 0.0, 1800.0, 1169.0), "x")
                .unwrap()
                .name,
            "Built-in Retina Display"
        );
        assert_eq!(
            match_output(&outs, (9.0, 9.0, 9.0, 9.0), "LG")
                .unwrap()
                .name,
            "HDMI-A-1"
        );
        assert!(match_output(&outs, (9.0, 9.0, 9.0, 9.0), "nope").is_none());
        assert!(parse_outputs(&json!({"Workspaces": []})).is_empty());
    }
}
