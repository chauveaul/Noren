//! `niri/window` for makiwm (NORE-271/272), after waybar's `modules/niri/window.cpp`.
//!
//! The focused workspace's active window (with `separate-outputs`: this output's active
//! workspace's): `box#window.module > [image, label]`, the label formatted with `{title}`,
//! `{app_id}`, `{col}`, `{max_col}` and passed through `rewrite`. noren adds `{row}` and
//! `{max_row}`, the window's place in its column; a column holding more than one window uses
//! `format-stacked` and adds `.stacked` (simple-bar's stack index). On `window#waybar` it sets
//! `.empty` (no window), `.solo` (the only window on its workspace) and, when solo, the app id
//! as a class (NORE-275).

use noren_format::{markup, Args};
use serde_json::Value;

use crate::label::{LabelConfig, LabelState, Render};
use crate::niri::State;
use crate::rewrite::Rules;
use crate::runtime::{BoxFuture, Command, Content, Ctx, Module, OutputInfo, Widget};

pub fn create(config: &Value) -> Box<dyn Module> {
    create_for(config, crate::wm::Backend::Niri)
}

/// The same module on another window manager's state (`aerospace/window`, …).
pub fn create_for(config: &Value, backend: crate::wm::Backend) -> Box<dyn Module> {
    Box::new(Window(Config::from(config), backend))
}

struct Config {
    label: LabelConfig,
    rewrite: Rules,
    separate_outputs: bool,
    show_empty: bool,
    icon: bool,
    icon_size: f32,
    max_length: Option<usize>,
    min_length: Option<usize>,
}

impl From<&Value> for Config {
    fn from(c: &Value) -> Self {
        let flag = |k: &str| c.get(k).and_then(Value::as_bool).unwrap_or(false);
        let len = |k: &str| c.get(k).and_then(Value::as_u64).map(|v| v as usize);
        Config {
            label: LabelConfig::from_config(c, "{title}", false),
            rewrite: Rules::from_config(c.get("rewrite")),
            separate_outputs: flag("separate-outputs"),
            show_empty: flag("show-empty"),
            icon: flag("icon"),
            icon_size: c.get("icon-size").and_then(Value::as_f64).unwrap_or(24.0) as f32,
            max_length: len("max-length"),
            min_length: len("min-length"),
        }
    }
}

struct Window(Config, crate::wm::Backend);

impl Module for Window {
    fn run(self: Box<Self>, mut ctx: Ctx) -> BoxFuture {
        Box::pin(async move {
            let cfg = self.0;
            let mut label = LabelState::default();
            let sub = crate::wm::subscribe(self.1);
            let mut rx = sub.rx.clone();
            loop {
                let content = render(&cfg, &label, &rx.borrow_and_update(), &ctx.output);
                ctx.publish(content);
                tokio::select! {
                    r = rx.changed() => if r.is_err() { return },
                    cmd = ctx.commands.recv() => match cmd {
                        Some(Command::Event { name, .. }) => {
                            label.handle_event(&cfg.label, &name);
                        }
                        Some(Command::Refresh) => crate::wm::refresh(self.1),
                        Some(_) => {}
                        None => return,
                    },
                }
            }
        })
    }
}

