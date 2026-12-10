//! `battery` (NORE-292), after waybar's `modules/battery.cpp`, fed by IOKit's power sources
//! and the `AppleSmartBattery` registry entry (`noren_macos::power`).
//!
//! [`read`] turns that data (JSON) into waybar's tuple: capacity, hours remaining (negative
//! while charging), status, power draw, cycles and health. It's pure and tested with recorded
//! data.
//!
//! Status mapping: charging → `Charging`; charged (or 100 % on AC) → `Full`; on AC but not
//! charging (optimized charging, a charge limit) → `Plugged`, like waybar's adapter check;
//! otherwise `Discharging`. `full-at-plugged` turns `Full` on AC into `Plugged`.
//! macOS extras: `{source}` (`AC`, `Battery`, `UPS`) and the `.low-power-mode` class.

use std::time::Duration;

use jiff::Timestamp;
use noren_format::{Args, FormatString};
use serde_json::Value;

use crate::label::{LabelConfig, LabelState, Render};
use crate::runtime::{BoxFuture, Command, Content, Ctx, Module, TooltipContent};
use crate::schedule::Ticker;
use crate::time::{local_zone, Moment};

pub fn create(config: &Value) -> Box<dyn Module> {
    Box::new(Battery(Config::from(config)))
}

/// What the power reader returns.
#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    pub sources: Vec<Value>,
    pub smart: Option<Value>,
    pub low_power: bool,
}

/// One reading, as waybar's `getInfos` returns it.
#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    pub capacity: u8,
    /// Hours left: positive to empty, negative to full, 0 unknown.
    pub hours: f32,
    /// `Charging`, `Discharging`, `Full`, `Plugged`.
    pub status: &'static str,
    /// Watts.
    pub power: f64,
    pub cycles: i64,
    /// Full-charge capacity against design capacity, percent.
    pub health: f64,
    pub source: &'static str,
    pub low_power: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Options {
    pub bat: Option<String>,
    pub full_at: Option<u32>,
    pub full_at_plugged: bool,
    pub design_capacity: bool,
    pub weighted_average: bool,
}

impl Options {
    fn from(c: &Value) -> Self {
        let flag = |k: &str| c.get(k).and_then(Value::as_bool).unwrap_or(false);
        Options {
            bat: c.get("bat").and_then(Value::as_str).map(str::to_owned),
            full_at: c.get("full-at").and_then(Value::as_u64).map(|v| v as u32),
            full_at_plugged: flag("full-at-plugged"),
            design_capacity: flag("design-capacity"),
            weighted_average: flag("weighted-average"),
        }
    }
}

fn num(v: &Value, k: &str) -> Option<f64> {
    v.get(k).and_then(Value::as_f64)
}

fn flag(v: &Value, k: &str) -> bool {
    match v.get(k) {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().unwrap_or(0.0) != 0.0,
        _ => false,
    }
}

