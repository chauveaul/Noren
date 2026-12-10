//! Window-manager backends (NORE-277): makiwm (niri IPC), AeroSpace, yabai, and plain macOS
//! Spaces, all turned into niri's [`State`] so `niri/workspaces` and `niri/window` render every
//! one of them (formats, icons, classes, `{windows}`). Only the source and the actions differ.
//!
//! - **AeroSpace** (`aerospace/*`): its CLI (`list-workspaces`, `list-windows --json`), polled
//!   every second; workspaces keep their names, displays are matched by name. Actions:
//!   `aerospace workspace <name>` / `next` / `prev`, `focus --window-id`, `close --window-id`.
//! - **yabai** (`yabai/*`): `yabai -m query --spaces/--windows/--displays`, polled every second
//!   (or right away after `noren msg update yabai/workspaces` from a yabai signal). Focusing a
//!   space needs yabai's scripting addition.
//! - **Spaces** (`macos/*`): SkyLight's Space list (`noren_macos::spaces`), the frontmost app and
//!   its focused window's title. Clicking a desktop presses Control-N, so "Switch to Desktop N"
//!   must be enabled (Keyboard Shortcuts → Mission Control); no window list.
//! - The generic `workspaces` / `window` pick makiwm, then AeroSpace, then yabai, then Spaces.

use std::collections::HashMap;
use std::time::Duration;

use serde_json::Value;

use crate::niri::{self, State, Window, Workspace};
use crate::schedule::{subscribe as provider, Subscription};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Backend {
    Niri,
    Aerospace,
    Yabai,
    Spaces,
}

fn running(process: &str) -> bool {
    std::process::Command::new("/usr/bin/pgrep")
        .args(["-x", process])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// makiwm (its socket), AeroSpace, yabai, else plain Spaces.
pub fn detect() -> Backend {
    if niri::socket_path().is_some_and(|p| p.exists()) {
        Backend::Niri
    } else if running("AeroSpace") {
        Backend::Aerospace
    } else if running("yabai") {
        Backend::Yabai
    } else {
        Backend::Spaces
    }
}

/// The backend's live state.
pub fn subscribe(b: Backend) -> Subscription<State> {
    match b {
        Backend::Niri => niri::subscribe(),
        Backend::Aerospace => poll("wm|aerospace", Duration::from_secs(1), aerospace_state),
        Backend::Yabai => poll("wm|yabai", Duration::from_secs(1), yabai_state),
        Backend::Spaces => poll("wm|spaces", Duration::from_millis(500), spaces_state),
    }
}

/// Reads a polled backend's state once (makiwm's arrives on its event stream: empty here).
pub fn read(b: Backend) -> State {
    match b {
        Backend::Niri => State::default(),
        Backend::Aerospace => aerospace_state(),
        Backend::Yabai => yabai_state(),
        Backend::Spaces => spaces_state(),
    }
}

/// Wakes a polled backend now (`noren msg update yabai/workspaces`, a yabai signal).
pub fn refresh(b: Backend) {
    if let Some(n) = wakers().get(&b) {
        n.notify_one();
    }
}

fn wakers() -> &'static HashMap<Backend, tokio::sync::Notify> {
    static W: std::sync::OnceLock<HashMap<Backend, tokio::sync::Notify>> =
        std::sync::OnceLock::new();
    W.get_or_init(|| {
        [Backend::Aerospace, Backend::Yabai, Backend::Spaces]
            .into_iter()
            .map(|b| (b, tokio::sync::Notify::new()))
            .collect()
    })
}

fn poll(key: &str, every: Duration, read: fn() -> State) -> Subscription<State> {
    let backend = match key {
        "wm|aerospace" => Backend::Aerospace,
        "wm|yabai" => Backend::Yabai,
        _ => Backend::Spaces,
    };
    provider(key, State::default(), move |tx| async move {
        loop {
            crate::schedule::pause_point().await;
            let s = tokio::task::spawn_blocking(read).await.unwrap_or_default();
            tx.send_if_modified(|old| {
                let changed = *old != s;
                *old = s;
                changed
            });
            tokio::select! {
                _ = tokio::time::sleep(every) => {}
                _ = wakers()[&backend].notified() => {}
            }
        }
    })
}

fn run_json(program: &str, args: &[&str]) -> Option<Value> {
    let out = std::process::Command::new(program)
        .args(args)
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| serde_json::from_slice(&out.stdout).ok())
        .flatten()
}

