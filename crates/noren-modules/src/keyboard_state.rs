//! `keyboard-state` (NORE-333), after waybar's `modules/keyboard_state.cpp`:
//! `box#keyboard-state > label.numlock, label.capslock, label.scrolllock`, each shown when its
//! option (`numlock`, `capslock`, `scrolllock`, all false by default) is on, with `.locked`
//! while the lock is on.
//!
//! Macs only have Caps Lock: Num Lock and Scroll Lock always read unlocked. `device-path` and
//! `binding-keys` (libinput) don't apply. Polled every `interval` (1 s).

use std::time::Duration;

use noren_format::{Args, FormatString};
use serde_json::Value;

use crate::runtime::{BoxFuture, Command, Content, Ctx, Module, Widget};
use crate::schedule::Ticker;

const KEYS: [(&str, &str); 3] = [
    ("numlock", "Num"),
    ("capslock", "Caps"),
    ("scrolllock", "Scroll"),
];

pub struct Config {
    shown: [bool; 3],
    formats: [String; 3],
    icons: [(String, String); 3],
    interval: Duration,
}

impl Config {
    pub fn from_config(c: &Value) -> Self {
        let common = c.get("format-icons").filter(|i| {
            i.get("locked").is_some_and(Value::is_string)
                || i.get("unlocked").is_some_and(Value::is_string)
        });
        let pair = |o: Option<&Value>| {
            let s = |k: &str, d: &str| {
                o.and_then(|o| o.get(k))
                    .and_then(Value::as_str)
                    .unwrap_or(d)
                    .to_string()
            };
            (s("unlocked", "unlocked"), s("locked", "locked"))
        };
        Config {
            shown: KEYS.map(|(k, _)| c.get(k).and_then(Value::as_bool).unwrap_or(false)),
            formats: KEYS.map(|(k, _)| match c.get("format") {
                Some(Value::String(f)) => f.clone(),
                Some(Value::Object(o)) => o
                    .get(k)
                    .and_then(Value::as_str)
                    .unwrap_or("{name} {icon}")
                    .to_string(),
                _ => "{name} {icon}".to_string(),
            }),
            icons: KEYS.map(|(k, _)| match common {
                Some(i) => pair(Some(i)),
                None => pair(c.get("format-icons").and_then(|i| i.get(k))),
            }),
            interval: Ticker::interval_from(c, 1.0),
        }
    }
}

/// The labels for the lock states `[num, caps, scroll]`.
pub fn render(cfg: &Config, locks: [bool; 3]) -> Content {
    let children = (0..3)
        .map(|i| {
            let (class, name) = KEYS[i];
            let icon = if locks[i] {
                &cfg.icons[i].1
            } else {
                &cfg.icons[i].0
            };
            let args = Args::new().arg("icon", icon.clone()).arg("name", name);
            Widget::label(FormatString::new(&cfg.formats[i]).render(&args), true)
                .class(class)
                .class_if("locked", locks[i])
                .hidden(!cfg.shown[i])
        })
        .collect();
    Content {
        visible: cfg.shown.iter().any(|s| *s),
        children,
        ..Default::default()
    }
}

pub fn create(config: &Value) -> Box<dyn Module> {
    Box::new(KeyboardState(Config::from_config(config)))
}

struct KeyboardState(Config);

impl Module for KeyboardState {
    fn run(self: Box<Self>, mut ctx: Ctx) -> BoxFuture {
        Box::pin(async move {
            let mut ticker = Ticker::new(self.0.interval, false);
            let mut last = None;
            loop {
                let locks = [false, noren_macos::input::caps_lock(), false];
                if last != Some(locks) {
                    ctx.publish(render(&self.0, locks));
                    last = Some(locks);
                }
                tokio::select! {
                    _ = ticker.tick() => {}
                    cmd = ctx.commands.recv() => match cmd {
                        None => return,
                        Some(Command::Refresh) => last = None,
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

    #[test]
    fn labels_and_icons() {
        let cfg = Config::from_config(&json!({
            "capslock": true,
            "numlock": true,
            "format": {"capslock": "C {icon}", "numlock": "N {icon}"},
            "format-icons": {"locked": "", "unlocked": ""}
        }));
        let c = render(&cfg, [false, true, false]);
        assert!(c.visible);
        assert_eq!(c.children[1].text, "C ");
        assert_eq!(c.children[1].classes, ["capslock", "locked"]);
        assert_eq!(c.children[0].text, "N ");
        assert!(c.children[2].hidden);
        // Per-key icons and the default format.
        let cfg = Config::from_config(&json!({
            "capslock": true,
            "format-icons": {"capslock": {"locked": "A", "unlocked": "a"}}
        }));
        assert_eq!(
            render(&cfg, [false, false, false]).children[1].text,
            "Caps a"
        );
        // Nothing enabled: hidden, as waybar shows no labels.
        assert!(!render(&Config::from_config(&json!({})), [false; 3]).visible);
    }
}
