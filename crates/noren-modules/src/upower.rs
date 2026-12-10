//! `upower` (NORE-331), after waybar's `modules/upower.cpp`: one power device's battery as
//! `box#upower > [image, label]`, from macOS's power sources (the Mac's battery or UPS) and
//! Bluetooth peripherals' batteries (`noren_macos::bluetooth`).
//!
//! - The device: `native-path` (the power source's name, `InternalBattery-0`, or a peripheral's
//!   Bluetooth address) or `model` (a peripheral's name); otherwise the Mac's battery, UPower's
//!   "display device". `hide-if-empty` (true) hides the module when there's none.
//! - `{percentage}` (`80%`), `{time}` (`2h 5min` to empty or full), `{temperature}` (`31C`,
//!   battery only), `{model}`, `{native-path}`; `format` (`{percentage}`) and `format-alt`
//!   (`{percentage} {time}`), toggled by a click when there's no `on-click`.
//! - `.charging` (also macOS holding the charge, UPower's "pending charge"), `.discharging`,
//!   `.full`, `.empty`, `.unknown-status`; peripherals report `discharging`.
//! - The icon is an SF Symbol battery at the level (with a bolt when charging), `icon-size` 20,
//!   `show-icon` true.
//! - The tooltip lists every device as text (GTK's icon rows can't be drawn): `{model}` then
//!   `tooltip-format`, which defaults to `{percentage}` here since there's no icon to show it.

use std::time::Duration;

use noren_format::{markup, Args, FormatString};
use serde_json::Value;

use crate::battery::{self, Options};
use crate::label::{LabelConfig, LabelState};
use crate::runtime::{BoxFuture, Command, Content, Ctx, Module, TooltipContent, Widget};
use crate::schedule::Ticker;

/// One power device.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Dev {
    pub native_path: String,
    pub model: String,
    pub percentage: f64,
    /// `charging`, `discharging`, `full`, `empty`, `unknown-status`.
    pub status: &'static str,
    /// Seconds to full (charging) or empty (discharging), 0 if unknown.
    pub seconds: u64,
    pub temperature: Option<f64>,
    /// The Mac's own battery (UPower's display device).
    pub system: bool,
}

/// The Mac's battery from a power snapshot.
pub fn system_device(snap: &battery::Snapshot) -> Option<Dev> {
    let r = battery::read(snap, &Options::default())?;
    let name = snap
        .sources
        .iter()
        .find_map(|s| s.get("Name").and_then(Value::as_str))
        .unwrap_or("InternalBattery-0")
        .to_string();
    let status = match r.status {
        "Charging" | "Plugged" => "charging",
        "Discharging" if r.capacity == 0 => "empty",
        "Discharging" => "discharging",
        "Full" => "full",
        _ => "unknown-status",
    };
    let temperature = snap
        .smart
        .as_ref()
        .and_then(|s| s.get("Temperature"))
        .and_then(Value::as_f64)
        .map(|t| t / 100.0);
    Some(Dev {
        native_path: name,
        model: String::new(),
        percentage: r.capacity as f64,
        status,
        seconds: (r.hours.abs() as f64 * 3600.0) as u64,
        temperature,
        system: true,
    })
}

/// Bluetooth peripherals with a battery.
pub fn peripherals(bt: &noren_macos::bluetooth::Snapshot) -> Vec<Dev> {
    bt.devices
        .iter()
        .filter(|d| d.connected)
        .filter_map(|d| {
            Some(Dev {
                native_path: d.address.clone(),
                model: d.alias.clone(),
                percentage: d.battery? as f64,
                status: "discharging",
                ..Default::default()
            })
        })
        .collect()
}

/// The device the config names, or the system battery.
pub fn pick<'a>(
    devs: &'a [Dev],
    native_path: Option<&str>,
    model: Option<&str>,
) -> Option<&'a Dev> {
    if let Some(p) = native_path.filter(|p| !p.is_empty()) {
        return devs.iter().find(|d| d.native_path.eq_ignore_ascii_case(p));
    }
    if let Some(m) = model.filter(|m| !m.is_empty()) {
        return devs.iter().find(|d| d.model == m);
    }
    devs.iter().find(|d| d.system)
}