/// waybar's `getInfos` over macOS power sources. `None` when there's no battery or UPS.
pub fn read(snap: &Snapshot, opts: &Options) -> Option<Reading> {
    let all: Vec<&Value> = snap
        .sources
        .iter()
        .filter(|s| {
            let ty = s.get("Type").and_then(Value::as_str).unwrap_or_default();
            (ty == "InternalBattery" || ty == "UPS")
                && s.get("Is Present") != Some(&Value::Bool(false))
        })
        .collect();
    let named: Vec<&Value> = match &opts.bat {
        Some(b) => all
            .iter()
            .copied()
            .filter(|s| s.get("Name").and_then(Value::as_str) == Some(b.as_str()))
            .collect(),
        None => vec![],
    };
    // `bat` names Linux devices (`BAT0`); a name macOS doesn't know means every battery.
    let bats = if named.is_empty() { all } else { named };
    if bats.is_empty() {
        return None;
    }
    let pct = |s: &Value| {
        let max = num(s, "Max Capacity").filter(|m| *m > 0.0).unwrap_or(100.0);
        num(s, "Current Capacity").unwrap_or(0.0) * 100.0 / max
    };
    let mut capacity = if opts.weighted_average {
        let (cur, max) = bats.iter().fold((0.0, 0.0), |(c, m), s| {
            (
                c + num(s, "Current Capacity").unwrap_or(0.0),
                m + num(s, "Max Capacity").unwrap_or(100.0),
            )
        });
        if max > 0.0 {
            cur * 100.0 / max
        } else {
            0.0
        }
    } else {
        bats.iter().map(|s| pct(s)).sum::<f64>() / bats.len() as f64
    };
    let data = snap.smart.as_ref().and_then(|s| s.get("BatteryData"));
    if opts.design_capacity {
        if let (Some(rem), Some(design)) = (
            data.and_then(|d| num(d, "RemainingCapacity")),
            data.and_then(|d| num(d, "DesignCapacity"))
                .filter(|d| *d > 0.0),
        ) {
            capacity = rem * 100.0 / design;
        }
    }
    if let Some(full) = opts.full_at.filter(|f| *f > 0 && *f < 100) {
        capacity = 100.0 * capacity / full as f64;
    }
    let cap = capacity.clamp(0.0, 100.0).round() as u8;

    let on_ac = bats
        .iter()
        .any(|s| s.get("Power Source State").and_then(Value::as_str) == Some("AC Power"));
    let charging = bats.iter().any(|s| flag(s, "Is Charging"));
    let charged = bats.iter().all(|s| flag(s, "Is Charged"));
    let mut status = if charging {
        "Charging"
    } else if charged || (on_ac && cap >= 100) {
        "Full"
    } else if on_ac {
        "Plugged"
    } else {
        "Discharging"
    };
    if cap == 100 && status == "Charging" {
        status = "Full";
    }
    if opts.full_at_plugged && status == "Full" && on_ac {
        status = "Plugged";
    }

    let minutes = |k: &str| {
        bats.iter()
            .filter_map(|s| num(s, k))
            .filter(|m| *m > 0.0)
            .reduce(f64::max)
    };
    let smart_minutes = |k: &str| {
        snap.smart
            .as_ref()
            .and_then(|s| num(s, k))
            .filter(|m| *m > 0.0 && *m < 65535.0)
    };
    let hours = match status {
        "Discharging" => minutes("Time to Empty")
            .or_else(|| smart_minutes("AvgTimeToEmpty"))
            .map_or(0.0, |m| m / 60.0),
        "Charging" => minutes("Time to Full Charge")
            .or_else(|| smart_minutes("AvgTimeToFull"))
            .map_or(0.0, |m| -m / 60.0),
        _ => 0.0,
    } as f32;

    let smart = snap.smart.as_ref();
    let power = smart
        .and_then(|s| {
            let v = num(s, "Voltage")?;
            let a = num(s, "InstantAmperage").or_else(|| num(s, "Amperage"))?;
            Some((v * a).abs() / 1e6)
        })
        .unwrap_or(0.0);
    let cycles = smart.and_then(|s| num(s, "CycleCount")).unwrap_or(0.0) as i64;
    let health = data
        .and_then(|d| {
            let full = num(d, "NominalChargeCapacity").or_else(|| num(d, "FullChargeCapacity"))?;
            let design = num(d, "DesignCapacity").filter(|d| *d > 0.0)?;
            Some(full * 100.0 / design)
        })
        .unwrap_or(0.0);
    let source = if bats
        .iter()
        .any(|s| s.get("Power Source State").and_then(Value::as_str) == Some("UPS Power"))
    {
        "UPS"
    } else if on_ac {
        "AC"
    } else {
        "Battery"
    };
    Some(Reading {
        capacity: cap,
        hours,
        status,
        power,
        cycles,
        health,
        source,
        low_power: snap.low_power || bats.iter().any(|s| flag(s, "LPM Active")),
    })
}

/// fmt's `{:.3}` on a float: three significant digits, no trailing zeros.
fn sig3(v: f64) -> String {
    if v == 0.0 || !v.is_finite() {
        return "0".into();
    }
    let digits = v.abs().log10().floor() as i32 + 1;
    let decimals = (3 - digits).max(0) as usize;
    let s = format!("{v:.decimals$}");
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        s
    }
}

struct Config {
    label: LabelConfig,
    opts: Options,
    raw: Value,
    format_time: FormatString,
    format_eta: FormatString,
    interval: Duration,
}

impl From<&Value> for Config {
    fn from(c: &Value) -> Self {
        let s = |k: &str| c.get(k).and_then(Value::as_str);
        if c.get("adapter").is_some() {
            tracing::debug!(
                "battery: `adapter` is a Linux sysfs name; macOS finds the charger itself"
            );
        }
        Config {
            label: LabelConfig::from_config(c, "{capacity}%", true),
            opts: Options::from(c),
            raw: c.clone(),
            format_time: FormatString::new(s("format-time").unwrap_or("{H} h {M} min")),
            format_eta: FormatString::new(s("format-eta").unwrap_or("{:%H:%M}")),
            interval: Ticker::interval_from(c, 60.0),
        }
    }
}

