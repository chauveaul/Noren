//! `cpu`, `memory`, `load` and `disk` (NORE-307), after waybar's modules of the same names,
//! reading Mach, sysctl and `statfs` through `noren_macos::system`.
//!
//! - cpu: per-core usage from tick deltas, sampled by one shared provider per interval.
//!   `{avg_frequency}`/`{min_frequency}`/`{max_frequency}` (GHz) come from IOReport on Apple
//!   Silicon (0 elsewhere). noren adds `{usage_p}` / `{usage_e}` (performance and efficiency
//!   cores).
//! - memory: "used" is Activity Monitor's Memory Used (app + wired + compressed). noren adds
//!   the `.pressure-normal`, `.pressure-warn` and `.pressure-critical` classes.
//! - load: `getloadavg`.
//! - disk: `statfs`; noren's `"purgeable": true` counts purgeable APFS space as free.

use std::time::Duration;

use noren_format::{Args, FormatString, Pow};
use serde_json::Value;

use crate::label::{LabelConfig, LabelState, Render};
use crate::runtime::{BoxFuture, Command, Content, Ctx, Module, TooltipContent};
use crate::schedule::{subscribe, Subscription, Ticker};

/// Per-core usage in percent, total first, and waybar's default tooltip.
pub fn usage(prev: &[[u64; 4]], cur: &[[u64; 4]]) -> (Vec<u16>, String) {
    let total = |t: &[[u64; 4]]| {
        t.iter().fold([0u64; 4], |mut acc, c| {
            for i in 0..4 {
                acc[i] += c[i];
            }
            acc
        })
    };
    let pct = |p: &[u64; 4], c: &[u64; 4]| -> u16 {
        let idle = c[2].saturating_sub(p[2]) as f64;
        let all = c.iter().sum::<u64>().saturating_sub(p.iter().sum::<u64>()) as f64;
        if all > 0.0 {
            (100.0 * (1.0 - idle / all)) as u16
        } else {
            0
        }
    };
    if prev.len() != cur.len() || prev.is_empty() {
        return (vec![0], "(pending)".into());
    }
    let mut out = vec![pct(&total(prev), &total(cur))];
    let mut tooltip = format!("Total: {}%", out[0]);
    for (i, (p, c)) in prev.iter().zip(cur).enumerate() {
        let u = pct(p, c);
        tooltip += &format!("\nCore{i}: {u}%");
        out.push(u);
    }
    (out, tooltip)
}

/// One shared CPU sample.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CpuSample {
    /// Total first, then each core.
    pub usage: Vec<u16>,
    pub tooltip: String,
    /// MHz per core (E cores first); empty when unknown.
    pub freqs: Vec<f64>,
    /// `(performance, efficiency)` core counts.
    pub levels: Option<(usize, usize)>,
}

impl CpuSample {
    /// Average usage of a range of cores.
    fn cluster(&self, range: std::ops::Range<usize>) -> u16 {
        let cores: Vec<u16> = self
            .usage
            .iter()
            .skip(1 + range.start)
            .take(range.len())
            .copied()
            .collect();
        if cores.is_empty() {
            0
        } else {
            (cores.iter().map(|u| *u as u32).sum::<u32>() / cores.len() as u32) as u16
        }
    }

    /// `(efficiency, performance)` usage.
    pub fn clusters(&self) -> (u16, u16) {
        match self.levels {
            Some((p, e)) => (self.cluster(0..e), self.cluster(e..e + p)),
            None => (0, self.usage.first().copied().unwrap_or(0)),
        }
    }

    /// waybar's `getCpuFrequency`: (max, min, avg) in GHz, rounded up to 2 decimals.
    pub fn frequency(&self) -> (f64, f64, f64) {
        if self.freqs.is_empty() {
            return (0.0, 0.0, 0.0);
        }
        let max = self.freqs.iter().copied().fold(f64::MIN, f64::max);
        let min = self.freqs.iter().copied().fold(f64::MAX, f64::min);
        let avg = self.freqs.iter().sum::<f64>() / self.freqs.len() as f64;
        let ghz = |mhz: f64| (mhz / 10.0).ceil() / 100.0;
        (ghz(max), ghz(min), ghz(avg))
    }
}

