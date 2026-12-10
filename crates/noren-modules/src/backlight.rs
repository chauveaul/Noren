//! `backlight` and `backlight/slider` (NORE-321), after waybar's `modules/backlight.cpp` and
//! `backlight_slider.cpp`, on `noren_macos::brightness` (DisplayServices).
//!
//! - `device`: `builtin` (also `internal`, `eDP-1`, or any `eDP…` name) or a CoreGraphics
//!   display id; by default the built-in panel, else the first display DisplayServices drives.
//!   macOS has no sysfs names like `intel_backlight`, so those match nothing and hide the
//!   module. Keyboard backlights aren't covered.
//! - `{percent}`, `{percent_exp}` (waybar's `x^(1/2.718)` curve), `{icon}`, `{icon_exp}`,
//!   `states` and `format-<state>`.
//! - Without `on-scroll-*`, scrolling changes the brightness by `scroll-step` (1) percent,
//!   never below `min-brightness` (0) when going down, as waybar's `scroll_brightness`.
//! - Polled every `interval` (2 s; the slider's `interval` is in milliseconds, 1000, as in
//!   waybar), and re-read right after noren changes it.

use std::time::Duration;

use serde_json::Value;

use crate::label::{Icons, LabelConfig, LabelState, Render};
use crate::runtime::{BoxFuture, Command, Content, Ctx, Module};
use crate::schedule::Ticker;
use noren_format::Args;

/// A display DisplayServices can drive.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Device {
    pub id: u32,
    pub builtin: bool,
    /// Percent, 0…100.
    pub percent: f64,
}

/// The device `device` names, or the default (built-in first; `devices` is in that order).
pub fn pick(devices: &[Device], device: Option<&str>) -> Option<Device> {
    let Some(name) = device.map(str::trim).filter(|d| !d.is_empty()) else {
        return devices.first().copied();
    };
    let lower = name.to_ascii_lowercase();
    if matches!(lower.as_str(), "builtin" | "built-in" | "internal") || lower.starts_with("edp") {
        return devices.iter().find(|d| d.builtin).copied();
    }
    let id: u32 = name.parse().ok()?;
    devices.iter().find(|d| d.id == id).copied()
}

/// waybar's `{percent}` and `{percent_exp}`.
pub fn percents(percent: f64) -> (u8, u8) {
    let p = percent.clamp(0.0, 100.0);
    // waybar's literal 2.718 (not e), so the numbers match.
    #[allow(clippy::approx_constant)]
    let exp = ((p / 100.0).powf(1.0 / 2.718) * 100.0).round();
    (p.round() as u8, exp as u8)
}

/// The brightness after one scroll, as waybar's `scroll_brightness` in percent units: up adds
/// `step`, down subtracts it but stops at `min`, and doesn't move a value already at or below
/// `min`. `None` means leave it.
pub fn scrolled(current: f64, up: bool, step: f64, min: f64) -> Option<f64> {
    if !step.is_finite() || step <= 0.0 || !min.is_finite() {
        return None;
    }
    let step = step.min(100.0);
    let current = current.clamp(0.0, 100.0);
    if up {
        return Some((current + step).min(100.0));
    }
    let min = min.clamp(0.0, 100.0);
    (current > min).then(|| (current - step).max(min))
}

pub struct Config {
    pub label: LabelConfig,
    pub icons: Icons,
    pub device: Option<String>,
    pub interval: Duration,
    pub step: f64,
    pub min: f64,
    pub scroll_overridden: bool,
}

impl Config {
    pub fn from_config(c: &Value) -> Self {
        Config {
            label: LabelConfig::from_config(c, "{percent}%", false),
            icons: Icons::from_config(c),
            device: c.get("device").and_then(Value::as_str).map(str::to_owned),
            interval: Ticker::interval_from(c, 2.0),
            step: c.get("scroll-step").and_then(Value::as_f64).unwrap_or(1.0),
            min: c
                .get("min-brightness")
                .and_then(Value::as_f64)
                .unwrap_or(0.0),
            scroll_overridden: c.get("on-scroll-up").is_some() || c.get("on-scroll-down").is_some(),
        }
    }
}