impl Config {
    fn time(&self, hours: f32) -> String {
        let h = hours.abs();
        let full = h as u32;
        let min = (60.0 * (h - full as f32)) as u32;
        if full == 0 && min == 0 {
            return String::new();
        }
        self.format_time.render(
            &Args::new()
                .arg("H", full)
                .arg("M", min)
                .arg("m", format!("{min:02}")),
        )
    }

    fn eta(&self, hours: f32, now: Timestamp) -> String {
        let h = hours.abs() as f64;
        if 60.0 * h < 1.0 {
            return String::new();
        }
        let at = now
            .checked_add(jiff::SignedDuration::from_secs((h * 3600.0) as i64))
            .unwrap_or(now);
        let m = Moment::new(at, &local_zone());
        self.format_eta.render(&Args::new().positional(m.arg()))
    }

    /// `tooltip-format-<status>-<state>`, `-<status>`, `-<state>`, then `tooltip-format`.
    fn tooltip_format(&self, status: &str, state: Option<&str>) -> String {
        let get = |k: String| self.raw.get(&k).and_then(Value::as_str).map(str::to_owned);
        state
            .and_then(|st| get(format!("tooltip-format-{status}-{st}")))
            .or_else(|| get(format!("tooltip-format-{status}")))
            .or_else(|| state.and_then(|st| get(format!("tooltip-format-{st}"))))
            .or_else(|| get("tooltip-format".into()))
            .unwrap_or_else(|| "{timeTo}".into())
    }
}

/// `events`: `on-<charging|discharging>-<state|capacity>`, plus `on-<status>` when the
/// direction flips.
#[derive(Default)]
struct Events {
    last: String,
}

impl Events {
    fn process(
        &mut self,
        cfg: &Value,
        status: &str,
        state: Option<&str>,
        capacity: u8,
    ) -> Vec<String> {
        let Some(events) = cfg.get("events").and_then(Value::as_object) else {
            return vec![];
        };
        if events.is_empty() {
            return vec![];
        }
        let status_name = if status == "discharging" {
            "on-discharging"
        } else {
            "on-charging"
        };
        let name = format!(
            "{status_name}-{}",
            state.map_or_else(|| capacity.to_string(), str::to_owned)
        );
        let mut run = vec![];
        if self.last != name {
            let cmd = |k: &str| {
                events
                    .get(k)
                    .and_then(Value::as_str)
                    .filter(|c| !c.is_empty())
            };
            run.extend(cmd(&name).map(str::to_owned));
            if !self.last.is_empty() && self.last.as_bytes().get(3) != name.as_bytes().get(3) {
                run.extend(cmd(status_name).map(str::to_owned));
            }
            self.last = name;
        }
        run
    }
}

fn render(cfg: &Config, st: &LabelState, r: Option<&Reading>, now: Timestamp) -> Content {
    let Some(r) = r else {
        // No battery (desktop Macs): hidden, as waybar does.
        return Content::default();
    };
    let status = r.status.to_lowercase().replace(' ', "-");
    let state = cfg.label.states.state(r.capacity as f64);
    let time = cfg.time(r.hours);
    let eta = cfg.eta(r.hours, now);
    let health = sig3(r.health);
    let alts = [
        state.map(|s| format!("{status}-{s}")),
        Some(status.clone()),
        state.map(str::to_owned),
    ];
    let icon = cfg.label.icons.get_any(
        Some(r.capacity as f64),
        alts.iter().flatten().map(String::as_str),
        100,
    );
    let time_to = if r.hours > 0.0 {
        format!("Empty in {time}")
    } else if r.hours < 0.0 {
        format!("Full in {time}")
    } else {
        r.status.to_string()
    };
    let args = Args::new()
        .arg("capacity", r.capacity)
        .arg("power", r.power)
        .arg("icon", icon)
        .arg("time", time.clone())
        .arg("eta", eta.clone())
        .arg("cycles", r.cycles)
        .arg("health", health.clone())
        .arg("source", r.source)
        .arg("timeTo", time_to);
    let tooltip = cfg
        .label
        .tooltip
        .then(|| FormatString::new(&cfg.tooltip_format(&status, state)).render(&args))
        .filter(|t| !t.is_empty());
    let mut classes = vec![];
    if r.low_power {
        classes.push("low-power-mode".to_string());
    }
    let mut content = st.render(
        &cfg.label,
        Render {
            args,
            status: Some(&status),
            state_value: Some(r.capacity as f64),
            classes,
            ..Default::default()
        },
    );
    content.tooltip = tooltip.map(|text| TooltipContent { text, markup: true });
    content.value = Some(r.capacity as f64 / 100.0);
    if let Some(s) = state {
        content.bar_classes.push(format!("battery-{s}"));
    }
    content
}

