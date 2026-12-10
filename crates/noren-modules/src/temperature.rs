//! `temperature` (NORE-315), after waybar's `modules/temperature.cpp`, reading
//! `noren_macos::sensors` (HID sensors on Apple Silicon, the SMC on Intel).
//!
//! macOS has no thermal zones or hwmon files, so the sensor is picked by name:
//! - noren's `sensor`: a name or glob (`"PMU tdie*"`), or a list of them, combined with
//!   `aggregate` (`max`, the default, `avg` or `min`). `noren sensors` lists the names.
//! - waybar's `thermal-zone: N`: the Nth name in `noren sensors`' (sorted) list.
//! - neither: the CPU, i.e. the hottest `PMU tdie*` die (what Stats and macmon call CPU), or on
//!   Intel the SMC's CPU keys.
//!
//! `hwmon-path`, `hwmon-path-abs`, `hwmon-name`, `hwmon-by-name` and `input-filename` have no
//! macOS equivalent and are ignored. Formats, `{icon}`, the thresholds and the `.warning` /
//! `.critical` classes follow waybar.

use std::time::Duration;

use noren_format::Args;
use serde_json::Value;

use crate::label::{Icons, LabelConfig, LabelState, Render};
use crate::runtime::{BoxFuture, Command, Content, Ctx, Module};
use crate::schedule::Ticker;

/// The CPU on Apple Silicon, then Intel's SMC CPU keys.
const DEFAULT_SENSORS: &[&[&str]] = &[
    &["PMU tdie*"],
    &["TC0P", "TC0D", "TC0E", "TC0F", "TCXC", "TC0H"],
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Aggregate {
    Max,
    Avg,
    Min,
}

/// Which readings to use.
#[derive(Debug, Clone, PartialEq)]
pub enum Pick {
    Globs(Vec<String>),
    Zone(usize),
    Default,
}

#[derive(Debug, Clone)]
pub struct Config {
    pub pick: Pick,
    pub aggregate: Aggregate,
    pub warning: Option<i64>,
    pub critical: Option<i64>,
    pub interval: Duration,
}

impl Config {
    pub fn from_config(c: &Value) -> Self {
        let globs: Vec<String> = match c.get("sensor") {
            Some(Value::String(s)) => vec![s.clone()],
            Some(Value::Array(a)) => a
                .iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect(),
            _ => vec![],
        };
        let pick = if !globs.is_empty() {
            Pick::Globs(globs)
        } else if let Some(z) = c.get("thermal-zone").and_then(Value::as_u64) {
            Pick::Zone(z as usize)
        } else {
            Pick::Default
        };
        let aggregate = match c.get("aggregate").and_then(Value::as_str) {
            Some("avg") | Some("average") => Aggregate::Avg,
            Some("min") => Aggregate::Min,
            _ => Aggregate::Max,
        };
        Config {
            pick,
            aggregate,
            warning: c.get("warning-threshold").and_then(Value::as_i64),
            critical: c.get("critical-threshold").and_then(Value::as_i64),
            interval: Ticker::interval_from(c, 10.0),
        }
    }
}

/// `*` and `?` globbing, case-sensitive like the sensor names.
pub fn glob(pattern: &str, name: &str) -> bool {
    fn go(p: &[char], n: &[char]) -> bool {
        match (p.first(), n.first()) {
            (None, None) => true,
            (Some('*'), _) => go(&p[1..], n) || (!n.is_empty() && go(p, &n[1..])),
            (Some('?'), Some(_)) => go(&p[1..], &n[1..]),
            (Some(a), Some(b)) if a == b => go(&p[1..], &n[1..]),
            _ => false,
        }
    }
    let p: Vec<char> = pattern.chars().collect();
    let n: Vec<char> = name.chars().collect();
    go(&p, &n)
}

/// The sensor names `thermal-zone` counts through: unique, sorted.
pub fn zone_names(readings: &[(String, f64)]) -> Vec<String> {
    let mut names: Vec<String> = readings.iter().map(|(n, _)| n.clone()).collect();
    names.sort();
    names.dedup();
    names
}

fn combine(values: &[f64], how: Aggregate) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    Some(match how {
        Aggregate::Max => values.iter().copied().fold(f64::MIN, f64::max),
        Aggregate::Min => values.iter().copied().fold(f64::MAX, f64::min),
        Aggregate::Avg => values.iter().sum::<f64>() / values.len() as f64,
    })
}

