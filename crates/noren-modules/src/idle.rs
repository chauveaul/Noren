//! `idle_inhibitor` and `inhibitor` (NORE-335), after waybar's `idle_inhibitor.cpp` and
//! `inhibitor.cpp`, as macOS power assertions (what `caffeinate` makes).
//!
//! - `idle_inhibitor`: a click toggles a "prevent idle display sleep" assertion shared by every
//!   `idle_inhibitor` (as waybar shares one status). `timeout` (minutes) turns it off again,
//!   or with `wait-for-activity` once you've been idle that long. `dynamic-timeouts`: left
//!   click activates, right click deactivates, middle click deactivates and resets the
//!   timeout, and scrolling changes the timeout by `timeout-step` (10) minutes. noren keeps the
//!   status when scrolling (waybar turns it off). `start-activated`; `{status}`, `{timeout}`,
//!   `{timeleft}`, `{icon}`; `tooltip-format-activated` / `-deactivated`. `signal` (SIGRTMIN)
//!   doesn't exist on macOS.
//! - `inhibitor`: logind's `what` mapped to assertions: `idle` keeps the display awake, `sleep`
//!   the system; the `handle-*` kinds have no macOS equivalent. Each module holds its own.

use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use noren_format::{Args, FormatString};
use noren_macos::power::{Assertion, Keep};
use serde_json::Value;
use tokio::sync::watch;

use crate::label::Icons;
use crate::runtime::{BoxFuture, Command, Content, Ctx, Module, TooltipContent};

/// The status every `idle_inhibitor` shares.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Shared {
    pub active: bool,
    /// When the timeout turns it off.
    pub until: Option<Instant>,
}

struct Global {
    tx: watch::Sender<Shared>,
    assertion: Mutex<Option<Assertion>>,
    started: Mutex<bool>,
}

fn global() -> &'static Global {
    static G: OnceLock<Global> = OnceLock::new();
    G.get_or_init(|| Global {
        tx: watch::channel(Shared::default()).0,
        assertion: Mutex::new(None),
        started: Mutex::new(false),
    })
}

fn set(active: bool, until: Option<Instant>) {
    let g = global();
    let mut a = g.assertion.lock().unwrap_or_else(|e| e.into_inner());
    if active && a.is_none() {
        *a = Assertion::new(Keep::Display, "noren idle_inhibitor");
    } else if !active {
        *a = None;
    }
    g.tx.send_replace(Shared {
        active,
        until: until.filter(|_| active),
    });
}

pub struct IdleConfig {
    format: String,
    icons: Icons,
    raw: Value,
    timeout: f64,
    step: f64,
    dynamic: bool,
    wait_for_activity: bool,
    start_activated: bool,
    tooltip: bool,
}

impl IdleConfig {
    pub fn from_config(c: &Value) -> Self {
        let b = |k: &str| c.get(k).and_then(Value::as_bool).unwrap_or(false);
        IdleConfig {
            format: c
                .get("format")
                .and_then(Value::as_str)
                .unwrap_or("{status}")
                .to_string(),
            icons: Icons::from_config(c),
            raw: c.clone(),
            timeout: c
                .get("timeout")
                .and_then(Value::as_f64)
                .unwrap_or(0.0)
                .max(0.0),
            step: c
                .get("timeout-step")
                .and_then(Value::as_f64)
                .unwrap_or(10.0),
            dynamic: b("dynamic-timeouts") || b("dynamic-timeout"),
            wait_for_activity: b("wait-for-activity"),
            start_activated: b("start-activated"),
            tooltip: c.get("tooltip").and_then(Value::as_bool).unwrap_or(true),
        }
    }

    fn until(&self, timeout: f64) -> Option<Instant> {
        (timeout > 0.0 && !self.wait_for_activity)
            .then(|| Instant::now() + Duration::from_secs_f64(timeout * 60.0))
    }
}