fn cpu_sampler(interval: Duration) -> Subscription<CpuSample> {
    let key = format!("cpu|{}", interval.as_millis());
    subscribe(&key, CpuSample::default(), move |tx| async move {
        let read = || {
            (
                noren_macos::system::cpu_ticks(),
                noren_macos::system::core_frequencies(),
            )
        };
        let (mut prev, _) = tokio::task::spawn_blocking(read).await.unwrap_or_default();
        // waybar waits 100 ms on its first sample so the first value isn't empty.
        tokio::time::sleep(Duration::from_millis(100)).await;
        let levels = noren_macos::system::core_levels();
        let mut ticker = Ticker::new(interval, false);
        loop {
            let (cur, freqs) = tokio::task::spawn_blocking(read).await.unwrap_or_default();
            let (usage, tooltip) = usage(&prev, &cur);
            prev = cur;
            let _ = tx.send(CpuSample {
                usage,
                tooltip,
                freqs: freqs.into_iter().map(|(_, f)| f).collect(),
                levels,
            });
            ticker.tick().await;
        }
    })
}

/// waybar's `resolveTooltipFormat`: `tooltip-format-<state>`, `tooltip-format`, then the
/// module's default.
fn tooltip(
    cfg: &LabelConfig,
    state: Option<&str>,
    args: &Args,
    default: String,
) -> Option<TooltipContent> {
    if !cfg.tooltip {
        return None;
    }
    let text = match cfg.tooltip_format(state) {
        Some(f) => f.render(args),
        None => default,
    };
    (!text.is_empty()).then_some(TooltipContent { text, markup: true })
}

/// Renders a label module the way waybar's system modules do: `format-<state>`, icons by
/// state, the tooltip resolved by state.
fn render(
    cfg: &LabelConfig,
    st: &LabelState,
    args: Args,
    value: f64,
    default_tooltip: String,
) -> Content {
    let state = cfg.states.state(value);
    let tip = tooltip(cfg, state, &args, default_tooltip);
    let mut c = st.render(
        cfg,
        Render {
            args,
            state_value: Some(value),
            ..Default::default()
        },
    );
    c.tooltip = tip;
    c
}

/// Runs a label module: re-render on `changed` or a command.
macro_rules! label_loop {
    ($ctx:ident, $st:ident, $cfg:expr, $wait:expr, $publish:expr) => {
        loop {
            $ctx.publish($publish);
            tokio::select! {
                r = $wait => if r.is_err() { return },
                cmd = $ctx.commands.recv() => match cmd {
                    None => return,
                    Some(Command::Event { name, .. }) => { $st.handle_event($cfg, &name); }
                    Some(_) => {}
                },
            }
        }
    };
}

// ---------- cpu ----------

pub fn create_cpu(config: &Value) -> Box<dyn Module> {
    Box::new(Cpu {
        label: LabelConfig::from_config(config, "{usage}%", false),
        interval: Ticker::interval_from(config, 10.0),
    })
}

struct Cpu {
    label: LabelConfig,
    interval: Duration,
}

fn cpu_content(cfg: &LabelConfig, st: &LabelState, s: &CpuSample, load: [f64; 3]) -> Content {
    let total = s.usage.first().copied().unwrap_or(0);
    let state = cfg.states.state(total as f64);
    let icon = |u: u16| cfg.icons.get_any(Some(u as f64), state.into_iter(), 100);
    let (max, min, avg) = s.frequency();
    let (e, p) = s.clusters();
    let names: Vec<(String, String)> = (0..s.usage.len().saturating_sub(1))
        .map(|i| (format!("usage{i}"), format!("icon{i}")))
        .collect();
    let mut args = Args::new()
        .arg("load", load[0])
        .arg("load1", load[0])
        .arg("load5", load[1])
        .arg("load15", load[2])
        .arg("usage", total)
        .arg("icon", icon(total))
        .arg("max_frequency", max)
        .arg("min_frequency", min)
        .arg("avg_frequency", avg)
        .arg("usage_p", p)
        .arg("usage_e", e);
    let mut all = String::new();
    for (i, (u, ic)) in names.iter().enumerate() {
        let core = s.usage[i + 1];
        let core_icon = icon(core);
        all += &core_icon;
        args.push(u, core);
        args.push(ic, core_icon);
    }
    args.push("icons", all);
    render(cfg, st, args, total as f64, s.tooltip.clone())
}