/// The temperature in °C the config picks from `readings` (name, °C).
pub fn select(readings: &[(String, f64)], cfg: &Config) -> Option<f64> {
    let matching = |globs: &[&str]| -> Vec<f64> {
        readings
            .iter()
            .filter(|(n, _)| globs.iter().any(|g| glob(g, n)))
            .map(|(_, c)| *c)
            .collect()
    };
    match &cfg.pick {
        Pick::Globs(g) => {
            let g: Vec<&str> = g.iter().map(String::as_str).collect();
            combine(&matching(&g), cfg.aggregate)
        }
        Pick::Zone(z) => {
            let name = zone_names(readings).into_iter().nth(*z)?;
            combine(&matching(&[name.as_str()]), cfg.aggregate)
        }
        Pick::Default => DEFAULT_SENSORS
            .iter()
            .find_map(|g| combine(&matching(g), Aggregate::Max)),
    }
}

/// waybar's `update()`.
pub fn render(
    label: &LabelConfig,
    st: &LabelState,
    cfg: &Config,
    icons: &Icons,
    celsius: f64,
) -> Content {
    let c = celsius.round() as i64;
    let f = (celsius * 1.8 + 32.0).round() as i64;
    let k = (celsius + 273.15).round() as i64;
    let critical = cfg.critical.is_some_and(|t| c >= t);
    let warning = !critical && cfg.warning.is_some_and(|t| c >= t);
    let status = if critical {
        Some("critical")
    } else if warning {
        Some("warning")
    } else {
        None
    };
    let max = cfg.critical.unwrap_or(0).max(0) as u32;
    let icon = icons.get(Some(c as f64), None, max);
    // waybar's default tooltip is `{temperatureC}°C`, not the label.
    st.render(
        label,
        Render {
            args: Args::new()
                .arg("temperatureC", c)
                .arg("temperatureF", f)
                .arg("temperatureK", k)
                .arg("icon", icon),
            status,
            default_tooltip: Some(format!("{c}°C")),
            ..Default::default()
        },
    )
}

pub fn create(config: &Value) -> Box<dyn Module> {
    Box::new(Temperature {
        label: LabelConfig::from_config(config, "{temperatureC}°C", false),
        cfg: Config::from_config(config),
        icons: Icons::from_config(config),
    })
}

struct Temperature {
    label: LabelConfig,
    cfg: Config,
    icons: Icons,
}

fn read() -> Vec<(String, f64)> {
    noren_macos::sensors::temperatures()
        .into_iter()
        .map(|r| (r.name, r.celsius))
        .collect()
}

