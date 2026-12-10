//! The AeroSpace and yabai providers against fake CLIs (NORE-473): shell scripts that answer
//! queries with canned JSON (the real tools' output shape) and log every call, pointed to by
//! `NOREN_AEROSPACE_BIN` / `NOREN_YABAI_BIN`. Checks the queries noren sends, the state it
//! builds, and the commands a click runs.
#![cfg(all(feature = "wm-aerospace", feature = "wm-yabai"))]

use std::path::{Path, PathBuf};

use noren_modules::wm::{self, Backend};
use serde_json::json;

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("noren-fake-wm-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A fake CLI: logs its arguments, then prints the reply of the first `case` pattern its
/// arguments match.
fn fake(dir: &Path, name: &str, cases: &[(&str, String)]) -> (PathBuf, PathBuf) {
    use std::os::unix::fs::PermissionsExt;
    let log = dir.join(format!("{name}.log"));
    let mut sh = format!(
        "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\ncase \"$*\" in\n",
        log.display()
    );
    for (pattern, reply) in cases {
        sh.push_str(&format!("  {pattern}) cat <<'JSON'\n{reply}\nJSON\n  ;;\n"));
    }
    sh.push_str("  *) exit 0 ;;\nesac\n");
    let bin = dir.join(name);
    std::fs::write(&bin, sh).unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    (bin, log)
}

fn calls(log: &Path) -> Vec<String> {
    std::fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .map(str::to_string)
        .collect()
}

// Env vars are process-wide: one test sets both and runs both backends in turn.
#[tokio::test]
async fn aerospace_and_yabai_through_their_clis() {
    let d = dir("both");

    let (aero, aero_log) = fake(
        &d,
        "aerospace",
        &[
            (
                "list-workspaces*",
                json!([
                    {"workspace": "1", "workspace-is-focused": true, "workspace-is-visible": true, "monitor-name": "Built-in Retina Display"},
                    {"workspace": "web", "workspace-is-focused": false, "workspace-is-visible": false, "monitor-name": "Built-in Retina Display"}
                ])
                .to_string(),
            ),
            (
                "list-windows\\ --all*",
                json!([
                    {"window-id": 7, "app-name": "kitty", "window-title": "~", "app-bundle-id": "net.kovidgoyal.kitty", "app-pid": 1, "workspace": "1"},
                    {"window-id": 8, "app-name": "Zen", "window-title": "docs", "app-bundle-id": "app.zen-browser.zen", "app-pid": 2, "workspace": "web"}
                ])
                .to_string(),
            ),
            ("list-windows\\ --focused*", json!([{"window-id": 7}]).to_string()),
        ],
    );
    std::env::set_var("NOREN_AEROSPACE_BIN", &aero);

    let s = wm::read(Backend::Aerospace);
    assert!(s.connected);
    let names: Vec<_> = s
        .workspaces
        .iter()
        .map(|w| w.name.clone().unwrap_or_default())
        .collect();
    assert_eq!(names, ["1", "web"]);
    assert!(s.workspaces[0].is_focused);
    assert_eq!(s.focused_window().map(|w| w.id), Some(7));
    assert!(calls(&aero_log).iter().all(|c| c.contains("--json")));

    let web = s.workspaces[1].id;
    wm::perform(
        Backend::Aerospace,
        &s,
        json!({"FocusWorkspace": {"reference": {"Id": web}}}),
    )
    .await;
    wm::perform(Backend::Aerospace, &s, json!({"CloseWindow": {"id": 8}})).await;
    let log = calls(&aero_log);
    assert_eq!(log[log.len() - 2], "workspace web");
    assert_eq!(log[log.len() - 1], "close --window-id 8");

    let (yabai, yabai_log) = fake(
        &d,
        "yabai",
        &[
            (
                "-m\\ query\\ --spaces",
                json!([
                    {"id": 3, "index": 1, "label": "", "display": 1, "has-focus": false, "is-visible": true, "first-window": 0},
                    {"id": 4, "index": 2, "label": "code", "display": 1, "has-focus": true, "is-visible": true, "first-window": 101}
                ])
                .to_string(),
            ),
            (
                "-m\\ query\\ --windows",
                json!([{"id": 101, "pid": 42, "app": "Zed", "title": "main.rs", "space": 2, "has-focus": true}]).to_string(),
            ),
            ("-m\\ query\\ --displays", json!([{"id": 1, "index": 1}]).to_string()),
        ],
    );
    std::env::set_var("NOREN_YABAI_BIN", &yabai);

    let s = wm::read(Backend::Yabai);
    assert_eq!(s.workspaces.len(), 2);
    assert_eq!(s.workspaces[1].name.as_deref(), Some("code"));
    assert!(s.workspaces[1].is_focused);
    assert_eq!(
        s.focused_window().and_then(|w| w.title.clone()).as_deref(),
        Some("main.rs")
    );
    let first = s.workspaces[0].id;
    wm::perform(
        Backend::Yabai,
        &s,
        json!({"FocusWorkspace": {"reference": {"Id": first}}}),
    )
    .await;
    assert_eq!(
        calls(&yabai_log).last().map(String::as_str),
        Some("-m space --focus 1")
    );

    // A CLI that isn't there: no state, no panic.
    std::env::set_var("NOREN_YABAI_BIN", d.join("missing"));
    assert!(!wm::read(Backend::Yabai).connected);
    let _ = std::fs::remove_dir_all(&d);
}