impl Module for Cpu {
    fn run(self: Box<Self>, mut ctx: Ctx) -> BoxFuture {
        Box::pin(async move {
            let cfg = self.label;
            let mut st = LabelState::default();
            let sub = cpu_sampler(self.interval);
            let mut rx = sub.rx.clone();
            label_loop!(ctx, st, &cfg, rx.changed(), {
                let s = rx.borrow_and_update().clone();
                cpu_content(&cfg, &st, &s, noren_macos::system::load())
            });
        })
    }
}

// ---------- cpu_graph ----------

/// `cpu_graph` (waybar's CpuGraph): total usage over time, from the same sampler as `cpu`
/// (default every 5 s), with `.cpu-moderate` (> 30 %), `.cpu-high` (> 70 %) and
/// `.cpu-intensive` (> 90 %). Options in [`crate::graph`].
pub fn create_cpu_graph(config: &Value) -> Box<dyn Module> {
    Box::new(CpuGraph {
        graph: crate::graph::GraphConfig::from_config(config),
        interval: Ticker::interval_from(config, 5.0),
        tooltip: config
            .get("tooltip")
            .and_then(Value::as_bool)
            .unwrap_or(true),
    })
}

struct CpuGraph {
    graph: crate::graph::GraphConfig,
    interval: Duration,
    tooltip: bool,
}

/// waybar's load classes for a total usage.
pub fn cpu_graph_class(total: u16) -> Option<&'static str> {
    match total {
        t if t > 90 => Some("cpu-intensive"),
        t if t > 70 => Some("cpu-high"),
        t if t > 30 => Some("cpu-moderate"),
        _ => None,
    }
}

impl Module for CpuGraph {
    fn run(self: Box<Self>, mut ctx: Ctx) -> BoxFuture {
        Box::pin(async move {
            let history = crate::graph::History::default();
            let sub = cpu_sampler(self.interval);
            let mut rx = sub.rx.clone();
            loop {
                tokio::select! {
                    changed = rx.changed() => {
                        if changed.is_err() {
                            return;
                        }
                        let s = rx.borrow_and_update().clone();
                        if s.usage.is_empty() {
                            continue;
                        }
                        let total = s.usage[0];
                        history.push(total as f64, self.graph.datapoints);
                        ctx.publish(Content {
                            visible: true,
                            classes: cpu_graph_class(total).map(str::to_string).into_iter().collect(),
                            tooltip: self.tooltip.then(|| TooltipContent {
                                text: s.tooltip.clone(),
                                markup: false,
                            }),
                            children: vec![crate::graph::widget(&history.values(), &self.graph)],
                            ..Default::default()
                        });
                    }
                    c = ctx.commands.recv() => if c.is_none() { return },
                }
            }
        })
    }
}

// ---------- memory ----------

/// waybar's units, as a divisor of bytes.
fn memory_divisor(unit: &str) -> Option<f64> {
    Some(match unit {
        "B" => 1.0,
        "kB" => 1e3,
        "kiB" => 1024.0,
        "MB" => 1e6,
        "MiB" => 1024.0 * 1024.0,
        "GB" => 1e9,
        "GiB" => 1024.0 * 1024.0 * 1024.0,
        "TB" => 1e12,
        "TiB" => 1024f64.powi(4),
        _ => return None,
    })
}

pub fn create_memory(config: &Value) -> Box<dyn Module> {
    let unit = config
        .get("unit")
        .and_then(Value::as_str)
        .filter(|u| memory_divisor(u).is_some())
        .unwrap_or("GiB")
        .to_string();
    Box::new(MemoryModule {
        label: LabelConfig::from_config(config, "{}%", false),
        unit,
        interval: Ticker::interval_from(config, 30.0),
    })
}

struct MemoryModule {
    label: LabelConfig,
    unit: String,
    interval: Duration,
}

