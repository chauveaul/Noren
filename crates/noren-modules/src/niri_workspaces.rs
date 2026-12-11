//! `niri/workspaces` for makiwm (NORE-263), after waybar's `modules/niri/workspaces.cpp`.
//!
//! Node tree: `box#workspaces.module > button.niri-workspace#niri-workspace-<value>
//! (.focused .active .urgent .empty .current_output) > box > [label, box > button.niri-taskbar-btn
//! (.focused) > image]`. A click focuses the workspace (or, on a taskbar icon, the window;
//! middle click closes it); scrolling moves up or down.
//!
//! As in waybar, `workspace-taskbar` hides the label. noren's `show-label: true` inside it
//! keeps the label next to the icons (➕).

use noren_format::{markup, Args, FormatString};
use regex::Regex;
use serde_json::{json, Value};

use crate::niri::{State, Window, Workspace};
use crate::rewrite::{substitute, Rules};
use crate::runtime::{BoxFuture, Command, Content, Ctx, Module, OutputInfo, Widget};

pub fn create(config: &Value) -> Box<dyn Module> {
    create_for(config, crate::wm::Backend::Niri)
}

/// The same module on another window manager's state (`aerospace/workspaces`, …).
pub fn create_for(config: &Value, backend: crate::wm::Backend) -> Box<dyn Module> {
    Box::new(Workspaces(Config::from(config), backend))
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Sort {
    Default,
    Id,
    Name,
    Coordinates,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Display {
    All,
    OnlyPopulated,
    KeepNamed,
}

#[derive(Debug, Clone)]
struct Taskbar {
    icon_size: f32,
    show_label: bool,
    /// ➕ One icon per app (simple-bar's `hideDuplicateAppsInSpaces`).
    hide_duplicates: bool,
}

#[derive(Debug, Clone)]
struct Config {
    format: Option<FormatString>,
    icons: Value,
    all_outputs: bool,
    current_only: bool,
    hide_empty: bool,
    display: Display,
    ignore: Vec<Regex>,
    sort: Sort,
    disable_click: bool,
    markup: bool,
    taskbar: Option<Taskbar>,
    rewrite: Rules,
    rewrite_default: String,
    separator: String,
}

impl From<&Value> for Config {
    fn from(c: &Value) -> Self {
        let flag = |k: &str| c.get(k).and_then(Value::as_bool).unwrap_or(false);
        let s = |k: &str| c.get(k).and_then(Value::as_str);
        let taskbar = c
            .get("workspace-taskbar")
            .filter(|t| t.get("enable").and_then(Value::as_bool).unwrap_or(false))
            .map(|t| Taskbar {
                icon_size: t.get("icon-size").and_then(Value::as_f64).unwrap_or(16.0) as f32,
                show_label: t
                    .get("show-label")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                hide_duplicates: t
                    .get("hide-duplicates")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            });
        Config {
            format: s("format").map(FormatString::new),
            icons: c.get("format-icons").cloned().unwrap_or(Value::Null),
            all_outputs: flag("all-outputs"),
            current_only: flag("current-only"),
            hide_empty: flag("hide-empty"),
            display: match s("display-condition") {
                Some("only-populated") => Display::OnlyPopulated,
                Some("keep-named") => Display::KeepNamed,
                _ => Display::All,
            },
            ignore: c
                .get("ignore-workspaces")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .filter_map(|r| match Regex::new(&format!("^(?:{r})$")) {
                            Ok(re) => Some(re),
                            Err(e) => {
                                tracing::warn!("ignore-workspaces: invalid rule {r:?}: {e}");
                                None
                            }
                        })
                        .collect()
                })
                .unwrap_or_default(),
            sort: if flag("sort-by-id") {
                Sort::Id
            } else if flag("sort-by-name") || flag("sort-by-number") {
                Sort::Name
            } else if flag("sort-by-coordinates") {
                Sort::Coordinates
            } else {
                Sort::Default
            },
            disable_click: flag("disable-click"),
            markup: !flag("disable-markup"),
            taskbar,
            rewrite: Rules::from_config(c.get("window-rewrite")),
            rewrite_default: s("window-rewrite-default").unwrap_or("?").to_string(),
            separator: s("format-window-separator").unwrap_or(" ").to_string(),
        }
    }
}

struct Workspaces(Config, crate::wm::Backend);

