//! `image` (NORE-379), after waybar's `modules/image.cpp`: `box#image > image` (one picture)
//! or, with `multiple`, one per entry with its `marker` as a class.
//!
//! - Single: `path`, or `exec` printing `path` and an optional tooltip line; `size` (16),
//!   `interval` (re-read that often; none: once), `signal` (`noren msg signal N`), `tooltip`.
//!   `.empty` when there's no picture to show.
//! - `multiple`: `entries` (`path`, `marker`, `tooltip`, `on-click`) or `exec` printing them as a
//!   JSON array; each entry's `on-click` runs when that picture is clicked.
//! - Any noren image source works as a path: files, `sf:<symbol>` (SF Symbols), `app:<bundle>`.

use std::time::Duration;

use serde_json::Value;

use crate::runtime::{BoxFuture, Command, Content, Ctx, Module, Widget};

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Entry {
    pub path: String,
    pub marker: String,
    pub tooltip: String,
    pub on_click: String,
}

impl Entry {
    fn from_json(v: &Value) -> Entry {
        let s = |k: &str| {
            v.get(k)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string()
        };
        Entry {
            path: s("path"),
            marker: s("marker"),
            tooltip: s("tooltip"),
            on_click: s("on-click"),
        }
    }
}

pub struct Config {
    path: Option<String>,
    exec: Option<String>,
    entries: Vec<Entry>,
    multiple: bool,
    size: f32,
    interval: Option<Duration>,
    signal: Option<u8>,
    tooltip: bool,
}

impl Config {
    pub fn from_config(c: &Value) -> Self {
        let s = |k: &str| {
            c.get(k)
                .and_then(Value::as_str)
                .filter(|v| !v.is_empty())
                .map(str::to_owned)
        };
        Config {
            path: s("path"),
            exec: s("exec"),
            entries: c
                .get("entries")
                .and_then(Value::as_array)
                .map(|a| a.iter().map(Entry::from_json).collect())
                .unwrap_or_default(),
            multiple: c.get("multiple").and_then(Value::as_bool).unwrap_or(false),
            size: c.get("size").and_then(Value::as_f64).unwrap_or(16.0) as f32,
            interval: c
                .get("interval")
                .and_then(Value::as_f64)
                .filter(|i| *i > 0.0)
                .map(|i| Duration::from_secs_f64(i.max(0.001))),
            signal: c
                .get("signal")
                .and_then(Value::as_u64)
                .filter(|n| *n > 0)
                .map(|n| n as u8),
            tooltip: c.get("tooltip").and_then(Value::as_bool).unwrap_or(true),
        }
    }
}

/// `~/x` → `$HOME/x`.
fn expand(p: &str) -> String {
    match p.strip_prefix("~/") {
        Some(rest) => format!("{}/{rest}", std::env::var("HOME").unwrap_or_default()),
        None => p.to_string(),
    }
}

/// Whether a source can be drawn: a file that exists, or a symbolic source.
fn drawable(p: &str) -> bool {
    !p.is_empty()
        && (p.starts_with("sf:") || p.starts_with("app:") || std::path::Path::new(p).exists())
}

/// The single image's entry from `exec` output (`path\ntooltip`).
pub fn parse_single(out: &str) -> Entry {
    let mut lines = out.lines();
    Entry {
        path: lines.next().unwrap_or_default().trim().to_string(),
        tooltip: lines.next().unwrap_or_default().trim().to_string(),
        ..Default::default()
    }
}

/// `multiple` entries from `exec` output (a JSON array).
pub fn parse_multiple(out: &str) -> Vec<Entry> {
    serde_json::from_str::<Value>(out.trim())
        .ok()
        .and_then(|v| {
            v.as_array()
                .map(|a| a.iter().map(Entry::from_json).collect())
        })
        .unwrap_or_default()
}