pub fn snapshot() -> Snapshot {
    Snapshot {
        sources: noren_macos::power::sources(),
        smart: noren_macos::power::smart_battery(),
        low_power: noren_macos::power::low_power_mode(),
    }
}

struct Battery(Config);

impl Module for Battery {
    fn run(self: Box<Self>, mut ctx: Ctx) -> BoxFuture {
        Box::pin(async move {
            let cfg = self.0;
            let mut st = LabelState::default();
            let mut events = Events::default();
            let mut ticker = Ticker::new(cfg.interval, false);
            let (tx, mut changes) = tokio::sync::mpsc::unbounded_channel();
            let _sub = noren_macos::power::on_change(move || {
                let _ = tx.send(());
            });
            loop {
                tokio::select! {
                    _ = ticker.tick() => {}
                    Some(()) = changes.recv() => {}
                    cmd = ctx.commands.recv() => match cmd {
                        None => return,
                        Some(Command::Event { name, .. }) => {
                            if !st.handle_event(&cfg.label, &name) {
                                continue;
                            }
                        }
                        Some(Command::Refresh) => {}
                        Some(_) => continue,
                    },
                }
                let snap = tokio::task::spawn_blocking(snapshot)
                    .await
                    .unwrap_or_default();
                let reading = read(&snap, &cfg.opts);
                if let Some(r) = &reading {
                    let status = r.status.to_lowercase().replace(' ', "-");
                    let state = cfg.label.states.state(r.capacity as f64);
                    for cmd in events.process(&cfg.raw, &status, state, r.capacity) {
                        crate::exec::spawn_detached(&cmd, &[]);
                    }
                }
                ctx.publish(render(&cfg, &st, reading.as_ref(), Timestamp::now()));
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Recorded on a MacBook Pro (M4), charging on AC (serial number removed).
    fn charging() -> Snapshot {
        Snapshot {
            sources: vec![json!({"Battery Provides Time Remaining":true,"Current":0,
                "Current Capacity":94,"DesignCycleCount":300,"Is Charging":true,
                "Is Finishing Charge":false,"Is Present":true,"LPM Active":false,
                "Max Capacity":100,"Name":"InternalBattery-0","Power Source ID":23134307,
                "Power Source State":"AC Power","Time to Empty":0,"Time to Full Charge":25,
                "Transport Type":"Internal","Type":"InternalBattery"})],
            smart: Some(
                json!({"Amperage":1380,"AvgTimeToEmpty":65535,"AvgTimeToFull":25,
                "BatteryData":{"DesignCapacity":6249,"FullChargeCapacity":5083,
                    "NominalChargeCapacity":5235,"RemainingCapacity":4751},
                "ChargerData":{"IsCharging":1,"NotChargingReason":0},"CycleCount":260,
                "ExternalConnected":true,"InstantAmperage":1380,"IsCharging":true,
                "Voltage":12944}),
            ),
            low_power: false,
        }
    }

    fn on_battery(pct: i64, minutes: i64) -> Snapshot {
        let mut s = charging();
        let src = s.sources[0].as_object_mut().unwrap();
        src.insert("Is Charging".into(), json!(false));
        src.insert("Power Source State".into(), json!("Battery Power"));
        src.insert("Current Capacity".into(), json!(pct));
        src.insert("Time to Empty".into(), json!(minutes));
        s
    }

    #[test]
    fn reads_recorded_data() {
        let r = read(&charging(), &Options::default()).unwrap();
        assert_eq!(r.capacity, 94);
        assert_eq!(r.status, "Charging");
        assert!((r.hours + 25.0 / 60.0).abs() < 1e-6);
        assert!((r.power - 17.86).abs() < 0.01);
        assert_eq!(r.cycles, 260);
        assert_eq!(sig3(r.health), "83.8");
        assert_eq!(r.source, "AC");
        let d = read(&on_battery(40, 150), &Options::default()).unwrap();
        assert_eq!(
            (d.status, d.hours, d.source),
            ("Discharging", 2.5, "Battery")
        );
        assert!(read(&Snapshot::default(), &Options::default()).is_none());
    }

    #[test]
    fn no_battery_hides() {
        // NORE-462: a Mac mini or Studio has no power source at all.
        assert_eq!(read(&Snapshot::default(), &Options::default()), None);
    }

    #[test]
    fn statuses() {
        let mut idle = charging();
        idle.sources[0]["Is Charging"] = json!(false);
        idle.sources[0]["Current Capacity"] = json!(80);
        assert_eq!(read(&idle, &Options::default()).unwrap().status, "Plugged");
        idle.sources[0]["Current Capacity"] = json!(100);
        assert_eq!(read(&idle, &Options::default()).unwrap().status, "Full");
        let plugged = Options {
            full_at_plugged: true,
            ..Default::default()
        };
        assert_eq!(read(&idle, &plugged).unwrap().status, "Plugged");
        let full_at = Options {
            full_at: Some(80),
            ..Default::default()
        };
        let mut c = charging();
        c.sources[0]["Current Capacity"] = json!(80);
        let r = read(&c, &full_at).unwrap();
        assert_eq!((r.capacity, r.status), (100, "Full"));
        let design = Options {
            design_capacity: true,
            ..Default::default()
        };
        assert_eq!(read(&charging(), &design).unwrap().capacity, 76);
        // Two sources (a UPS): plain average, or weighted by their max capacity.
        let mut two = on_battery(40, 0);
        two.sources.push(
            json!({"Type":"UPS","Name":"UPS","Current Capacity":20,"Max Capacity":50,
            "Power Source State":"UPS Power"}),
        );
        assert_eq!(read(&two, &Options::default()).unwrap().capacity, 40);
        let w = Options {
            weighted_average: true,
            ..Default::default()
        };
        assert_eq!(read(&two, &w).unwrap().capacity, 40);
        assert_eq!(read(&two, &w).unwrap().source, "UPS");
    }

    #[test]
    fn formats_like_waybar() {
        let cfg = Config::from(&json!({
            "states": {"warning": 25, "critical": 10},
            "format": "{icon} {capacity}%",
            "format-charging": "C {capacity}%",
            "format-discharging-critical": "!! {capacity}% {time}",
            "format-icons": ["a", "b", "c", "d", "e"],
            "tooltip-format": "{timeTo} ({health}%, {cycles})"
        }));
        let now: Timestamp = "2026-12-10T12:00:00Z".parse().unwrap();
        let st = LabelState::default();
        let r = read(&charging(), &cfg.opts).unwrap();
        let c = render(&cfg, &st, Some(&r), now);
        assert_eq!(c.text, "C 94%");
        assert_eq!(c.classes, ["charging"]);
        assert_eq!(c.tooltip.unwrap().text, "Full in 0 h 25 min (83.8%, 260)");
        let r = read(&on_battery(20, 95), &cfg.opts).unwrap();
        let c = render(&cfg, &st, Some(&r), now);
        assert_eq!(c.text, "b 20%", "20 / (100 / 5) picks the second icon");
        assert_eq!(c.classes, ["discharging", "warning"]);
        assert_eq!(c.bar_classes, ["battery-warning"]);
        assert_eq!(c.tooltip.unwrap().text, "Empty in 1 h 35 min (83.8%, 260)");
        let r = read(&on_battery(8, 30), &cfg.opts).unwrap();
        assert_eq!(render(&cfg, &st, Some(&r), now).text, "!! 8% 0 h 30 min");
        assert!(!render(&cfg, &st, None, now).visible);
        let mut lpm = on_battery(50, 0);
        lpm.low_power = true;
        let r = read(&lpm, &cfg.opts).unwrap();
        let c = render(&cfg, &st, Some(&r), now);
        assert!(c.classes.contains(&"low-power-mode".to_string()));
        assert_eq!(c.tooltip.unwrap().text, "Discharging (83.8%, 260)");
    }

    #[test]
    fn eta_and_events() {
        let cfg = Config::from(&json!({"format-eta": "{:%H:%M}", "format-time": "{H}:{m}"}));
        assert_eq!(cfg.time(1.5), "1:30");
        assert_eq!(cfg.time(0.0), "");
        let now: Timestamp = "2026-12-10T12:00:00Z".parse().unwrap();
        assert_eq!(cfg.eta(0.0, now), "");
        assert_eq!(cfg.eta(2.0, now).len(), 5);
        let ev = json!({"events": {"on-discharging-warning": "w", "on-charging": "c"}});
        let mut e = Events::default();
        assert_eq!(e.process(&ev, "discharging", Some("warning"), 20), ["w"]);
        assert!(e
            .process(&ev, "discharging", Some("warning"), 19)
            .is_empty());
        assert_eq!(e.process(&ev, "charging", None, 21), ["c"]);
        assert_eq!(sig3(100.0), "100");
        assert_eq!(sig3(9.876), "9.88");
    }
}