/// waybar's `secondsToString`.
pub fn duration(secs: u64) -> String {
    let (d, h, m) = (secs / 86_400, secs % 86_400 / 3600, secs % 3600 / 60);
    if d > 0 {
        format!("{d}d {h}h {m}min")
    } else if h > 0 {
        format!("{h}h {m}min")
    } else if m > 0 {
        format!("{m}min")
    } else {
        String::new()
    }
}

/// `{:-.2g}`: two significant digits.
fn two_digits(v: f64) -> String {
    if v == 0.0 {
        return "0".into();
    }
    let mag = v.abs().log10().floor() as i32;
    if !(-4..2).contains(&mag) {
        return format!("{:.1e}", v).replace("e", "e+").replace("e+-", "e-");
    }
    let decimals = (1 - mag).max(0) as usize;
    let s = format!("{:.*}", decimals, v);
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        s
    }
}

/// waybar's `getText`.
pub fn text(d: &Dev, format: &str) -> String {
    let args = Args::new()
        .arg("percentage", format!("{}%", d.percentage.round() as i64))
        .arg(
            "time",
            match d.status {
                "charging" | "discharging" => duration(d.seconds),
                _ => String::new(),
            },
        )
        .arg(
            "temperature",
            format!("{}C", two_digits(d.temperature.unwrap_or(0.0))),
        )
        .arg("model", markup::escape(&d.model.replace('\n', " ")))
        .arg("native-path", markup::escape(&d.native_path));
    FormatString::new(format).render(&args)
}

/// An SF Symbol for the level: `battery.100`, `battery.75`, …, with `.bolt` while charging.
pub fn icon(d: &Dev) -> String {
    let level = match d.percentage {
        p if p >= 88.0 => "100",
        p if p >= 63.0 => "75",
        p if p >= 38.0 => "50",
        p if p >= 13.0 => "25",
        _ => "0",
    };
    let bolt = if d.status == "charging" { ".bolt" } else { "" };
    if bolt.is_empty() {
        format!("sf:battery.{level}")
    } else {
        // Only `battery.100.bolt` exists for every level in SF Symbols.
        "sf:battery.100.bolt".to_string()
    }
}

pub struct Config {
    pub label: LabelConfig,
    pub native_path: Option<String>,
    pub model: Option<String>,
    pub format: String,
    pub format_alt: String,
    pub tooltip_format: String,
    pub hide_if_empty: bool,
    pub show_icon: bool,
    pub icon_size: f32,
    pub click_toggles: bool,
    pub interval: Duration,
}

impl Config {
    pub fn from_config(c: &Value) -> Self {
        let s = |k: &str| c.get(k).and_then(Value::as_str).map(str::to_owned);
        let b = |k: &str, d: bool| c.get(k).and_then(Value::as_bool).unwrap_or(d);
        Config {
            label: LabelConfig::from_config(c, "{percentage}", false),
            native_path: s("native-path"),
            model: s("model"),
            format: s("format").unwrap_or_else(|| "{percentage}".into()),
            format_alt: s("format-alt").unwrap_or_else(|| "{percentage} {time}".into()),
            tooltip_format: s("tooltip-format").unwrap_or_else(|| "{percentage}".into()),
            hide_if_empty: b("hide-if-empty", true),
            show_icon: b("show-icon", true),
            icon_size: c.get("icon-size").and_then(Value::as_f64).unwrap_or(20.0) as f32,
            click_toggles: c.get("on-click").is_none(),
            interval: Ticker::interval_from(c, 5.0),
        }
    }
}

/// waybar's `update()` and tooltip.
pub fn render(cfg: &Config, alt: bool, devs: &[Dev]) -> Content {
    let Some(d) = pick(devs, cfg.native_path.as_deref(), cfg.model.as_deref()) else {
        return if cfg.hide_if_empty {
            Content::hidden()
        } else {
            Content {
                visible: true,
                classes: vec!["unknown-status".into()],
                children: vec![
                    Widget::image("sf:battery.0", cfg.icon_size).hidden(!cfg.show_icon),
                    Widget::label(String::new(), true),
                ],
                ..Default::default()
            }
        };
    };
    let label = text(d, if alt { &cfg.format_alt } else { &cfg.format });
    let tooltip = cfg.label.tooltip.then(|| {
        let lines: Vec<String> = devs
            .iter()
            .map(|x| {
                let name = if x.model.is_empty() {
                    "Battery".to_string()
                } else {
                    markup::escape(&x.model)
                };
                let t = text(x, &cfg.tooltip_format);
                if t.is_empty() {
                    name
                } else {
                    format!("{name}  {t}")
                }
            })
            .collect();
        TooltipContent {
            text: lines.join("\n"),
            markup: true,
        }
    });
    Content {
        visible: true,
        tooltip: tooltip.filter(|t| !t.text.is_empty()),
        classes: vec![d.status.to_string()],
        children: vec![
            Widget::image(icon(d), cfg.icon_size).hidden(!cfg.show_icon),
            Widget::label(label, true),
        ],
        ..Default::default()
    }
}