/// waybar's `sanitize_string`: markup-escapes quotes too.
fn sanitize(s: &str) -> String {
    markup::escape(s)
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn render(cfg: &Config, label: &LabelState, state: &State, out: &OutputInfo) -> Content {
    let ws = state.workspaces.iter().find(|w| {
        if cfg.separate_outputs {
            w.is_active && w.output.as_deref().is_some_and(|o| out.matches(o))
        } else {
            w.is_focused
        }
    });
    let win = ws
        .and_then(|w| w.active_window_id)
        .and_then(|id| state.windows.iter().find(|w| w.id == id));
    let mut bar_classes = vec![];
    let mut stacked = false;
    let (text, tooltip, app) = match win {
        Some(w) => {
            let max_col = state
                .windows
                .iter()
                .filter(|x| x.workspace_id == w.workspace_id)
                .filter_map(|x| x.position().map(|p| p.0 as i64))
                .max()
                .unwrap_or(-1);
            let title = sanitize(w.title.as_deref().unwrap_or_default());
            let app_id = w.app_id.clone().unwrap_or_default();
            let col = w.position().map(|p| p.0 as i64).unwrap_or(-1);
            let row = w.position().map(|p| p.1 as i64).unwrap_or(-1);
            let max_row = state
                .windows
                .iter()
                .filter(|x| x.workspace_id == w.workspace_id)
                .filter_map(|x| {
                    x.position()
                        .filter(|p| p.0 as i64 == col)
                        .map(|p| p.1 as i64)
                })
                .max()
                .unwrap_or(-1);
            stacked = col >= 0 && max_row > 1;
            let solo = !state
                .windows
                .iter()
                .any(|x| x.id != w.id && x.workspace_id == w.workspace_id);
            if solo {
                bar_classes.push("solo".into());
                if !app_id.is_empty() {
                    bar_classes.push(app_id.clone());
                }
            }
            let args = Args::new()
                .arg("title", title.clone())
                .arg("app_id", sanitize(&app_id))
                .arg("col", col)
                .arg("max_col", max_col)
                .arg("row", row)
                .arg("max_row", max_row);
            (Some(args), Some(title.clone()), Some(app_id))
        }
        None => {
            bar_classes.push("empty".into());
            if cfg.show_empty {
                let args = Args::new()
                    .arg("title", "")
                    .arg("app_id", "")
                    .arg("col", -1i64)
                    .arg("max_col", -1i64)
                    .arg("row", -1i64)
                    .arg("max_row", -1i64);
                (Some(args), None, None)
            } else {
                (None, None, None)
            }
        }
    };
    let Some(args) = text else {
        return Content {
            visible: false,
            bar_classes,
            ..Default::default()
        };
    };
    // The format, format-alt and tooltip-format rules of every label module.
    let rendered = label.render(
        &cfg.label,
        Render {
            args,
            status: stacked.then_some("stacked"),
            default_tooltip: tooltip,
            ..Default::default()
        },
    );
    let text = cfg.rewrite.rewrite(&rendered.text);
    let icon = app
        .filter(|a| cfg.icon && !a.is_empty())
        .map(|a| format!("app:{a}"));
    Content {
        visible: !text.is_empty() || cfg.show_empty,
        tooltip: rendered.tooltip,
        classes: rendered.classes,
        bar_classes,
        children: vec![
            Widget::image(icon.clone().unwrap_or_default(), cfg.icon_size).hidden(icon.is_none()),
            Widget {
                max_length: cfg.max_length,
                min_length: cfg.min_length,
                ..Widget::label(text, true)
            },
        ],
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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

    #[test]
    fn focused_window_with_rewrite_and_icon() {
        let cfg = Config::from(&json!({
            "format": "{title} [{col}/{max_col}] {app_id}",
            "icon": true, "icon-size": 14, "max-length": 48,
            "rewrite": {"(.*) com\\.apple\\.Safari": "$1 web"}
        }));
        let c = render(&cfg, &LabelState::default(), &state(), &out());
        assert!(c.visible);
        assert_eq!(c.children[0].image.as_deref(), Some("app:com.apple.Safari"));
        assert!(!c.children[0].hidden);
        assert_eq!(c.children[1].text, "Window 4623 [2/3] web");
        assert_eq!(c.children[1].max_length, Some(48));
        assert_eq!(c.tooltip.unwrap().text, "Window 4623");
        assert!(c.bar_classes.is_empty(), "three windows: not solo");
    }

    #[test]
    fn empty_and_solo() {
        let mut s = state();
        // Focus the empty workspace 3.
        s.apply(&json!({"WorkspaceActivated": {"id": 5, "focused": true}}));
        let cfg = Config::from(&json!({}));
        let c = render(&cfg, &LabelState::default(), &s, &out());
        assert!(!c.visible);
        assert_eq!(c.bar_classes, ["empty"]);
        let shown =
            Config::from(&json!({"show-empty": true, "format": "{title}", "rewrite": {"^$": "—"}}));
        let c = render(&shown, &LabelState::default(), &s, &out());
        assert_eq!(c.children[1].text, "—");
        // A lone window: solo plus its app id on window#waybar.
        s.apply(&json!({"WindowOpenedOrChanged": {"window": {"id": 9, "title": "a <b>", "app_id": "com.apple.TextEdit",
            "workspace_id": 5, "is_focused": true, "layout": {"pos_in_scrolling_layout": [1, 1]}}}}));
        s.apply(
            &json!({"WorkspaceActiveWindowChanged": {"workspace_id": 5, "active_window_id": 9}}),
        );
        let c = render(&cfg, &LabelState::default(), &s, &out());
        assert_eq!(c.bar_classes, ["solo", "com.apple.TextEdit"]);
        assert_eq!(c.children[1].text, "a &lt;b&gt;");
        assert!(c.children[0].hidden, "no icon unless `icon`");
    }

    #[test]
    fn stacked_columns_use_format_stacked() {
        let mut s = state();
        s.apply(&json!({"WorkspaceActivated": {"id": 5, "focused": true}}));
        for (id, row) in [(9, 1), (10, 2), (11, 3)] {
            s.apply(
                &json!({"WindowOpenedOrChanged": {"window": {"id": id, "title": format!("w{id}"),
                "app_id": "com.apple.TextEdit", "workspace_id": 5, "is_focused": id == 10,
                "layout": {"pos_in_scrolling_layout": [1, row]}}}}),
            );
        }
        s.apply(
            &json!({"WindowOpenedOrChanged": {"window": {"id": 12, "title": "w12",
            "app_id": "com.apple.Safari", "workspace_id": 5, "is_focused": false,
            "layout": {"pos_in_scrolling_layout": [2, 1]}}}}),
        );
        s.apply(
            &json!({"WorkspaceActiveWindowChanged": {"workspace_id": 5, "active_window_id": 10}}),
        );
        let cfg = Config::from(&json!({
            "format": "{title}", "format-stacked": "{title} {row}/{max_row}"
        }));
        let c = render(&cfg, &LabelState::default(), &s, &out());
        assert_eq!(c.children[1].text, "w10 2/3");
        assert!(c.classes.iter().any(|k| k == "stacked"), "{:?}", c.classes);
        // A column of one: the plain format, no class.
        s.apply(
            &json!({"WorkspaceActiveWindowChanged": {"workspace_id": 5, "active_window_id": 12}}),
        );
        let c = render(&cfg, &LabelState::default(), &s, &out());
        assert_eq!(c.children[1].text, "w12");
        assert!(!c.classes.iter().any(|k| k == "stacked"));
    }
}