fn memory_content(
    cfg: &LabelConfig,
    st: &LabelState,
    unit: &str,
    m: &noren_macos::system::Memory,
) -> Content {
    if m.total == 0 {
        return Content::default();
    }
    let div = memory_divisor(unit).unwrap_or(1.0);
    let r2 = |b: u64| (b as f64 / div * 100.0).round() / 100.0;
    let pct = (100 * m.used / m.total) as i64;
    let swap_pct = (100 * m.swap_used).checked_div(m.swap_total).unwrap_or(0) as i64;
    let state = cfg.states.state(pct as f64);
    let used = r2(m.used);
    let args = Args::new()
        .positional(pct)
        .arg(
            "icon",
            cfg.icons.get_any(Some(pct as f64), state.into_iter(), 100),
        )
        .arg("total", r2(m.total))
        .arg("swapTotal", r2(m.swap_total))
        .arg("percentage", pct)
        .arg("swapState", if m.swap_total == 0 { "Off" } else { "On" })
        .arg("swapPercentage", swap_pct)
        .arg("used", used)
        .arg("swapUsed", r2(m.swap_used))
        .arg("avail", r2(m.total - m.used))
        .arg("swapAvail", r2(m.swap_total.saturating_sub(m.swap_used)));
    let mut c = render(cfg, st, args, pct as f64, format!("{used:.1}{unit} used"));
    c.classes.push(
        match m.pressure {
            4 => "pressure-critical",
            2 => "pressure-warn",
            _ => "pressure-normal",
        }
        .into(),
    );
    c
}

impl Module for MemoryModule {
    fn run(self: Box<Self>, mut ctx: Ctx) -> BoxFuture {
        Box::pin(async move {
            let cfg = self.label;
            let mut st = LabelState::default();
            let mut ticker = Ticker::new(self.interval, false);
            loop {
                tokio::select! {
                    _ = ticker.tick() => {}
                    cmd = ctx.commands.recv() => match cmd {
                        None => return,
                        Some(Command::Event { name, .. }) => if !st.handle_event(&cfg, &name) { continue },
                        Some(Command::Refresh) => {}
                        Some(_) => continue,
                    },
                }
                let m = tokio::task::spawn_blocking(noren_macos::system::memory)
                    .await
                    .ok()
                    .flatten()
                    .unwrap_or_default();
                ctx.publish(memory_content(&cfg, &st, &self.unit, &m));
            }
        })
    }
}

// ---------- load ----------

pub fn create_load(config: &Value) -> Box<dyn Module> {
    Box::new(Load {
        label: LabelConfig::from_config(config, "{load1}", false),
        interval: Ticker::interval_from(config, 10.0),
    })
}

struct Load {
    label: LabelConfig,
    interval: Duration,
}

fn load_content(cfg: &LabelConfig, st: &LabelState, l: [f64; 3]) -> Content {
    // waybar passes the float load to getState(uint8_t): truncated.
    let value = (l[0].clamp(0.0, 255.0) as u8) as f64;
    let state = cfg.states.state(value);
    let icon = |v: f64| cfg.icons.get_any(Some(v), state.into_iter(), 100);
    let args = Args::new()
        .arg("load1", l[0])
        .arg("load5", l[1])
        .arg("load15", l[2])
        .arg("icon1", icon(l[0]))
        .arg("icon5", icon(l[1]))
        .arg("icon15", icon(l[2]));
    let default = format!("Load 1: {}\nLoad 5: {}\nLoad 15: {}", l[0], l[1], l[2]);
    render(cfg, st, args, value, default)
}

impl Module for Load {
    fn run(self: Box<Self>, mut ctx: Ctx) -> BoxFuture {
        Box::pin(async move {
            let cfg = self.label;
            let mut st = LabelState::default();
            let mut ticker = Ticker::new(self.interval, false);
            label_loop!(
                ctx,
                st,
                &cfg,
                async {
                    ticker.tick().await;
                    Ok::<(), ()>(())
                },
                load_content(&cfg, &st, noren_macos::system::load())
            );
        })
    }
}

// ---------- disk ----------

pub fn create_disk(config: &Value) -> Box<dyn Module> {
    Box::new(DiskModule(DiskConfig::from(config)))
}

struct DiskConfig {
    label: LabelConfig,
    raw: Value,
    paths: Vec<String>,
    header: String,
    separator: String,
    unit: String,
    purgeable: bool,
    interval: Duration,
}

impl From<&Value> for DiskConfig {
    fn from(c: &Value) -> Self {
        let s = |k: &str| c.get(k).and_then(Value::as_str).map(str::to_owned);
        let paths = match c.get("paths").and_then(Value::as_array) {
            Some(list) => list
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect(),
            None => vec![s("path").unwrap_or_else(|| "/".into())],
        };
        DiskConfig {
            label: LabelConfig::from_config(c, "{}%", false),
            raw: c.clone(),
            paths,
            header: s("header").unwrap_or_default(),
            separator: s("separator").unwrap_or_else(|| " ".into()),
            unit: s("unit").unwrap_or_default(),
            purgeable: c.get("purgeable").and_then(Value::as_bool).unwrap_or(false),
            interval: Ticker::interval_from(c, 30.0),
        }
    }
}