impl Module for Workspaces {
    fn run(self: Box<Self>, mut ctx: Ctx) -> BoxFuture {
        Box::pin(async move {
            let (cfg, backend) = (self.0, self.1);
            let sub = crate::wm::subscribe(backend);
            let mut rx = sub.rx.clone();
            loop {
                let content = render(&cfg, &rx.borrow_and_update(), &ctx.output);
                ctx.publish(content);
                tokio::select! {
                    r = rx.changed() => if r.is_err() { return },
                    cmd = ctx.commands.recv() => match cmd {
                        Some(Command::Refresh) => crate::wm::refresh(backend),
                        Some(Command::Event { name, target, .. }) => {
                            let state = rx.borrow().clone();
                            if let Some(a) = action(&cfg, &state, &name, target.as_deref()) {
                                tokio::spawn(async move { crate::wm::perform(backend, &state, a).await });
                            }
                        }
                        Some(_) => {}
                        None => return,
                    },
                }
            }
        })
    }
}

/// The niri action for a pointer event, if any.
fn action(cfg: &Config, state: &State, event: &str, target: Option<&str>) -> Option<Value> {
    let target = target.unwrap_or_default();
    if let Some(id) = target
        .strip_prefix("win:")
        .and_then(|i| i.parse::<u64>().ok())
    {
        return match event {
            "on-click" => Some(json!({"FocusWindow": {"id": id}})),
            "on-click-middle-release" => Some(json!({"CloseWindow": {"id": id}})),
            _ => None,
        };
    }
    match event {
        "on-click" if !cfg.disable_click => {
            let id = target.strip_prefix("ws:")?.parse::<u64>().ok()?;
            state
                .workspaces
                .iter()
                .any(|w| w.id == id)
                .then(|| json!({"FocusWorkspace": {"reference": {"Id": id}}}))
        }
        "on-scroll-down" | "on-scroll-right" => Some(json!({"FocusWorkspaceDown": {}})),
        "on-scroll-up" | "on-scroll-left" => Some(json!({"FocusWorkspaceUp": {}})),
        _ => None,
    }
}

/// Whether a workspace's output is this bar's.
fn on_output(ws: &Workspace, out: &OutputInfo) -> bool {
    ws.output.as_deref().is_some_and(|o| out.matches(o))
}

/// The workspaces this bar shows, in order.
fn mine<'a>(cfg: &Config, state: &'a State, out: &OutputInfo) -> Vec<&'a Workspace> {
    let mut list: Vec<&Workspace> = state
        .workspaces
        .iter()
        .filter(|ws| !cfg.ignore.iter().any(|re| re.is_match(&ws.value())))
        .filter(|ws| match cfg.display {
            Display::All => true,
            Display::OnlyPopulated => ws.active_window_id.is_some() || ws.is_active,
            Display::KeepNamed => {
                ws.name.is_some() || ws.active_window_id.is_some() || ws.is_active
            }
        })
        .filter(|ws| cfg.all_outputs || on_output(ws, out))
        .collect();
    let numeric = list
        .iter()
        .all(|w| !w.value().is_empty() && w.value().bytes().all(|b| b.is_ascii_digit()));
    list.sort_by(|a, b| {
        let out = |w: &Workspace| w.output.clone().unwrap_or_default();
        match cfg.sort {
            Sort::Id => a.id.cmp(&b.id),
            Sort::Name => {
                let (an, bn) = (a.value(), b.value());
                if an == bn {
                    a.id.cmp(&b.id)
                } else if numeric {
                    (an.len(), an).cmp(&(bn.len(), bn))
                } else {
                    an.cmp(&bn)
                }
            }
            Sort::Coordinates | Sort::Default => out(a)
                .cmp(&out(b))
                .then(a.idx.cmp(&b.idx))
                .then(a.id.cmp(&b.id)),
        }
    });
    list
}

/// A workspace's windows in layout order (tiled by column and row, then floating).
fn windows_of<'a>(state: &'a State, ws: &Workspace) -> Vec<&'a Window> {
    let mut w: Vec<&Window> = state
        .windows
        .iter()
        .filter(|w| w.workspace_id == Some(ws.id))
        .collect();
    w.sort_by_key(|w| (w.position().is_none(), w.position()));
    w
}

