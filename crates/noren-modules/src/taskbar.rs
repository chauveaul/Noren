//! `wlr/taskbar` (NORE-374/375–378), after waybar's `modules/wlr/taskbar.cpp`:
//! `box#taskbar > button[.active .minimized] > [label, image, label]` per task.
//!
//! - Tasks are makiwm's windows when makiwm is connected (title, bundle id, focus; this bar's
//!   output unless `all-outputs`), else the Dock's regular apps (one task per app, named and
//!   titled after it). `{name}` is the app's name either way.
//! - `format` (`{icon}`) is split around `{icon}` like waybar: text before, the app icon
//!   (`icon-size` 16), text after; `{title}`, `{name}`, `{app_id}` (the bundle id),
//!   `{state}`, `{short_state}`; `markup`, `rewrite`, `tooltip-format` (`{title}`).
//! - `ignore-list` (app id, title or name), `app_ids-mapping`, `active-first`, `active-only`,
//!   `sort-by-app-id`. `squash-list`, `icon-theme`, `homogeneous`, `bar-css-states` and drag
//!   reordering aren't supported.
//! - Click actions (`on-click…` values): `activate`, `minimize` (hides the app), `minimize-raise`,
//!   `close` (closes the makiwm window, or quits the app), `fullscreen` and `maximize`
//!   (makiwm windows only). The host leaves these to the module instead of running them.

use std::collections::HashMap;
use std::time::Duration;

use noren_format::{markup, Args, FormatString};
use serde_json::Value;

use crate::niri::{self, State};
use crate::rewrite::Rules;
use crate::runtime::{BoxFuture, Command, Content, Ctx, Module, OutputInfo, Widget};

/// One task button.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Task {
    /// The makiwm window, if any.
    pub window: Option<u64>,
    pub pid: Option<i32>,
    pub app_id: String,
    pub name: String,
    pub title: String,
    pub active: bool,
    pub minimized: bool,
}

impl Task {
    fn key(&self) -> String {
        match self.window {
            Some(w) => format!("w{w}"),
            None => format!("p{}", self.pid.unwrap_or(0)),
        }
    }

    pub fn state(&self, short: bool) -> String {
        let mut s = vec![];
        if self.minimized {
            s.push(if short { "m" } else { "minimized" });
        }
        if self.active {
            s.push(if short { "A" } else { "active" });
        }
        s.join(if short { "" } else { " " })
    }
}

/// A running app (pid, bundle, name, active, hidden).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct App {
    pub pid: i32,
    pub bundle: String,
    pub name: String,
    pub active: bool,
    pub hidden: bool,
}

pub struct Config {
    before: String,
    after: Option<String>,
    tooltip_format: String,
    tooltip: bool,
    markup: bool,
    icon_size: f32,
    all_outputs: bool,
    active_first: bool,
    active_only: bool,
    sort_by_app_id: bool,
    ignore: Vec<String>,
    mapping: HashMap<String, String>,
    rewrite: Rules,
    raw: Value,
}

impl Config {
    pub fn from_config(c: &Value) -> Self {
        let b = |k: &str| c.get(k).and_then(Value::as_bool).unwrap_or(false);
        let (before, after) = match c.get("format").and_then(Value::as_str) {
            Some(f) => match f.split_once("{icon}") {
                Some((a, b)) => (a.to_string(), Some(b.to_string())),
                None => (f.to_string(), None),
            },
            None => (String::new(), Some(String::new())),
        };
        Config {
            before,
            after,
            tooltip_format: c
                .get("tooltip-format")
                .and_then(Value::as_str)
                .unwrap_or("{title}")
                .to_string(),
            tooltip: c.get("tooltip").and_then(Value::as_bool).unwrap_or(true),
            markup: b("markup"),
            icon_size: c.get("icon-size").and_then(Value::as_f64).unwrap_or(16.0) as f32,
            all_outputs: b("all-outputs"),
            active_first: b("active-first"),
            active_only: b("active-only"),
            sort_by_app_id: b("sort-by-app-id"),
            ignore: c
                .get("ignore-list")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default(),
            mapping: c
                .get("app_ids-mapping")
                .and_then(Value::as_object)
                .map(|o| {
                    o.iter()
                        .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string())))
                        .collect()
                })
                .unwrap_or_default(),
            rewrite: Rules::from_config(c.get("rewrite")),
            raw: c.clone(),
        }
    }

    /// The action configured for a click event (`activate`, `close`, …).
    pub fn action(&self, event: &str) -> Option<&str> {
        self.raw.get(event).and_then(Value::as_str)
    }
}