/// waybar's `update()`.
pub fn render(cfg: &Config, st: &LabelState, d: &Device) -> Content {
    let (p, exp) = percents(d.percent);
    st.render(
        &cfg.label,
        Render {
            args: Args::new()
                .arg("percent", p as i64)
                .arg("percent_exp", exp as i64)
                .arg("icon", cfg.icons.get(Some(p as f64), None, 100))
                .arg("icon_exp", cfg.icons.get(Some(exp as f64), None, 100)),
            state_value: Some(p as f64),
            ..Default::default()
        },
    )
}

fn devices() -> Vec<Device> {
    noren_macos::brightness::panels()
        .into_iter()
        .map(|p| Device {
            id: p.id,
            builtin: p.builtin,
            percent: p.brightness as f64 * 100.0,
        })
        .collect()
}

async fn read(device: Option<String>) -> Option<Device> {
    tokio::task::spawn_blocking(move || pick(&devices(), device.as_deref()))
        .await
        .ok()
        .flatten()
}

async fn write(id: u32, percent: f64) {
    let _ = tokio::task::spawn_blocking(move || {
        noren_macos::brightness::set(id, (percent / 100.0) as f32)
    })
    .await;
}

pub fn create(config: &Value) -> Box<dyn Module> {
    Box::new(Backlight(Config::from_config(config)))
}

struct Backlight(Config);

impl Module for Backlight {
    fn run(self: Box<Self>, mut ctx: Ctx) -> BoxFuture {
        Box::pin(async move {
            let cfg = self.0;
            let mut st = LabelState::default();
            let mut ticker = Ticker::new(cfg.interval, false);
            let mut dev: Option<Device> = None;
            loop {
                tokio::select! {
                    _ = ticker.tick() => {
                        let now = read(cfg.device.clone()).await;
                        if now == dev { continue }
                        dev = now;
                    }
                    cmd = ctx.commands.recv() => match cmd {
                        None => return,
                        Some(Command::Event { name, .. }) => {
                            let up = matches!(name.as_str(), "on-scroll-up" | "on-scroll-right");
                            let down = matches!(name.as_str(), "on-scroll-down" | "on-scroll-left");
                            if (up || down) && !cfg.scroll_overridden {
                                if let Some(d) = dev {
                                    if let Some(v) = scrolled(d.percent, up, cfg.step, cfg.min) {
                                        write(d.id, v).await;
                                        dev = read(cfg.device.clone()).await;
                                    }
                                }
                            } else if !st.handle_event(&cfg.label, &name) {
                                continue;
                            }
                        }
                        Some(Command::SetValue(v)) => {
                            if let Some(d) = dev {
                                write(d.id, v * 100.0).await;
                                dev = read(cfg.device.clone()).await;
                            }
                        }
                        Some(Command::Refresh) => dev = read(cfg.device.clone()).await,
                        Some(_) => continue,
                    },
                }
                ctx.publish(match &dev {
                    Some(d) => render(&cfg, &st, d),
                    None => Content::hidden(),
                });
            }
        })
    }
}

/// `backlight/slider`: the brightness as a scale (`min`, `max`, `device`, `interval` in ms).
pub fn create_slider(config: &Value) -> Box<dyn Module> {
    let min = config.get("min").and_then(Value::as_f64).unwrap_or(0.0);
    let max = config.get("max").and_then(Value::as_f64).unwrap_or(100.0);
    let ms = config
        .get("interval")
        .and_then(Value::as_u64)
        .unwrap_or(1000)
        .max(50);
    Box::new(Slider {
        device: config
            .get("device")
            .and_then(Value::as_str)
            .map(str::to_owned),
        min,
        max: if max > min { max } else { min + 1.0 },
        interval: Duration::from_millis(ms),
    })
}