/// `{icon}`: `format-icons` by state, then name or index, then `default`.
fn icon(cfg: &Config, ws: &Workspace, value: &str) -> String {
    let icons = &cfg.icons;
    if !icons.is_object() {
        return value.to_string();
    }
    let get = |k: &str| icons.get(k).and_then(Value::as_str).map(str::to_owned);
    let by_state = [
        (ws.is_urgent, "urgent"),
        (ws.is_active, "active"),
        (ws.is_focused, "focused"),
        (ws.active_window_id.is_none(), "empty"),
    ];
    by_state
        .iter()
        .filter(|(on, _)| *on)
        .find_map(|(_, k)| get(k))
        .or_else(|| ws.name.as_deref().and_then(get))
        .or_else(|| get(&ws.idx.to_string()))
        .or_else(|| get("default"))
        .unwrap_or_else(|| value.to_string())
}

/// The taskbar's buttons: each window with its tooltip (its title, else its app id). With
/// `hide_duplicates`, one per app id at its first window's place, standing for the app's focused
/// window if it has one (so clicks go there and it carries `.focused`), with every title in the
/// tooltip. Windows without an app id are never merged.
fn taskbar_entries<'a>(wins: &[&'a Window], hide_duplicates: bool) -> Vec<(&'a Window, String)> {
    let title = |w: &Window| w.title.clone().or(w.app_id.clone()).unwrap_or_default();
    if !hide_duplicates {
        return wins.iter().map(|w| (*w, title(w))).collect();
    }
    let mut out: Vec<(&'a Window, String)> = vec![];
    let mut apps: Vec<&str> = vec![];
    for w in wins {
        let app = w.app_id.as_deref().filter(|a| !a.is_empty());
        match app.and_then(|a| apps.iter().position(|x| *x == a)) {
            Some(i) => {
                let (rep, titles) = &mut out[i];
                titles.push('\n');
                titles.push_str(&title(w));
                if w.is_focused {
                    *rep = w;
                }
            }
            None => {
                out.push((*w, title(w)));
                // Keep `apps` index-aligned with `out`.
                apps.push(app.unwrap_or_default());
            }
        }
    }
    out
}

/// `{windows}`: each window through `window-rewrite`, joined by `format-window-separator`.
fn windows_text(cfg: &Config, wins: &[&Window]) -> String {
    let reps: Vec<String> = wins
        .iter()
        .filter_map(|w| {
            let single = |s: &Option<String>| s.as_deref().unwrap_or_default().replace('\n', " ");
            let (mut app, mut title) = (single(&w.app_id), single(&w.title));
            if cfg.markup {
                app = markup::escape(&app);
                title = markup::escape(&title);
            }
            if app.is_empty() && title.is_empty() {
                return None;
            }
            let rep = cfg
                .rewrite
                .find(&format!("app_id<{app}> title<{title}>"))
                .or_else(|| cfg.rewrite.find(&format!("app_id<{app}>")))
                .or_else(|| cfg.rewrite.find(&format!("title<{title}>")))
                .unwrap_or_else(|| cfg.rewrite_default.clone());
            Some(substitute(&rep, &app, &title))
        })
        .collect();
    reps.join(&cfg.separator)
}

fn render(cfg: &Config, state: &State, out: &OutputInfo) -> Content {
    if !state.connected {
        return Content {
            visible: true,
            classes: vec!["disconnected".into()],
            ..Default::default()
        };
    }
    let list = mine(cfg, state, out);
    let total = list.len();
    let children = list
        .iter()
        .map(|ws| {
            let value = ws.value();
            let wins = windows_of(state, ws);
            let label = match &cfg.format {
                Some(f) => f.render(
                    &Args::new()
                        .arg("icon", icon(cfg, ws, &value))
                        .arg("value", value.as_str())
                        .arg("name", ws.name.clone().unwrap_or_default())
                        .arg("index", ws.idx as u64)
                        .arg("output", ws.output.clone().unwrap_or_default())
                        .arg("total", total)
                        .arg("windows", windows_text(cfg, &wins)),
                ),
                None => value.clone(),
            };
            let hidden = if cfg.current_only {
                !(if cfg.all_outputs {
                    ws.is_focused
                } else {
                    ws.is_active
                })
            } else if cfg.hide_empty {
                ws.active_window_id.is_none() && !ws.is_focused
            } else {
                false
            };
            let mut inner = Widget::new("box").child(
                Widget::label(label, cfg.markup)
                    .hidden(cfg.taskbar.as_ref().is_some_and(|t| !t.show_label)),
            );
            if let Some(t) = &cfg.taskbar {
                let mut bar = Widget::new("box");
                for (w, title) in taskbar_entries(&wins, t.hide_duplicates) {
                    let face = match w.app_id.as_deref().filter(|a| !a.is_empty()) {
                        Some(app) => Widget::image(format!("app:{app}"), t.icon_size),
                        None => Widget::label(fallback(&title), false),
                    };
                    bar = bar.child(
                        Widget::new("button")
                            .class("niri-taskbar-btn")
                            .class_if("focused", w.is_focused)
                            .key(format!("win:{}", w.id))
                            .tooltip(markup::escape(&title), true)
                            .child(face),
                    );
                }
                inner = inner.child(bar);
            }
            Widget::new("button")
                .id(format!("niri-workspace-{value}"))
                .class("niri-workspace")
                .class_if("focused", ws.is_focused)
                .class_if("active", ws.is_active)
                .class_if("urgent", ws.is_urgent)
                .class_if("empty", ws.active_window_id.is_none())
                .class_if("current_output", on_output(ws, out))
                .key(format!("ws:{}", ws.id))
                .hidden(hidden)
                .child(inner)
        })
        .collect();
    Content {
        visible: true,
        children,
        ..Default::default()
    }
}

/// A taskbar button's text when the window has no app id: its first three characters.
fn fallback(title: &str) -> String {
    let s: String = title.chars().filter(|c| !c.is_control()).take(3).collect();
    if s.is_empty() {
        "?".into()
    } else {
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> State {
        let mut s = State::default();
        for line in include_str!("../tests/fixtures/makiwm-events.jsonl").lines() {
            s.apply(&serde_json::from_str(line).unwrap());
        }
        s.connected = true;
        s
    }

    fn out() -> OutputInfo {
        OutputInfo {
            name: "Built-in Retina Display".into(),
            connector: "Built-in Retina Display".into(),
            ..Default::default()
        }
    }

    fn describe(w: &Widget) -> String {
        let mut s = w.tag.to_string();
        if let Some(id) = &w.id {
            s += &format!("#{id}");
        }
        for c in &w.classes {
            s += &format!(".{c}");
        }
        if w.hidden {
            s += "(hidden)";
        }
        s
    }

    #[test]
    fn buttons_like_waybar() {
        let cfg = Config::from(&json!({"format": "{value}"}));
        let c = render(&cfg, &state(), &out());
        let names: Vec<String> = c.children.iter().map(describe).collect();
        assert_eq!(
            names,
            [
                "button#niri-workspace-1.niri-workspace.current_output",
                "button#niri-workspace-2.niri-workspace.focused.active.current_output",
                "button#niri-workspace-3.niri-workspace.empty.current_output",
            ]
        );
        let label = &c.children[1].children[0].children[0];
        assert_eq!((label.tag, label.text.as_str()), ("label", "2"));
        assert_eq!(c.children[1].key.as_deref(), Some("ws:3"));
        // Other outputs' workspaces stay off this bar unless all-outputs.
        let other = OutputInfo {
            name: "DELL".into(),
            connector: "DP-1".into(),
            ..Default::default()
        };
        assert!(render(&cfg, &state(), &other).children.is_empty());
        let all = Config::from(&json!({"all-outputs": true}));
        assert_eq!(render(&all, &state(), &other).children.len(), 3);
    }

    #[test]
    fn hiding_and_icons() {
        let s = state();
        let hide = Config::from(&json!({"hide-empty": true}));
        let c = render(&hide, &s, &out());
        assert!(c.children[2].hidden && !c.children[0].hidden);
        let cur = Config::from(&json!({"current-only": true}));
        let c = render(&cur, &s, &out());
        assert_eq!(c.children.iter().filter(|w| !w.hidden).count(), 1);
        let icons = Config::from(&json!({"format": "{icon}",
            "format-icons": {"active": "●", "empty": "○", "default": "·"}}));
        let c = render(&icons, &s, &out());
        let text = |i: usize| c.children[i].children[0].children[0].text.clone();
        assert_eq!(
            (text(0), text(1), text(2)),
            ("·".into(), "●".into(), "○".into())
        );
        let ignore = Config::from(&json!({"ignore-workspaces": ["[13]"]}));
        assert_eq!(render(&ignore, &s, &out()).children.len(), 1);
        let populated = Config::from(&json!({"display-condition": "only-populated"}));
        assert_eq!(render(&populated, &s, &out()).children.len(), 2);
    }

    #[test]
    fn taskbar_hides_duplicate_apps() {
        let w = |id: u64, app: Option<&str>, title: &str, focused: bool| Window {
            id,
            app_id: app.map(str::to_owned),
            title: Some(title.into()),
            is_focused: focused,
            ..Default::default()
        };
        let wins = [
            w(1, Some("kitty"), "a", false),
            w(2, Some("safari"), "b", false),
            w(3, Some("kitty"), "c", true),
            w(4, None, "d", false),
            w(5, None, "e", false),
        ];
        let refs: Vec<&Window> = wins.iter().collect();
        assert_eq!(taskbar_entries(&refs, false).len(), 5);
        let got: Vec<(u64, String)> = taskbar_entries(&refs, true)
            .into_iter()
            .map(|(w, t)| (w.id, t))
            .collect();
        // kitty keeps its first place but stands for the focused window 3.
        assert_eq!(
            got,
            [
                (3, "a\nc".to_string()),
                (2, "b".to_string()),
                (4, "d".to_string()),
                (5, "e".to_string())
            ]
        );
        let cfg =
            Config::from(&json!({"workspace-taskbar": {"enable": true, "hide-duplicates": true}}));
        assert!(cfg.taskbar.unwrap().hide_duplicates);
    }

    #[test]
    fn taskbar_and_windows() {
        let s = state();
        let tb = Config::from(&json!({"workspace-taskbar": {"enable": true, "icon-size": 14}}));
        let c = render(&tb, &s, &out());
        let ws2 = &c.children[1].children[0];
        assert!(ws2.children[0].hidden, "waybar hides the label");
        let icons: Vec<String> = ws2.children[1]
            .children
            .iter()
            .map(|b| b.children[0].image.clone().unwrap())
            .collect();
        assert_eq!(
            icons,
            [
                "app:com.apple.MobileSMS",
                "app:com.apple.Safari",
                "app:com.apple.calculator"
            ]
        );
        assert!(ws2.children[1].children[1]
            .classes
            .contains(&"focused".to_string()));
        let keep =
            Config::from(&json!({"workspace-taskbar": {"enable": true, "show-label": true}}));
        assert!(!render(&keep, &s, &out()).children[1].children[0].children[0].hidden);

        let rw = Config::from(&json!({"format": "{value} {windows}",
            "window-rewrite": {"app_id<com\\.apple\\.Safari>": "S", "title<.*>": "W"},
            "window-rewrite-default": "?"}));
        let c = render(&rw, &s, &out());
        // Rules run in key order and search unanchored, so Safari's `app_id<…>` rule wins
        // over `title<.*>` for it.
        assert_eq!(c.children[1].children[0].children[0].text, "2 W S W");
        let only_app = Config::from(&json!({"format": "{windows}",
            "window-rewrite": {"app_id<com\\.apple\\.Safari>$": "S"}, "window-rewrite-default": "·"}));
        assert_eq!(
            render(&only_app, &s, &out()).children[1].children[0].children[0].text,
            "· S ·"
        );
    }

    #[test]
    fn actions() {
        let s = state();
        let cfg = Config::from(&json!({}));
        assert_eq!(
            action(&cfg, &s, "on-click", Some("ws:5")),
            Some(json!({"FocusWorkspace": {"reference": {"Id": 5}}}))
        );
        assert_eq!(action(&cfg, &s, "on-click", Some("ws:99")), None);
        assert_eq!(
            action(&cfg, &s, "on-scroll-down", None),
            Some(json!({"FocusWorkspaceDown": {}}))
        );
        assert_eq!(
            action(&cfg, &s, "on-click", Some("win:121")),
            Some(json!({"FocusWindow": {"id": 121}}))
        );
        assert_eq!(
            action(&cfg, &s, "on-click-middle-release", Some("win:121")),
            Some(json!({"CloseWindow": {"id": 121}}))
        );
        let off = Config::from(&json!({"disable-click": true}));
        assert_eq!(action(&off, &s, "on-click", Some("ws:5")), None);
        assert!(render(&cfg, &State::default(), &out())
            .classes
            .contains(&"disconnected".to_string()));
    }
}