/// `NOREN_AEROSPACE_BIN` / `NOREN_YABAI_BIN` (an install elsewhere, or a fake in tests),
/// else Homebrew's paths, else `PATH`.
fn program(name: &str) -> String {
    if let Ok(p) = std::env::var(format!("NOREN_{}_BIN", name.to_ascii_uppercase())) {
        if !p.is_empty() {
            return p;
        }
    }
    ["/opt/homebrew/bin", "/usr/local/bin"]
        .iter()
        .map(|d| format!("{d}/{name}"))
        .find(|p| std::path::Path::new(p).exists())
        .unwrap_or_else(|| name.to_string())
}

/// Running apps' bundle ids by pid (yabai and AeroSpace report names, icons want bundle ids).
fn bundles() -> HashMap<i32, String> {
    noren_macos::apps::regular()
        .into_iter()
        .map(|a| (a.pid, a.bundle))
        .collect()
}

// ---------- AeroSpace ----------

/// AeroSpace's `list-workspaces --all --json` and `list-windows --all --json` (with the
/// formats [`aerospace_state`] asks for), plus the focused window id.
pub fn aerospace_parse(workspaces: &Value, windows: &Value, focused: Option<u64>) -> State {
    let mut state = State {
        connected: true,
        ..Default::default()
    };
    let mut per_monitor: HashMap<String, u32> = HashMap::new();
    let mut ids: HashMap<String, u64> = HashMap::new();
    for (i, w) in workspaces.as_array().into_iter().flatten().enumerate() {
        let name = w
            .get("workspace")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let monitor = w
            .get("monitor-name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let idx = per_monitor.entry(monitor.clone()).or_insert(0);
        *idx += 1;
        let id = i as u64 + 1;
        ids.insert(name.clone(), id);
        state.workspaces.push(Workspace {
            id,
            idx: *idx,
            name: Some(name),
            output: Some(monitor),
            is_active: w
                .get("workspace-is-visible")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            is_focused: w
                .get("workspace-is-focused")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            ..Default::default()
        });
    }
    for w in windows.as_array().into_iter().flatten() {
        let Some(id) = w.get("window-id").and_then(Value::as_u64) else {
            continue;
        };
        let ws = w
            .get("workspace")
            .and_then(Value::as_str)
            .and_then(|n| ids.get(n))
            .copied();
        state.windows.push(Window {
            id,
            title: w
                .get("window-title")
                .and_then(Value::as_str)
                .map(str::to_owned),
            app_id: w
                .get("app-bundle-id")
                .and_then(Value::as_str)
                .or(w.get("app-name").and_then(Value::as_str))
                .map(str::to_owned),
            pid: w.get("app-pid").and_then(Value::as_i64).map(|p| p as i32),
            workspace_id: ws,
            is_focused: Some(id) == focused,
            ..Default::default()
        });
    }
    finish(&mut state);
    state
}

fn aerospace_state() -> State {
    let bin = program("aerospace");
    let ws = run_json(
        &bin,
        &[
            "list-workspaces",
            "--all",
            "--json",
            "--format",
            "%{workspace} %{workspace-is-focused} %{workspace-is-visible} %{monitor-name}",
        ],
    );
    let Some(ws) = ws else {
        return State::default();
    };
    let wins = run_json(
        &bin,
        &[
            "list-windows",
            "--all",
            "--json",
            "--format",
            "%{window-id} %{app-name} %{window-title} %{app-bundle-id} %{app-pid} %{workspace}",
        ],
    )
    .unwrap_or(Value::Null);
    let focused = run_json(
        &bin,
        &[
            "list-windows",
            "--focused",
            "--json",
            "--format",
            "%{window-id}",
        ],
    )
    .and_then(|v| v.get(0)?.get("window-id")?.as_u64());
    aerospace_parse(&ws, &wins, focused)
}

// ---------- yabai ----------

/// yabai's `query --spaces`, `--windows` and `--displays`.
pub fn yabai_parse(
    spaces: &Value,
    windows: &Value,
    displays: &Value,
    bundles: &HashMap<i32, String>,
) -> State {
    let mut state = State {
        connected: true,
        ..Default::default()
    };
    let display_id = |index: u64| {
        displays
            .as_array()
            .into_iter()
            .flatten()
            .find(|d| d.get("index").and_then(Value::as_u64) == Some(index))
            .and_then(|d| d.get("id").and_then(Value::as_u64))
    };
    let mut per_display: HashMap<u64, u32> = HashMap::new();
    let mut by_index: HashMap<u64, u64> = HashMap::new();
    for s in spaces.as_array().into_iter().flatten() {
        let (Some(id), Some(index)) = (
            s.get("id").and_then(Value::as_u64),
            s.get("index").and_then(Value::as_u64),
        ) else {
            continue;
        };
        let display = s.get("display").and_then(Value::as_u64).unwrap_or(1);
        let n = per_display.entry(display).or_insert(0);
        *n += 1;
        by_index.insert(index, id);
        state.workspaces.push(Workspace {
            id,
            idx: *n,
            name: s
                .get("label")
                .and_then(Value::as_str)
                .filter(|l| !l.is_empty())
                .map(str::to_owned),
            output: display_id(display).map(|d| format!("display:{d}")),
            is_active: s
                .get("is-visible")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            is_focused: s.get("has-focus").and_then(Value::as_bool).unwrap_or(false),
            active_window_id: s
                .get("first-window")
                .and_then(Value::as_u64)
                .filter(|w| *w != 0),
            ..Default::default()
        });
    }
    for w in windows.as_array().into_iter().flatten() {
        let Some(id) = w.get("id").and_then(Value::as_u64) else {
            continue;
        };
        let pid = w.get("pid").and_then(Value::as_i64).map(|p| p as i32);
        state.windows.push(Window {
            id,
            title: w.get("title").and_then(Value::as_str).map(str::to_owned),
            app_id: pid
                .and_then(|p| bundles.get(&p).cloned())
                .or(w.get("app").and_then(Value::as_str).map(str::to_owned)),
            pid,
            workspace_id: w
                .get("space")
                .and_then(Value::as_u64)
                .and_then(|i| by_index.get(&i))
                .copied(),
            is_focused: w.get("has-focus").and_then(Value::as_bool).unwrap_or(false),
            is_floating: w
                .get("is-floating")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            ..Default::default()
        });
    }
    finish(&mut state);
    state
}

fn yabai_state() -> State {
    let bin = program("yabai");
    let q = |what: &str| run_json(&bin, &["-m", "query", what]);
    let Some(spaces) = q("--spaces") else {
        return State::default();
    };
    yabai_parse(
        &spaces,
        &q("--windows").unwrap_or(Value::Null),
        &q("--displays").unwrap_or(Value::Null),
        &bundles(),
    )
}

// ---------- plain Spaces ----------

/// SkyLight's Spaces, the main display (which has keyboard focus), and the frontmost app's
/// window as the one window.
pub fn spaces_parse(
    displays: &[noren_macos::spaces::DisplaySpaces],
    main_display: u32,
    front: Option<(i32, String, String)>,
) -> State {
    let mut state = State {
        connected: true,
        ..Default::default()
    };
    for d in displays {
        for (n, &(id, fullscreen)) in d.spaces.iter().enumerate() {
            let current = d.current == Some(id);
            state.workspaces.push(Workspace {
                id,
                idx: n as u32 + 1,
                name: fullscreen.then(|| "⛶".to_string()),
                output: Some(format!("display:{}", d.display_id)),
                is_active: current,
                is_focused: current && d.display_id == main_display,
                ..Default::default()
            });
        }
    }
    if let Some((pid, bundle, title)) = front {
        let focused = state.workspaces.iter_mut().find(|w| w.is_focused);
        let ws = focused.map(|w| {
            w.active_window_id = Some(1);
            w.id
        });
        state.windows.push(Window {
            id: 1,
            title: Some(title),
            app_id: Some(bundle),
            pid: Some(pid),
            workspace_id: ws,
            is_focused: true,
            ..Default::default()
        });
    }
    state
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGMainDisplayID() -> u32;
}

fn spaces_state() -> State {
    let front = noren_macos::apps::regular()
        .into_iter()
        .find(|a| a.active)
        .map(|a| {
            let title = noren_macos::spaces::focused_window_title(a.pid).unwrap_or(a.name.clone());
            (a.pid, a.bundle, title)
        });
    // SAFETY: a plain CoreGraphics query.
    let main = unsafe { CGMainDisplayID() };
    spaces_parse(&noren_macos::spaces::spaces(), main, front)
}

/// Fills each workspace's active window from the focused (else first) window on it.
fn finish(state: &mut State) {
    for ws in &mut state.workspaces {
        let on: Vec<&Window> = state
            .windows
            .iter()
            .filter(|w| w.workspace_id == Some(ws.id))
            .collect();
        if let Some(w) = on.iter().find(|w| w.is_focused).or(on.first()) {
            ws.active_window_id = Some(w.id);
        }
    }
}

// ---------- actions ----------

/// What a niri action means for a backend, as a command line (or a Spaces key press).
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    Niri(Value),
    Run(String, Vec<String>),
    Desktop(usize),
    Shift(bool),
}