/// waybar's `update()`.
pub fn render_idle(cfg: &IdleConfig, s: &Shared, timeout: f64, now: Instant) -> Content {
    let status = if s.active { "activated" } else { "deactivated" };
    let timeleft = s
        .until
        .map(|u| (u.saturating_duration_since(now).as_secs() / 60) as i64)
        .unwrap_or(0);
    let args = Args::new()
        .arg("status", status)
        .arg("timeout", timeout)
        .arg("timeleft", timeleft)
        .arg("icon", cfg.icons.get(Some(0.0), Some(status), 100));
    let text = FormatString::new(&cfg.format).render(&args);
    let tooltip = cfg.tooltip.then(|| {
        let f = cfg
            .raw
            .get(format!("tooltip-format-{status}"))
            .and_then(Value::as_str)
            .map(str::to_owned);
        TooltipContent {
            text: f
                .map(|f| FormatString::new(&f).render(&args))
                .unwrap_or_else(|| text.clone()),
            markup: true,
        }
    });
    Content {
        visible: !text.is_empty(),
        text,
        markup: true,
        tooltip,
        classes: vec![status.to_string()],
        ..Default::default()
    }
}

pub fn create_idle(config: &Value) -> Box<dyn Module> {
    Box::new(IdleInhibitor(IdleConfig::from_config(config)))
}

struct IdleInhibitor(IdleConfig);

impl Module for IdleInhibitor {
    fn run(self: Box<Self>, mut ctx: Ctx) -> BoxFuture {
        Box::pin(async move {
            let cfg = self.0;
            let mut timeout = cfg.timeout;
            let mut rx = global().tx.subscribe();
            {
                let mut started = global().started.lock().unwrap_or_else(|e| e.into_inner());
                if !*started {
                    *started = true;
                    if cfg.start_activated {
                        set(true, cfg.until(timeout));
                    }
                }
            }
            // The minute countdown, the timeout and idleness checks.
            let mut tick = tokio::time::interval(Duration::from_secs(10));
            loop {
                let s = *rx.borrow_and_update();
                ctx.publish(render_idle(&cfg, &s, timeout, Instant::now()));
                tokio::select! {
                    r = rx.changed() => if r.is_err() { return },
                    _ = tick.tick() => {
                        let s = *rx.borrow();
                        if s.active && s.until.is_some_and(|u| Instant::now() >= u) {
                            set(false, None);
                        }
                        if s.active && cfg.wait_for_activity && timeout > 0.0 {
                            let idle = tokio::task::spawn_blocking(noren_macos::input::idle_seconds)
                                .await
                                .ok()
                                .flatten()
                                .unwrap_or(0.0);
                            if idle >= timeout * 60.0 {
                                set(false, None);
                            }
                        }
                    }
                    cmd = ctx.commands.recv() => match cmd {
                        None => return,
                        Some(Command::Event { name, .. }) => {
                            let active = rx.borrow().active;
                            match name.as_str() {
                                "on-click" if cfg.dynamic => set(true, cfg.until(timeout)),
                                "on-click" => set(!active, if active { None } else { cfg.until(timeout) }),
                                "on-click-right" if cfg.dynamic => set(false, None),
                                "on-click-middle" if cfg.dynamic => {
                                    timeout = cfg.timeout;
                                    set(false, None);
                                }
                                "on-scroll-up" | "on-scroll-down" if cfg.dynamic => {
                                    let up = name == "on-scroll-up";
                                    timeout = (timeout + if up { cfg.step } else { -cfg.step }).max(0.0);
                                    if active {
                                        set(true, cfg.until(timeout));
                                    } else {
                                        // Re-render with the new timeout.
                                        global().tx.send_modify(|_| {});
                                    }
                                }
                                _ => {}
                            }
                        }
                        Some(_) => {}
                    },
                }
            }
        })
    }
}