struct Slider {
    device: Option<String>,
    min: f64,
    max: f64,
    interval: Duration,
}

impl Slider {
    /// Brightness percent → slider position (0..=1).
    fn position(&self, percent: f64) -> f64 {
        ((percent - self.min) / (self.max - self.min)).clamp(0.0, 1.0)
    }

    /// Slider position → brightness percent.
    fn percent(&self, pos: f64) -> f64 {
        (self.min + pos * (self.max - self.min)).clamp(0.0, 100.0)
    }
}

impl Module for Slider {
    fn run(self: Box<Self>, mut ctx: Ctx) -> BoxFuture {
        Box::pin(async move {
            let mut ticker = Ticker::new(self.interval, false);
            let mut dev: Option<Device> = None;
            let mut first = true;
            loop {
                tokio::select! {
                    _ = ticker.tick() => {
                        let now = read(self.device.clone()).await;
                        if now == dev && !first { continue }
                        first = false;
                        dev = now;
                    }
                    cmd = ctx.commands.recv() => match cmd {
                        None => return,
                        Some(Command::SetValue(pos)) => {
                            if let Some(d) = dev {
                                write(d.id, self.percent(pos)).await;
                                dev = read(self.device.clone()).await;
                            }
                        }
                        Some(_) => continue,
                    },
                }
                ctx.publish(Content {
                    visible: dev.is_some(),
                    value: dev.map(|d| self.position(d.percent)),
                    ..Default::default()
                });
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn devs() -> Vec<Device> {
        vec![
            Device {
                id: 1,
                builtin: true,
                percent: 54.5,
            },
            Device {
                id: 7,
                builtin: false,
                percent: 80.0,
            },
        ]
    }

    #[test]
    fn picks_devices() {
        let d = devs();
        assert_eq!(pick(&d, None).map(|d| d.id), Some(1));
        assert_eq!(pick(&d, Some("eDP-1")).map(|d| d.id), Some(1));
        assert_eq!(pick(&d, Some("builtin")).map(|d| d.id), Some(1));
        assert_eq!(pick(&d, Some("7")).map(|d| d.id), Some(7));
        assert_eq!(pick(&d, Some("intel_backlight")), None);
        assert_eq!(pick(&[], None), None);
    }

    #[test]
    fn percents_and_scrolling() {
        assert_eq!(percents(54.5), (55, 80));
        assert_eq!(percents(0.0), (0, 0));
        assert_eq!(percents(100.0), (100, 100));
        assert_eq!(scrolled(50.0, true, 5.0, 0.0), Some(55.0));
        assert_eq!(scrolled(98.0, true, 5.0, 0.0), Some(100.0));
        assert_eq!(scrolled(12.0, false, 5.0, 10.0), Some(10.0));
        assert_eq!(
            scrolled(10.0, false, 5.0, 10.0),
            None,
            "at the floor: stays"
        );
        assert_eq!(scrolled(50.0, false, 0.0, 0.0), None);
    }

    #[test]
    fn renders_like_waybar() {
        let c = json!({
            "format": "{icon} {percent}% ({percent_exp})",
            "format-icons": ["dim", "mid", "bright"],
            "states": {"bright": 90},
            "format-bright": "max {percent}%"
        });
        let cfg = Config::from_config(&c);
        let st = LabelState::default();
        let mid = render(&cfg, &st, &devs()[0]);
        assert_eq!(mid.text, "mid 55% (80)");
        // waybar's states are "at least": 95 ≥ 90.
        let high = render(
            &cfg,
            &st,
            &Device {
                percent: 95.0,
                ..devs()[0]
            },
        );
        assert_eq!(high.text, "max 95%");
        assert_eq!(high.classes, ["bright"]);
        // Defaults: `{percent}%`, the tooltip is the label.
        let plain = Config::from_config(&json!({}));
        let c = render(&plain, &st, &devs()[1]);
        assert_eq!(c.text, "80%");
        assert_eq!(c.tooltip.unwrap().text, "80%");
    }
}