/// Translates niri's `FocusWorkspace`, `FocusWorkspaceUp/Down`, `FocusWindow` and
/// `CloseWindow` for `b`.
pub fn translate(b: Backend, state: &State, action: &Value) -> Option<Step> {
    let ws_id = action
        .pointer("/FocusWorkspace/reference/Id")
        .and_then(Value::as_u64);
    let win = |k: &str| action.pointer(&format!("/{k}/id")).and_then(Value::as_u64);
    let up = action.get("FocusWorkspaceUp").is_some();
    let down = action.get("FocusWorkspaceDown").is_some();
    let ws = ws_id.and_then(|id| state.workspaces.iter().find(|w| w.id == id));
    let run = |prog: &str, args: &[String]| Some(Step::Run(program(prog), args.to_vec()));
    match b {
        Backend::Niri => Some(Step::Niri(action.clone())),
        Backend::Aerospace => {
            if let Some(w) = ws {
                return run("aerospace", &["workspace".into(), w.name.clone()?]);
            }
            if up || down {
                return run(
                    "aerospace",
                    &[
                        "workspace".into(),
                        if down { "next" } else { "prev" }.into(),
                    ],
                );
            }
            if let Some(id) = win("FocusWindow") {
                return run(
                    "aerospace",
                    &["focus".into(), "--window-id".into(), id.to_string()],
                );
            }
            let id = win("CloseWindow")?;
            run(
                "aerospace",
                &["close".into(), "--window-id".into(), id.to_string()],
            )
        }
        Backend::Yabai => {
            let m = |rest: &[&str]| {
                let mut a = vec!["-m".to_string()];
                a.extend(rest.iter().map(|s| s.to_string()));
                a
            };
            if let Some(w) = ws {
                // yabai addresses spaces by their Mission Control index.
                let index = state.workspaces.iter().position(|x| x.id == w.id)? + 1;
                return run("yabai", &m(&["space", "--focus", &index.to_string()]));
            }
            if up || down {
                return run(
                    "yabai",
                    &m(&["space", "--focus", if down { "next" } else { "prev" }]),
                );
            }
            if let Some(id) = win("FocusWindow") {
                return run("yabai", &m(&["window", "--focus", &id.to_string()]));
            }
            let id = win("CloseWindow")?;
            run("yabai", &m(&["window", &id.to_string(), "--close"]))
        }
        Backend::Spaces => {
            if let Some(w) = ws {
                // Desktop numbers count every display's desktops, skipping fullscreen apps.
                let n = state
                    .workspaces
                    .iter()
                    .filter(|x| x.name.is_none())
                    .position(|x| x.id == w.id)?
                    + 1;
                return Some(Step::Desktop(n));
            }
            (up || down).then_some(Step::Shift(down))
        }
    }
}