/// logind `what` → the assertions it maps to.
pub fn what_to_keep(what: &Value) -> Vec<Keep> {
    let names: Vec<&str> = match what {
        Value::String(s) => vec![s.as_str()],
        Value::Array(a) => a.iter().filter_map(Value::as_str).collect(),
        _ => vec!["idle"],
    };
    let mut keep = vec![];
    for n in names {
        let k = match n {
            "idle" => Keep::Display,
            "sleep" => Keep::System,
            _ => continue,
        };
        if !keep.contains(&k) {
            keep.push(k);
        }
    }
    keep
}

pub fn create_inhibitor(config: &Value) -> Box<dyn Module> {
    Box::new(Inhibitor {
        format: config
            .get("format")
            .and_then(Value::as_str)
            .unwrap_or("{status}")
            .to_string(),
        icons: Icons::from_config(config),
        keep: what_to_keep(config.get("what").unwrap_or(&Value::Null)),
    })
}

struct Inhibitor {
    format: String,
    icons: Icons,
    keep: Vec<Keep>,
}

/// `inhibitor`'s label.
pub fn render_inhibitor(format: &str, icons: &Icons, active: bool) -> Content {
    let status = if active { "activated" } else { "deactivated" };
    let args = Args::new()
        .arg("status", status)
        .arg("icon", icons.get(Some(0.0), Some(status), 100));
    let text = FormatString::new(format).render(&args);
    Content {
        visible: !text.is_empty(),
        text,
        markup: true,
        classes: vec![status.to_string()],
        ..Default::default()
    }
}

impl Module for Inhibitor {
    fn run(self: Box<Self>, mut ctx: Ctx) -> BoxFuture {
        Box::pin(async move {
            let mut held: Vec<Assertion> = vec![];
            loop {
                ctx.publish(render_inhibitor(
                    &self.format,
                    &self.icons,
                    !held.is_empty(),
                ));
                match ctx.commands.recv().await {
                    None => return,
                    Some(Command::Event { name, .. }) if name == "on-click" => {
                        if held.is_empty() {
                            held = self
                                .keep
                                .iter()
                                .filter_map(|k| Assertion::new(*k, "noren inhibitor"))
                                .collect();
                        } else {
                            held.clear();
                        }
                    }
                    Some(_) => {}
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
    fn idle_labels() {
        let cfg = IdleConfig::from_config(&json!({
            "format": "{icon} {timeleft}/{timeout}",
            "format-icons": {"activated": "A", "deactivated": "D"},
            "tooltip-format-activated": "on for {timeleft} min"
        }));
        let now = Instant::now();
        let off = render_idle(&cfg, &Shared::default(), 30.0, now);
        assert_eq!(off.text, "D 0/30");
        assert_eq!(off.classes, ["deactivated"]);
        assert_eq!(off.tooltip.unwrap().text, "D 0/30");
        let on = Shared {
            active: true,
            until: Some(now + Duration::from_secs(25 * 60 + 30)),
        };
        let c = render_idle(&cfg, &on, 30.0, now);
        assert_eq!(c.text, "A 25/30");
        assert_eq!(c.tooltip.unwrap().text, "on for 25 min");
        // Default format.
        let plain = IdleConfig::from_config(&json!({}));
        assert_eq!(render_idle(&plain, &on, 0.0, now).text, "activated");
    }

    #[test]
    fn inhibitor_what() {
        assert_eq!(what_to_keep(&json!("idle")), [Keep::Display]);
        assert_eq!(
            what_to_keep(&json!(["sleep", "idle", "handle-lid-switch", "idle"])),
            [Keep::System, Keep::Display]
        );
        let c = render_inhibitor("{status}", &Icons::from_config(&json!({})), true);
        assert_eq!(
            (c.text.as_str(), c.classes[0].as_str()),
            ("activated", "activated")
        );
    }

    #[test]
    fn assertions_toggle() {
        // A real assertion, released at once: harmless.
        set(true, None);
        assert!(global().tx.borrow().active);
        set(false, None);
        assert!(!global().tx.borrow().active);
    }
}