pub fn render(cfg: &Config, entries: &[Entry]) -> Content {
    let entries: Vec<(usize, &Entry, String)> = entries
        .iter()
        .enumerate()
        .map(|(i, e)| (i, e, expand(&e.path)))
        .collect();
    let any = entries.iter().any(|(_, _, p)| drawable(p));
    let children = entries
        .iter()
        .map(|(i, e, p)| {
            let mut w = Widget::image(p.clone(), cfg.size).hidden(!drawable(p));
            if !e.marker.is_empty() {
                w = w.class(&e.marker);
            }
            if cfg.tooltip && !e.tooltip.is_empty() {
                w = w.tooltip(e.tooltip.clone(), true);
            }
            if !e.on_click.is_empty() {
                w = w.key(format!("entry:{i}"));
            }
            w
        })
        .collect();
    Content {
        visible: true,
        classes: if any { vec![] } else { vec!["empty".into()] },
        children,
        ..Default::default()
    }
}

async fn read(cfg: &Config) -> Vec<Entry> {
    if cfg.multiple {
        if let Some(cmd) = &cfg.exec {
            let out = crate::exec::output(cmd, &[])
                .await
                .map(|o| o.0)
                .unwrap_or_default();
            return parse_multiple(&out);
        }
        return cfg.entries.clone();
    }
    if let Some(p) = &cfg.path {
        return vec![Entry {
            path: p.clone(),
            ..Default::default()
        }];
    }
    if let Some(cmd) = &cfg.exec {
        let out = crate::exec::output(cmd, &[])
            .await
            .map(|o| o.0)
            .unwrap_or_default();
        return vec![parse_single(&out)];
    }
    vec![]
}

pub fn create(config: &Value) -> Box<dyn Module> {
    Box::new(Image(Config::from_config(config)))
}

struct Image(Config);

impl Module for Image {
    fn run(self: Box<Self>, mut ctx: Ctx) -> BoxFuture {
        Box::pin(async move {
            let cfg = self.0;
            let mut timer = cfg.interval.map(tokio::time::interval);
            let mut entries = read(&cfg).await;
            loop {
                ctx.publish(render(&cfg, &entries));
                tokio::select! {
                    _ = async { match timer.as_mut() { Some(t) => { t.tick().await; } None => std::future::pending().await } } => {}
                    cmd = ctx.commands.recv() => match cmd {
                        None => return,
                        Some(Command::Signal(n)) if Some(n) == cfg.signal => {}
                        Some(Command::Refresh) => {}
                        Some(Command::Event { name, target: Some(key), .. }) if name == "on-click" => {
                            let i = key.strip_prefix("entry:").and_then(|i| i.parse::<usize>().ok());
                            if let Some(e) = i.and_then(|i| entries.get(i)) {
                                crate::exec::spawn_detached(&e.on_click, &[]);
                            }
                            continue;
                        }
                        Some(_) => continue,
                    },
                }
                entries = read(&cfg).await;
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn single_and_multiple() {
        let e = parse_single("sf:music.note\nNow playing\n");
        assert_eq!(
            (e.path.as_str(), e.tooltip.as_str()),
            ("sf:music.note", "Now playing")
        );
        let cfg = Config::from_config(&json!({"size": 32}));
        let c = render(&cfg, &[e]);
        assert!(c.classes.is_empty());
        assert_eq!(c.children[0].image_size, Some(32.0));
        assert_eq!(c.children[0].tooltip.as_ref().unwrap().text, "Now playing");
        // A missing file: `.empty`.
        let c = render(
            &cfg,
            &[Entry {
                path: "/nonexistent.png".into(),
                ..Default::default()
            }],
        );
        assert_eq!(c.classes, ["empty"]);
        assert!(c.children[0].hidden);
        // multiple: markers and per-entry clicks.
        let many = parse_multiple(
            r#"[{"path": "sf:a", "marker": "dimmed", "on-click": "true"}, {"path": "sf:b"}]"#,
        );
        let c = render(&Config::from_config(&json!({"multiple": true})), &many);
        assert_eq!(c.children[0].classes, ["dimmed"]);
        assert_eq!(c.children[0].key.as_deref(), Some("entry:0"));
        assert!(c.children[1].key.is_none());
        assert_eq!(
            expand("~/x.png"),
            format!("{}/x.png", std::env::var("HOME").unwrap())
        );
    }
}