fn disk_divisor(unit: &str) -> f64 {
    match unit {
        "kB" => 1e3,
        "kiB" => 1024.0,
        "MB" => 1e6,
        "MiB" => 1024f64.powi(2),
        "GB" => 1e9,
        "GiB" => 1024f64.powi(3),
        "TB" => 1e12,
        "TiB" => 1024f64.powi(4),
        _ => 1.0,
    }
}

fn disk_content(
    cfg: &DiskConfig,
    st: &LabelState,
    disks: &[(String, Option<noren_macos::system::Disk>)],
) -> Content {
    let mut label = cfg.header.clone();
    let mut tip = String::new();
    let mut any = false;
    let tooltip_format = FormatString::new(
        cfg.raw
            .get("tooltip-format")
            .and_then(Value::as_str)
            .unwrap_or("{used} used out of {total} on {path} ({percentage_used}%)"),
    );
    let mut classes = vec![];
    for (i, (path, d)) in disks.iter().enumerate() {
        let Some(d) = d else {
            tracing::warn!("disk: statfs failed for {path:?}");
            continue;
        };
        let avail = if cfg.purgeable {
            d.avail_important.unwrap_or(d.avail)
        } else {
            d.avail
        };
        let used = d.total.saturating_sub(d.free);
        let pct_used = (used * 100 / d.total) as i64;
        let pct_free = (avail * 100 / d.total) as i64;
        let div = disk_divisor(&cfg.unit);
        let args = Args::new()
            .positional(pct_free)
            .arg("free", Pow::new(avail as i64, "B", true))
            .arg("percentage_free", pct_free)
            .arg("used", Pow::new(used as i64, "B", true))
            .arg("percentage_used", pct_used)
            .arg("total", Pow::new(d.total as i64, "B", true))
            .arg("path", path.as_str())
            .arg("specific_free", avail as f64 / div)
            .arg("specific_used", used as f64 / div)
            .arg("specific_total", d.total as f64 / div);
        let state = cfg.label.states.state(pct_used as f64);
        let format = cfg.label.format(None, state, st.alt);
        let text = format.render(&args);
        if !text.is_empty() || !format.is_empty() {
            if any {
                label += &cfg.separator;
            }
            label += &text;
            any = true;
        }
        if let Some(s) = state {
            classes.push(s.to_string());
        }
        let t = tooltip_format.render(&args);
        if !t.is_empty() {
            if any && i > 0 {
                tip.push('\n');
            }
            tip += &t;
        }
    }
    classes.dedup();
    Content {
        visible: any,
        text: label,
        markup: true,
        classes,
        tooltip: (cfg.label.tooltip && !tip.is_empty()).then_some(TooltipContent {
            text: tip,
            markup: true,
        }),
        ..Default::default()
    }
}

struct DiskModule(DiskConfig);