impl Module for Temperature {
    fn run(self: Box<Self>, mut ctx: Ctx) -> BoxFuture {
        Box::pin(async move {
            let mut st = LabelState::default();
            let mut ticker = Ticker::new(self.cfg.interval, false);
            let mut last = None;
            loop {
                tokio::select! {
                    _ = ticker.tick() => {
                        let readings = tokio::task::spawn_blocking(read).await.unwrap_or_default();
                        last = select(&readings, &self.cfg);
                    }
                    cmd = ctx.commands.recv() => match cmd {
                        None => return,
                        Some(Command::Event { name, .. }) => if !st.handle_event(&self.label, &name) { continue },
                        Some(Command::Refresh) => {
                            let readings = tokio::task::spawn_blocking(read).await.unwrap_or_default();
                            last = select(&readings, &self.cfg);
                        }
                        Some(_) => continue,
                    },
                }
                ctx.publish(match last {
                    Some(c) => render(&self.label, &st, &self.cfg, &self.icons, c),
                    // No sensor: waybar would fail to open the file; hide instead.
                    None => Content::hidden(),
                });
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn readings() -> Vec<(String, f64)> {
        [
            ("PMU tdie1", 41.2),
            ("PMU tdie2", 48.6),
            ("PMU tdie10", 44.0),
            ("PMU2 tdie1", 60.0),
            ("NAND CH0 temp", 35.0),
            ("PMU tdev1", 30.0),
        ]
        .into_iter()
        .map(|(n, c)| (n.to_string(), c))
        .collect()
    }

    #[test]
    fn globs() {
        assert!(glob("PMU tdie*", "PMU tdie10"));
        assert!(!glob("PMU tdie*", "PMU2 tdie1"));
        assert!(glob("TC0?", "TC0P"));
        assert!(glob("*", ""));
        assert!(!glob("TC0?", "TC0PX"));
    }

    #[test]
    fn picks_sensors() {
        let r = readings();
        let pick = |c: Value| select(&r, &Config::from_config(&c));
        // Default: the hottest CPU die, not PMU2.
        assert_eq!(pick(json!({})), Some(48.6));
        assert_eq!(pick(json!({"sensor": "NAND*"})), Some(35.0));
        let avg = pick(json!({"sensor": ["PMU tdie1", "PMU tdie2"], "aggregate": "avg"})).unwrap();
        assert!((avg - 44.9).abs() < 1e-9);
        assert_eq!(
            pick(json!({"sensor": "PMU tdie*", "aggregate": "min"})),
            Some(41.2)
        );
        // thermal-zone counts through the sorted names: NAND, PMU tdev1, PMU tdie1, …
        assert_eq!(pick(json!({"thermal-zone": 0})), Some(35.0));
        assert_eq!(pick(json!({"thermal-zone": 2})), Some(41.2));
        assert_eq!(pick(json!({"thermal-zone": 99})), None);
        assert_eq!(pick(json!({"sensor": "GPU*"})), None);
        // Intel: no PMU dies, the SMC CPU keys.
        let intel = vec![("TC0P".to_string(), 52.0), ("TA0P".to_string(), 30.0)];
        assert_eq!(select(&intel, &Config::from_config(&json!({}))), Some(52.0));
    }

    #[test]
    fn formats_thresholds_and_icons() {
        let config = json!({
            "warning-threshold": 50,
            "critical-threshold": 80,
            "format": "{icon} {temperatureC}°C",
            "format-critical": "HOT {temperatureF}°F",
            "format-icons": ["a", "b", "c", "d"]
        });
        let label = LabelConfig::from_config(&config, "{temperatureC}°C", false);
        let cfg = Config::from_config(&config);
        let icons = Icons::from_config(&config);
        let st = LabelState::default();
        let cool = render(&label, &st, &cfg, &icons, 41.4);
        assert_eq!(cool.text, "c 41°C");
        assert!(cool.classes.is_empty());
        assert_eq!(cool.tooltip.unwrap().text, "41°C");
        let warm = render(&label, &st, &cfg, &icons, 55.0);
        assert_eq!(warm.classes, ["warning"]);
        let hot = render(&label, &st, &cfg, &icons, 85.0);
        assert_eq!(hot.text, "HOT 185°F");
        assert_eq!(hot.classes, ["critical"]);
        // Defaults: `{temperatureC}°C`, Kelvin rounds like waybar.
        let plain = json!({"format": "{temperatureK}K"});
        let label = LabelConfig::from_config(&plain, "{temperatureC}°C", false);
        let c = render(
            &label,
            &st,
            &Config::from_config(&plain),
            &Icons::from_config(&plain),
            20.0,
        );
        assert_eq!(c.text, "293K");
    }
}