fn read_power() -> battery::Snapshot {
    battery::snapshot()
}

pub fn create(config: &Value) -> Box<dyn Module> {
    Box::new(UPower(Config::from_config(config)))
}

struct UPower(Config);

impl Module for UPower {
    fn run(self: Box<Self>, mut ctx: Ctx) -> BoxFuture {
        Box::pin(async move {
            let cfg = self.0;
            let mut st = LabelState::default();
            let bt = crate::bluetooth::provider(cfg.interval);
            let mut bt_rx = bt.rx.clone();
            let mut ticker = Ticker::new(cfg.interval, false);
            let mut power = battery::Snapshot::default();
            loop {
                let mut devs: Vec<Dev> = system_device(&power).into_iter().collect();
                devs.extend(peripherals(&bt_rx.borrow_and_update()));
                ctx.publish(render(&cfg, st.alt, &devs));
                tokio::select! {
                    _ = ticker.tick() => {
                        power = tokio::task::spawn_blocking(read_power).await.unwrap_or_default();
                    }
                    r = bt_rx.changed() => if r.is_err() { return },
                    cmd = ctx.commands.recv() => match cmd {
                        None => return,
                        Some(Command::Event { name, .. }) => {
                            if name == "on-click" && cfg.click_toggles {
                                st.alt = !st.alt;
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

    fn devs() -> Vec<Dev> {
        vec![
            Dev {
                native_path: "InternalBattery-0".into(),
                percentage: 76.4,
                status: "discharging",
                seconds: 2 * 3600 + 5 * 60,
                temperature: Some(31.37),
                system: true,
                ..Default::default()
            },
            Dev {
                native_path: "aa:bb:cc:00:00:01".into(),
                model: "Magic Mouse".into(),
                percentage: 40.0,
                status: "discharging",
                ..Default::default()
            },
        ]
    }

    #[test]
    fn texts_and_durations() {
        let d = &devs()[0];
        assert_eq!(
            text(d, "{percentage} {time} {temperature} {native-path}"),
            "76% 2h 5min 31C InternalBattery-0"
        );
        assert_eq!(duration(90_061), "1d 1h 1min");
        assert_eq!(duration(59), "");
        assert_eq!(two_digits(9.87), "9.9");
        assert_eq!(two_digits(31.37), "31");
        let full = Dev {
            status: "full",
            ..d.clone()
        };
        assert_eq!(text(&full, "{time}"), "", "no time when full");
    }

    #[test]
    fn picks_devices_and_renders() {
        let all = devs();
        assert!(pick(&all, None, None).unwrap().system);
        assert_eq!(
            pick(&all, None, Some("Magic Mouse")).unwrap().percentage,
            40.0
        );
        assert_eq!(
            pick(&all, Some("AA:BB:CC:00:00:01"), None).unwrap().model,
            "Magic Mouse"
        );
        let cfg = Config::from_config(&json!({}));
        let c = render(&cfg, false, &all);
        assert_eq!(c.children[1].text, "76%");
        assert_eq!(c.children[0].image.as_deref(), Some("sf:battery.75"));
        assert_eq!(c.classes, ["discharging"]);
        assert_eq!(c.tooltip.unwrap().text, "Battery  76%\nMagic Mouse  40%");
        let alt = render(&cfg, true, &all);
        assert_eq!(alt.children[1].text, "76% 2h 5min");
        // A desktop Mac without peripherals: hidden by default.
        assert!(!render(&cfg, false, &[]).visible);
        let keep = Config::from_config(&json!({"hide-if-empty": false, "show-icon": false}));
        let c = render(&keep, false, &[]);
        assert!(c.visible && c.children[0].hidden);
    }
}