/// Performs a niri-style action on `b`.
pub async fn perform(b: Backend, state: &State, action: Value) {
    match translate(b, state, &action) {
        Some(Step::Niri(a)) => niri::action(a).await,
        Some(Step::Run(prog, args)) => {
            let ok = tokio::process::Command::new(&prog)
                .args(&args)
                .output()
                .await
                .map(|o| o.status.success())
                .unwrap_or(false);
            if !ok {
                tracing::warn!("{prog} {} failed", args.join(" "));
            }
        }
        Some(Step::Desktop(n)) => {
            if !noren_macos::spaces::switch_to(n) {
                tracing::debug!("desktop {n} has no Control-N shortcut");
            }
        }
        Some(Step::Shift(right)) => noren_macos::spaces::switch_by(right),
        None => {}
    }
}

/// `aerospace/mode`'s current binding mode.
pub fn aerospace_mode() -> Option<String> {
    let out = std::process::Command::new(program("aerospace"))
        .args(["list-modes", "--current"])
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn aerospace_state_and_actions() {
        let ws = json!([
            {"workspace": "1", "workspace-is-focused": true, "workspace-is-visible": true, "monitor-name": "Built-in Retina Display"},
            {"workspace": "2", "workspace-is-focused": false, "workspace-is-visible": false, "monitor-name": "Built-in Retina Display"},
            {"workspace": "W", "workspace-is-focused": false, "workspace-is-visible": true, "monitor-name": "DELL U2720Q"}
        ]);
        let wins = json!([
            {"window-id": 11, "app-name": "kitty", "window-title": "~", "app-bundle-id": "net.kovidgoyal.kitty", "app-pid": 10, "workspace": "1"},
            {"window-id": 12, "app-name": "Zen", "window-title": "YouTube", "app-bundle-id": "app.zen-browser.zen", "app-pid": 20, "workspace": "W"}
        ]);
        let s = aerospace_parse(&ws, &wins, Some(11));
        assert_eq!(s.workspaces.len(), 3);
        assert_eq!(s.workspaces[2].idx, 1, "per-monitor index");
        assert_eq!(s.workspaces[0].active_window_id, Some(11));
        assert!(s.windows[0].is_focused);
        assert_eq!(s.windows[1].workspace_id, Some(3));
        let focus = json!({"FocusWorkspace": {"reference": {"Id": 3}}});
        assert_eq!(
            translate(Backend::Aerospace, &s, &focus),
            Some(Step::Run(
                program("aerospace"),
                vec!["workspace".into(), "W".into()]
            ))
        );
        assert!(matches!(
            translate(Backend::Aerospace, &s, &json!({"FocusWorkspaceDown": {}})),
            Some(Step::Run(_, a)) if a == ["workspace", "next"]
        ));
    }

    #[test]
    fn yabai_state_and_actions() {
        let spaces = json!([
            {"id": 3, "index": 1, "label": "", "display": 1, "has-focus": true, "is-visible": true, "first-window": 101},
            {"id": 4, "index": 2, "label": "web", "display": 1, "has-focus": false, "is-visible": false, "first-window": 0},
            {"id": 9, "index": 3, "label": "", "display": 2, "has-focus": false, "is-visible": true, "first-window": 0}
        ]);
        let windows = json!([
            {"id": 101, "pid": 10, "app": "kitty", "title": "~", "space": 1, "has-focus": true},
            {"id": 102, "pid": 99, "app": "Finder", "title": "Downloads", "space": 2, "has-focus": false}
        ]);
        let displays = json!([{"id": 1, "index": 1}, {"id": 4128833, "index": 2}]);
        let bundles = HashMap::from([(10, "net.kovidgoyal.kitty".to_string())]);
        let s = yabai_parse(&spaces, &windows, &displays, &bundles);
        assert_eq!(s.workspaces[1].name.as_deref(), Some("web"));
        assert_eq!(s.workspaces[2].output.as_deref(), Some("display:4128833"));
        assert_eq!(s.workspaces[2].idx, 1);
        assert_eq!(s.windows[0].app_id.as_deref(), Some("net.kovidgoyal.kitty"));
        assert_eq!(
            s.windows[1].app_id.as_deref(),
            Some("Finder"),
            "no bundle: the name"
        );
        assert_eq!(s.windows[1].workspace_id, Some(4));
        let focus = json!({"FocusWorkspace": {"reference": {"Id": 4}}});
        assert!(matches!(
            translate(Backend::Yabai, &s, &focus),
            Some(Step::Run(_, a)) if a == ["-m", "space", "--focus", "2"]
        ));
        assert!(matches!(
            translate(Backend::Yabai, &s, &json!({"CloseWindow": {"id": 102}})),
            Some(Step::Run(_, a)) if a == ["-m", "window", "102", "--close"]
        ));
    }

    #[test]
    fn spaces_state_and_actions() {
        use noren_macos::spaces::DisplaySpaces;
        let displays = vec![
            DisplaySpaces {
                display_id: 1,
                spaces: vec![(4, false), (8, true), (10, false)],
                current: Some(10),
            },
            DisplaySpaces {
                display_id: 2,
                spaces: vec![(20, false)],
                current: Some(20),
            },
        ];
        let s = spaces_parse(
            &displays,
            1,
            Some((10, "net.kovidgoyal.kitty".into(), "~/noren".into())),
        );
        assert_eq!(s.workspaces.len(), 4);
        assert_eq!(s.workspaces[1].name.as_deref(), Some("⛶"));
        assert!(s.workspaces[2].is_focused && s.workspaces[2].is_active);
        assert!(s.workspaces[3].is_active && !s.workspaces[3].is_focused);
        assert_eq!(s.workspaces[2].active_window_id, Some(1));
        assert_eq!(s.windows[0].title.as_deref(), Some("~/noren"));
        // Desktop 2 is space 10 (the fullscreen space isn't a desktop); 3 is on display 2.
        let focus = |id: u64| json!({"FocusWorkspace": {"reference": {"Id": id}}});
        assert_eq!(
            translate(Backend::Spaces, &s, &focus(10)),
            Some(Step::Desktop(2))
        );
        assert_eq!(
            translate(Backend::Spaces, &s, &focus(20)),
            Some(Step::Desktop(3))
        );
        assert_eq!(
            translate(Backend::Spaces, &s, &json!({"FocusWorkspaceUp": {}})),
            Some(Step::Shift(false))
        );
        assert_eq!(
            translate(Backend::Spaces, &s, &json!({"CloseWindow": {"id": 1}})),
            None
        );
    }
}