/// The tasks: makiwm's windows (when it reports any) on this output, else the regular apps.
pub fn tasks(cfg: &Config, state: &State, apps: &[App], out: &OutputInfo) -> Vec<Task> {
    let by_pid: HashMap<i32, &App> = apps.iter().map(|a| (a.pid, a)).collect();
    let by_bundle: HashMap<&str, &App> = apps.iter().map(|a| (a.bundle.as_str(), a)).collect();
    let mut tasks: Vec<Task> = if state.connected && !state.windows.is_empty() {
        let on_output = |w: &niri::Window| {
            cfg.all_outputs
                || w.workspace_id
                    .and_then(|id| state.workspaces.iter().find(|ws| ws.id == id))
                    .and_then(|ws| ws.output.as_deref())
                    .is_none_or(|o| out.matches(o))
        };
        state
            .windows
            .iter()
            .filter(|w| on_output(w))
            .map(|w| {
                let app_id = w.app_id.clone().unwrap_or_default();
                let app = w
                    .pid
                    .and_then(|p| by_pid.get(&p))
                    .or_else(|| by_bundle.get(app_id.as_str()));
                Task {
                    window: Some(w.id),
                    pid: w.pid.or(app.map(|a| a.pid)),
                    name: app
                        .map(|a| a.name.clone())
                        .unwrap_or_else(|| app_id.clone()),
                    app_id,
                    title: w.title.clone().unwrap_or_default(),
                    active: w.is_focused,
                    minimized: app.is_some_and(|a| a.hidden),
                }
            })
            .collect()
    } else {
        apps.iter()
            .map(|a| Task {
                window: None,
                pid: Some(a.pid),
                app_id: a.bundle.clone(),
                name: a.name.clone(),
                title: a.name.clone(),
                active: a.active,
                minimized: a.hidden,
            })
            .collect()
    };
    for t in &mut tasks {
        if let Some(m) = cfg.mapping.get(&t.app_id) {
            t.app_id = m.clone();
        }
    }
    tasks.retain(|t| {
        !cfg.ignore
            .iter()
            .any(|i| *i == t.app_id || *i == t.title || *i == t.name)
    });
    if cfg.active_only {
        tasks.retain(|t| t.active);
    }
    if cfg.sort_by_app_id {
        tasks.sort_by(|a, b| a.app_id.cmp(&b.app_id));
    }
    if cfg.active_first {
        tasks.sort_by_key(|t| !t.active);
    }
    tasks
}

fn text(cfg: &Config, f: &str, t: &Task) -> String {
    let clean = |s: &str| {
        let s = s.replace('\n', " ");
        if cfg.markup {
            markup::escape(&s)
        } else {
            s
        }
    };
    let args = Args::new()
        .arg("title", clean(&t.title))
        .arg("name", clean(&t.name))
        .arg("app_id", clean(&t.app_id))
        .arg("state", t.state(false))
        .arg("short_state", t.state(true));
    cfg.rewrite.rewrite(&FormatString::new(f).render(&args))
}