impl Module for DiskModule {
    fn run(self: Box<Self>, mut ctx: Ctx) -> BoxFuture {
        Box::pin(async move {
            let cfg = self.0;
            let mut st = LabelState::default();
            let mut ticker = Ticker::new(cfg.interval, false);
            loop {
                tokio::select! {
                    _ = ticker.tick() => {}
                    cmd = ctx.commands.recv() => match cmd {
                        None => return,
                        Some(Command::Event { name, .. }) => if !st.handle_event(&cfg.label, &name) { continue },
                        Some(Command::Refresh) => {}
                        Some(_) => continue,
                    },
                }
                let paths = cfg.paths.clone();
                let purgeable = cfg.purgeable;
                let disks = tokio::task::spawn_blocking(move || {
                    paths
                        .into_iter()
                        .map(|p| {
                            let d = noren_macos::system::disk(&p, purgeable);
                            (p, d)
                        })
                        .collect::<Vec<_>>()
                })
                .await
                .unwrap_or_default();
                ctx.publish(disk_content(&cfg, &st, &disks));
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use noren_macos::system::{Disk, Memory};
    use serde_json::json;

    #[test]
    fn usage_from_ticks() {
        let prev = [[100, 50, 850, 0], [10, 10, 980, 0]];
        let cur = [[200, 100, 900, 0], [10, 10, 1180, 0]];
        let (u, tip) = usage(&prev, &cur);
        // Core 0: 150 busy of 200; core 1: idle; total 150 of 400.
        assert_eq!(u, [37, 75, 0]);
        assert_eq!(tip, "Total: 37%\nCore0: 75%\nCore1: 0%");
        assert_eq!(usage(&[], &cur).0, [0]);
    }

    #[test]
    fn cpu_placeholders() {
        let s = CpuSample {
            usage: vec![50, 10, 20, 80, 90],
            tooltip: "t".into(),
            freqs: vec![912.0, 1020.0, 3504.0, 4512.0],
            levels: Some((2, 2)),
        };
        assert_eq!(s.frequency(), (4.52, 0.92, 2.49));
        assert_eq!(s.clusters(), (15, 85));
        let cfg = LabelConfig::from_config(
            &json!({"format": "{usage}% {usage3} {icon0}{icons} p{usage_p} e{usage_e} {avg_frequency}GHz {load:.1f}",
                    "format-icons": ["▁", "▄", "█"], "states": {"warning": 40}}),
            "{usage}%",
            false,
        );
        let c = cpu_content(&cfg, &LabelState::default(), &s, [1.25, 1.0, 0.5]);
        assert_eq!(c.text, "50% 90 ▁▁▁██ p85 e15 2.49GHz 1.2");
        assert_eq!(c.classes, ["warning"]);
        assert_eq!(c.tooltip.unwrap().text, "t");
    }

    #[test]
    fn memory_like_activity_monitor() {
        let gib = 1024 * 1024 * 1024u64;
        let m = Memory {
            total: 16 * gib,
            used: 12 * gib,
            swap_total: 2 * gib,
            swap_used: gib / 2,
            pressure: 2,
        };
        let cfg = LabelConfig::from_config(
            &json!({"format": "{}% {used:0.1f}/{total} {swapPercentage}% {swapState}",
                    "states": {"warning": 70}}),
            "{}%",
            false,
        );
        let c = memory_content(&cfg, &LabelState::default(), "GiB", &m);
        assert_eq!(c.text, "75% 12.0/16 25% On");
        assert_eq!(c.classes, ["warning", "pressure-warn"]);
        assert_eq!(c.tooltip.unwrap().text, "12.0GiB used");
        let mib = memory_content(
            &LabelConfig::from_config(&json!({"format": "{avail}"}), "", false),
            &LabelState::default(),
            "MiB",
            &m,
        );
        assert_eq!(mib.text, "4096");
    }

    #[test]
    fn load_and_disk() {
        let cfg = LabelConfig::from_config(&json!({"states": {"busy": 2}}), "{load1}", false);
        let c = load_content(&cfg, &LabelState::default(), [2.5, 1.0, 0.25]);
        assert_eq!(c.text, "2.5");
        assert_eq!(c.classes, ["busy"]);
        assert_eq!(
            c.tooltip.unwrap().text,
            "Load 1: 2.5\nLoad 5: 1\nLoad 15: 0.25"
        );

        let gib = 1024 * 1024 * 1024u64;
        let d = Disk {
            total: 500 * gib,
            avail: 100 * gib,
            free: 120 * gib,
            avail_important: Some(150 * gib),
        };
        let cfg = DiskConfig::from(
            &json!({"paths": ["/", "/Volumes/X"], "format": "{path} {percentage_used}% {free}",
            "unit": "GB", "states": {"warning": 70}}),
        );
        let c = disk_content(
            &cfg,
            &LabelState::default(),
            &[("/".into(), Some(d)), ("/Volumes/X".into(), None)],
        );
        assert_eq!(c.text, "/ 76% 100.0GiB");
        assert_eq!(c.classes, ["warning"]);
        assert_eq!(
            c.tooltip.unwrap().text,
            "380.0GiB used out of 500.0GiB on / (76%)"
        );
        let purge = DiskConfig::from(
            &json!({"purgeable": true, "format": "{percentage_free}% {specific_free:.0f}", "unit": "GiB"}),
        );
        assert_eq!(
            disk_content(&purge, &LabelState::default(), &[("/".into(), Some(d))]).text,
            "30% 150"
        );
        assert!(!disk_content(&purge, &LabelState::default(), &[("/x".into(), None)]).visible);
    }
}