// ---------- module factories ----------

use crate::runtime::{BoxFuture, Command, Content, Ctx, Module};

pub fn aerospace_workspaces(c: &Value) -> Box<dyn Module> {
    crate::niri_workspaces::create_for(c, Backend::Aerospace)
}
pub fn aerospace_window(c: &Value) -> Box<dyn Module> {
    crate::niri_window::create_for(c, Backend::Aerospace)
}
pub fn yabai_workspaces(c: &Value) -> Box<dyn Module> {
    crate::niri_workspaces::create_for(c, Backend::Yabai)
}
pub fn yabai_window(c: &Value) -> Box<dyn Module> {
    crate::niri_window::create_for(c, Backend::Yabai)
}
pub fn macos_spaces(c: &Value) -> Box<dyn Module> {
    crate::niri_workspaces::create_for(c, Backend::Spaces)
}
pub fn macos_window(c: &Value) -> Box<dyn Module> {
    crate::niri_window::create_for(c, Backend::Spaces)
}
/// `workspaces`: whichever window manager runs (see [`detect`]).
pub fn any_workspaces(c: &Value) -> Box<dyn Module> {
    crate::niri_workspaces::create_for(c, detect())
}
/// `window`: whichever window manager runs.
pub fn any_window(c: &Value) -> Box<dyn Module> {
    crate::niri_window::create_for(c, detect())
}