pub fn render(cfg: &Config, tasks: &[Task]) -> Content {
    let children: Vec<Widget> = tasks
        .iter()
        .map(|t| {
            let before = text(cfg, &cfg.before, t);
            let mut parts =
                vec![Widget::label(before.clone(), cfg.markup).hidden(before.is_empty())];
            if let Some(after) = &cfg.after {
                parts.push(Widget::image(format!("app:{}", t.app_id), cfg.icon_size));
                let after = text(cfg, after, t);
                parts.push(Widget::label(after.clone(), cfg.markup).hidden(after.is_empty()));
            }
            let mut b = Widget::new("button")
                .class_if("active", t.active)
                .class_if("minimized", t.minimized)
                .key(t.key());
            if cfg.tooltip {
                b = b.tooltip(text(cfg, &cfg.tooltip_format, t), cfg.markup);
            }
            parts.into_iter().fold(b, Widget::child)
        })
        .collect();
    Content {
        visible: true,
        classes: if children.is_empty() {
            vec!["empty".into()]
        } else {
            vec![]
        },
        children,
        ..Default::default()
    }
}

/// What to do for an action on a task.
#[derive(Debug, Clone, PartialEq)]
pub enum Act {
    Niri(Value),
    Activate(i32),
    Hide(i32, bool),
    Quit(i32),
}

/// waybar's `handle_clicked` actions, for makiwm windows or apps.
pub fn act(action: &str, t: &Task) -> Vec<Act> {
    let focus = |id: u64| Act::Niri(serde_json::json!({"FocusWindow": {"id": id}}));
    match (action, t.window, t.pid) {
        ("activate", Some(w), _) => vec![focus(w)],
        ("activate", None, Some(p)) => vec![Act::Activate(p)],
        ("minimize", _, Some(p)) => vec![Act::Hide(p, !t.minimized)],
        ("minimize-raise", _, Some(p)) if t.active && !t.minimized => vec![Act::Hide(p, true)],
        ("minimize-raise", Some(w), _) => vec![focus(w)],
        ("minimize-raise", None, Some(p)) => vec![Act::Activate(p)],
        ("close", Some(w), _) => vec![Act::Niri(serde_json::json!({"CloseWindow": {"id": w}}))],
        ("close", None, Some(p)) => vec![Act::Quit(p)],
        ("fullscreen", Some(w), _) => {
            vec![Act::Niri(
                serde_json::json!({"FullscreenWindow": {"id": w}}),
            )]
        }
        ("maximize", Some(w), _) => vec![
            focus(w),
            Act::Niri(serde_json::json!({"MaximizeColumn": {}})),
        ],
        _ => vec![],
    }
}

fn read_apps() -> Vec<App> {
    noren_macos::apps::regular()
        .into_iter()
        .map(|a| App {
            pid: a.pid,
            bundle: a.bundle,
            name: a.name,
            active: a.active,
            hidden: a.hidden,
        })
        .collect()
}

pub fn create(config: &Value) -> Box<dyn Module> {
    Box::new(Taskbar(Config::from_config(config)))
}

struct Taskbar(Config);

