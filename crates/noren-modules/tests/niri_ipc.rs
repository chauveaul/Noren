//! The niri IPC provider against a fake makiwm (NORE-262): a Unix socket server that replays
//! a recorded makiwm event stream (`fixtures/makiwm-events.jsonl`, titles and apps
//! anonymized), then live events, then goes away and comes back.

use std::path::PathBuf;
use std::time::Duration;

use noren_modules::niri::{self, State};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixListener;
use tokio::sync::mpsc;

const RECORDED: &str = include_str!("fixtures/makiwm-events.jsonl");

fn socket(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("noren-niri-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("niri.sock");
    let _ = std::fs::remove_file(&p);
    p
}

/// A fake makiwm: every connection is handled on its own task, like the real one. An
/// `EventStream` gets the recording then the lines from `live` (`None` ends that stream, as
/// when makiwm restarts); any other request gets `{"Ok":"Handled"}` and is reported on
/// `requests`.
fn fake_makiwm(
    listener: UnixListener,
    live: mpsc::UnboundedReceiver<Option<Value>>,
    requests: mpsc::UnboundedSender<Value>,
) -> tokio::task::JoinHandle<()> {
    let live = std::sync::Arc::new(tokio::sync::Mutex::new(live));
    tokio::spawn(async move {
        loop {
            let (s, _) = listener.accept().await.unwrap();
            let (live, requests) = (live.clone(), requests.clone());
            tokio::spawn(async move {
                let (r, mut w) = s.into_split();
                let mut lines = BufReader::new(r).lines();
                let Ok(Some(line)) = lines.next_line().await else {
                    return;
                };
                let req: Value = serde_json::from_str(&line).unwrap();
                if req != json!("EventStream") {
                    requests.send(req).unwrap();
                    w.write_all(b"{\"Ok\":\"Handled\"}\n").await.unwrap();
                    return;
                }
                w.write_all(RECORDED.as_bytes()).await.unwrap();
                let mut live = live.lock().await;
                while let Some(Some(ev)) = live.recv().await {
                    w.write_all(format!("{ev}\n").as_bytes()).await.unwrap();
                }
            });
        }
    })
}

async fn wait_for(
    rx: &mut tokio::sync::watch::Receiver<State>,
    what: &str,
    f: impl Fn(&State) -> bool,
) -> State {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if f(&rx.borrow_and_update()) {
                return rx.borrow().clone();
            }
            rx.changed().await.unwrap();
        }
    })
    .await
    .unwrap_or_else(|_| panic!("timed out waiting for {what}: {:?}", rx.borrow()))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn replays_makiwm_and_reconnects() {
    let path = socket("stream");
    let listener = UnixListener::bind(&path).unwrap();
    let (live_tx, live_rx) = mpsc::unbounded_channel();
    let (req_tx, mut req_rx) = mpsc::unbounded_channel();

    let server = fake_makiwm(listener, live_rx, req_tx);
    let sub = niri::subscribe_at(Some(path.clone()));
    let mut rx = sub.rx.clone();

    // The recorded initial state.
    let s = wait_for(&mut rx, "initial state", |s| s.connected).await;
    assert_eq!(s.workspaces.len(), 3);
    assert_eq!(
        s.workspaces[0].output.as_deref(),
        Some("Built-in Retina Display")
    );
    // Recorded while workspace 2 (id 3) had focus.
    assert!(s.workspaces[1].is_focused && s.workspaces[1].is_active);
    assert!(!s.workspaces[0].is_active);
    assert_eq!(s.windows.len(), 6);
    assert_eq!(s.focused_window().map(|w| w.id), Some(4623));
    // Keyboard layouts follow the first full state.
    let s = wait_for(&mut rx, "keyboard layouts", |s| s.keyboard.is_some()).await;
    assert_eq!(s.keyboard.as_ref().unwrap().names.len(), 2);

    // Live events: switch to workspace 3 (id 5), a window opens there and takes focus.
    live_tx
        .send(Some(
            json!({"WorkspaceActivated": {"id": 5, "focused": true}}),
        ))
        .unwrap();
    live_tx
        .send(Some(json!({"WindowOpenedOrChanged": {"window": {
            "id": 77, "title": "new", "app_id": "com.apple.TextEdit", "workspace_id": 5,
            "is_focused": true, "is_floating": false, "is_urgent": false,
            "layout": {"pos_in_scrolling_layout": [1, 1]}}}})))
        .unwrap();
    let s = wait_for(&mut rx, "window 77", |s| {
        s.windows.iter().any(|w| w.id == 77)
    })
    .await;
    let ws = |id| s.workspaces.iter().find(|w| w.id == id).unwrap();
    assert!(ws(5).is_active && ws(5).is_focused);
    assert!(!ws(3).is_active && !ws(3).is_focused);
    assert_eq!(s.focused_window().map(|w| w.id), Some(77));
    assert_eq!(s.windows.iter().filter(|w| w.is_focused).count(), 1);

    live_tx
        .send(Some(json!({"WindowClosed": {"id": 77}})))
        .unwrap();
    wait_for(&mut rx, "window 77 closed", |s| {
        s.windows.iter().all(|w| w.id != 77)
    })
    .await;

    // makiwm goes away: modules see `connected: false`, then the state again on reconnect.
    live_tx.send(None).unwrap();
    wait_for(&mut rx, "disconnect", |s| !s.connected).await;
    let s = wait_for(&mut rx, "reconnect", |s| s.connected).await;
    assert_eq!(s.windows.len(), 6);

    // Actions go over their own connection.
    let reply = niri::send_to(
        &path,
        json!({"Action": {"FocusWorkspace": {"reference": {"Id": 3}}}}),
    )
    .await;
    assert_eq!(reply, Ok(json!("Handled")));
    assert_eq!(
        req_rx.recv().await.unwrap(),
        json!({"Action": {"FocusWorkspace": {"reference": {"Id": 3}}}})
    );

    drop(sub);
    server.abort();
}

#[test]
fn events_update_state() {
    let mut s = State::default();
    for line in RECORDED.lines() {
        s.apply(&serde_json::from_str(line).unwrap());
    }
    assert!(s.apply(&json!({"WorkspaceUrgencyChanged": {"id": 3, "urgent": true}})));
    assert!(s.workspaces.iter().find(|w| w.id == 3).unwrap().is_urgent);
    assert!(s.apply(
        &json!({"WorkspaceActiveWindowChanged": {"workspace_id": 5, "active_window_id": 121}})
    ));
    assert_eq!(s.workspaces[2].active_window_id, Some(121));
    assert!(s.apply(&json!({"WindowFocusChanged": {"id": null}})));
    assert!(s.focused_window().is_none());
    assert!(s.apply(&json!({"KeyboardLayoutSwitched": {"idx": 1}})));
    assert_eq!(s.keyboard.as_ref().unwrap().current_idx, 1);
    // Layout changes matter only when the order does.
    assert!(!s.apply(&json!({"WindowLayoutsChanged": {"changes": [[8902, {"pos_in_scrolling_layout": [1, 1], "tile_size": [5.0, 5.0]}]]}})));
    assert!(s.apply(
        &json!({"WindowLayoutsChanged": {"changes": [[8902, {"pos_in_scrolling_layout": [3, 1]}]]}})
    ));
    assert!(!s.apply(&json!({"SomethingNew": {}})));
}