/// `aerospace/mode`: the binding mode (`format` `{}`, default the mode's name), hidden in
/// `main`, like waybar's `hyprland/submap` outside a submap. Polled every second.
pub fn aerospace_mode_module(c: &Value) -> Box<dyn Module> {
    Box::new(Mode(
        c.get("format")
            .and_then(Value::as_str)
            .unwrap_or("{}")
            .to_string(),
    ))
}

struct Mode(String);

/// The label for a mode (hidden in `main`).
pub fn mode_content(format: &str, mode: Option<&str>) -> Content {
    match mode.filter(|m| !m.is_empty() && *m != "main") {
        Some(m) => {
            let text = noren_format::FormatString::new(format).render(
                &noren_format::Args::new()
                    .positional(noren_format::markup::escape(m))
                    .arg("mode", noren_format::markup::escape(m)),
            );
            Content {
                visible: !text.is_empty(),
                text,
                markup: true,
                classes: vec![m.to_string()],
                ..Default::default()
            }
        }
        None => Content::hidden(),
    }
}

impl Module for Mode {
    fn run(self: Box<Self>, mut ctx: Ctx) -> BoxFuture {
        Box::pin(async move {
            let mut last: Option<Option<String>> = None;
            let mut tick = tokio::time::interval(Duration::from_secs(1));
            loop {
                tokio::select! {
                    _ = tick.tick() => {}
                    cmd = ctx.commands.recv() => match cmd {
                        None => return,
                        Some(Command::Refresh) => last = None,
                        Some(_) => continue,
                    },
                }
                let m = tokio::task::spawn_blocking(aerospace_mode)
                    .await
                    .ok()
                    .flatten();
                if last.as_ref() != Some(&m) {
                    ctx.publish(mode_content(&self.0, m.as_deref()));
                    last = Some(m);
                }
            }
        })
    }
}

#[cfg(test)]
mod mode_tests {
    #[test]
    fn modes() {
        assert!(!super::mode_content("{}", Some("main")).visible);
        let c = super::mode_content("mode: {}", Some("resize"));
        assert_eq!(
            (c.text.as_str(), c.classes[0].as_str()),
            ("mode: resize", "resize")
        );
    }
}