impl Module for Taskbar {
    fn run(self: Box<Self>, mut ctx: Ctx) -> BoxFuture {
        Box::pin(async move {
            let cfg = self.0;
            let sub = niri::subscribe();
            let mut rx = sub.rx.clone();
            // App launches, quits, activation and hiding: polled (cheap).
            let mut poll = tokio::time::interval(Duration::from_secs(1));
            let mut apps: Vec<App> = vec![];
            let mut shown: Vec<Task> = vec![];
            loop {
                let now = tasks(&cfg, &rx.borrow_and_update(), &apps, &ctx.output);
                if now != shown || shown.is_empty() {
                    ctx.publish(render(&cfg, &now));
                    shown = now;
                }
                tokio::select! {
                    r = rx.changed() => if r.is_err() { return },
                    _ = poll.tick() => {
                        crate::schedule::pause_point().await;
                        apps = tokio::task::spawn_blocking(read_apps).await.unwrap_or_default();
                    }
                    cmd = ctx.commands.recv() => match cmd {
                        None => return,
                        Some(Command::Event { name, target: Some(key), .. }) => {
                            let (Some(action), Some(t)) =
                                (cfg.action(&name), shown.iter().find(|t| t.key() == key))
                            else { continue };
                            for a in act(action, t) {
                                match a {
                                    Act::Niri(v) => niri::action(v).await,
                                    Act::Activate(p) => { tokio::task::spawn_blocking(move || noren_macos::apps::activate(p)); }
                                    Act::Hide(p, h) => { tokio::task::spawn_blocking(move || noren_macos::apps::set_hidden(p, h)); }
                                    Act::Quit(p) => { tokio::task::spawn_blocking(move || noren_macos::apps::quit(p)); }
                                }
                            }
                        }
                        Some(_) => {}
                    },
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn apps() -> Vec<App> {
        vec![
            App {
                pid: 10,
                bundle: "net.kovidgoyal.kitty".into(),
                name: "kitty".into(),
                active: true,
                hidden: false,
            },
            App {
                pid: 20,
                bundle: "app.zen-browser.zen".into(),
                name: "Zen".into(),
                active: false,
                hidden: true,
            },
        ]
    }

    fn out() -> OutputInfo {
        OutputInfo {
            name: "Built-in Retina Display".into(),
            connector: "eDP-1".into(),
            ..Default::default()
        }
    }

    #[test]
    fn apps_without_makiwm() {
        let cfg = Config::from_config(&json!({"format": "{icon} {name}", "active-first": true}));
        let t = tasks(&cfg, &State::default(), &apps(), &out());
        assert_eq!(t.len(), 2);
        let c = render(&cfg, &t);
        let kitty = &c.children[0];
        assert_eq!(kitty.classes, ["active"]);
        assert_eq!(
            kitty.children[1].image.as_deref(),
            Some("app:net.kovidgoyal.kitty")
        );
        assert_eq!(kitty.children[2].text, " kitty");
        assert!(kitty.children[0].hidden, "nothing before the icon");
        assert_eq!(c.children[1].classes, ["minimized"]);
        assert_eq!(kitty.tooltip.as_ref().unwrap().text, "kitty");
    }

    #[test]
    fn makiwm_windows_and_filters() {
        let state: State = {
            let mut s = State {
                connected: true,
                ..Default::default()
            };
            s.workspaces = serde_json::from_value(json!([
                {"id": 1, "idx": 1, "output": "eDP-1", "is_active": true, "is_focused": true},
                {"id": 2, "idx": 1, "output": "DP-1", "is_active": true}
            ]))
            .unwrap();
            s.windows = serde_json::from_value(json!([
                {"id": 7, "title": "~/noren", "app_id": "net.kovidgoyal.kitty", "pid": 10, "workspace_id": 1, "is_focused": true},
                {"id": 8, "title": "YouTube", "app_id": "app.zen-browser.zen", "pid": 20, "workspace_id": 2}
            ]))
            .unwrap();
            s
        };
        let cfg = Config::from_config(&json!({"format": "{title}", "rewrite": {"~/(.*)": "$1"}}));
        let t = tasks(&cfg, &state, &apps(), &out());
        assert_eq!(t.len(), 1, "only this output's windows");
        assert_eq!(t[0].name, "kitty");
        let c = render(&cfg, &t);
        assert_eq!(c.children[0].children.len(), 1, "no {{icon}}: text only");
        assert_eq!(c.children[0].children[0].text, "noren");
        let all = Config::from_config(
            &json!({"all-outputs": true, "ignore-list": ["Zen"], "app_ids-mapping": {"net.kovidgoyal.kitty": "kitty"}}),
        );
        let t = tasks(&all, &state, &apps(), &out());
        assert_eq!(t.len(), 1);
        assert_eq!(t[0].app_id, "kitty");
        assert_eq!(t[0].state(true), "A");
        // Actions.
        assert_eq!(
            act("close", &t[0]),
            [Act::Niri(json!({"CloseWindow": {"id": 7}}))]
        );
        assert_eq!(act("minimize-raise", &t[0]), [Act::Hide(10, true)]);
        let app_task = Task {
            pid: Some(20),
            ..Default::default()
        };
        assert_eq!(act("activate", &app_task), [Act::Activate(20)]);
        assert_eq!(act("fullscreen", &app_task), []);
        assert!(render(&cfg, &[]).classes.contains(&"empty".to_string()));
    }
}
