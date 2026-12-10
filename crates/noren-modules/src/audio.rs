//! `pulseaudio`, `wireplumber` and `pulseaudio/slider` over CoreAudio (NORE-340/352), after
//! waybar's `modules/pulseaudio.cpp`. Event-driven: CoreAudio listeners wake the module.
//!
//! The sink is the default output device (the source the default input). `format-icons` keys
//! by port type, mapped from the data source and transport: `headphone` (headphone jack,
//! Bluetooth headphones), `headset`, `speaker` (built-in), `hdmi` (HDMI, DisplayPort), `car`,
//! `portable`. Without `on-scroll-*`, scrolling changes the volume in-process by `scroll-step`
//! up to `max-volume` (at most 100: CoreAudio can't over-amplify). Devices without software
//! volume get `.no-volume`.

use noren_format::{markup, Args, FormatString};
use noren_macos::audio;
use serde_json::Value;

use crate::label::{LabelConfig, LabelState};
use crate::runtime::{BoxFuture, Command, Content, Ctx, Module, TooltipContent};

/// One end (output or input) at one update.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct End {
    pub id: u32,
    pub name: String,
    pub transport: String,
    pub data_source: Option<String>,
    /// Percent; `None` without software volume.
    pub volume: Option<u16>,
    pub muted: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Snapshot {
    pub sink: Option<End>,
    pub source: Option<End>,
}

impl End {
    pub fn bluetooth(&self) -> bool {
        matches!(self.transport.as_str(), "blue" | "blea")
    }

    /// The PulseAudio port type this device would have.
    pub fn port(&self) -> Option<&'static str> {
        let name = self.name.to_lowercase();
        if self.data_source.as_deref() == Some("hdpn") {
            return Some("headphone");
        }
        match self.transport.as_str() {
            "hdmi" | "dprt" => Some("hdmi"),
            "blue" | "blea" => Some(if name.contains("car") {
                "car"
            } else if name.contains("speaker") || name.contains("boom") {
                "portable"
            } else if name.contains("headset") {
                "headset"
            } else {
                "headphone"
            }),
            "bltn" if self.data_source.as_deref() == Some("ispk") => Some("speaker"),
            _ if name.contains("headphone") || name.contains("airpods") => Some("headphone"),
            _ if name.contains("headset") => Some("headset"),
            _ => None,
        }
    }
}

fn read_end(input: bool, ignored: &[String]) -> Option<End> {
    let ignored_name = |id: u32| ignored.contains(&audio::device(id).name);
    let id = audio::default_device(input)
        .filter(|id| !ignored_name(*id))
        .or_else(|| {
            audio::devices()
                .into_iter()
                .find(|d| (if input { d.inputs } else { d.outputs }) && !ignored.contains(&d.name))
                .map(|d| d.id)
        })?;
    let d = audio::device(id);
    Some(End {
        id,
        name: d.name,
        transport: d.transport,
        data_source: audio::data_source(id, input),
        volume: audio::volume(id, input).map(|v| (v * 100.0).round() as u16),
        muted: audio::muted(id, input).unwrap_or(false),
    })
}

pub fn snapshot(ignored: &[String]) -> Snapshot {
    Snapshot {
        sink: read_end(false, ignored),
        source: read_end(true, ignored),
    }
}

struct Config {
    label: LabelConfig,
    raw: Value,
    /// Track the input instead (`target: source`, wireplumber's `node-type: Audio/Source`).
    source: bool,
    step: f64,
    max_volume: u16,
    ignored: Vec<String>,
    scroll_overridden: bool,
}

impl Config {
    fn from(c: &Value) -> Self {
        let source = c.get("target").and_then(Value::as_str) == Some("source")
            || c.get("node-type").and_then(Value::as_str) == Some("Audio/Source");
        Config {
            label: LabelConfig::from_config(c, "{volume}%", true),
            raw: c.clone(),
            source,
            step: c.get("scroll-step").and_then(Value::as_f64).unwrap_or(1.0),
            max_volume: c
                .get("max-volume")
                .and_then(Value::as_i64)
                .map_or(100, |m| m.clamp(0, 100) as u16),
            ignored: c
                .get("ignored-sinks")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default(),
            scroll_overridden: c.get("on-scroll-up").is_some() || c.get("on-scroll-down").is_some(),
        }
    }

    fn get(&self, k: &str) -> Option<FormatString> {
        self.raw
            .get(k)
            .and_then(Value::as_str)
            .map(FormatString::new)
    }
}

fn single_line(s: &str) -> String {
    s.replace(['\n', '\r'], " ")
}

fn render(cfg: &Config, st: &LabelState, snap: &Snapshot) -> Content {
    let (main, other) = if cfg.source {
        (snap.source.as_ref(), snap.sink.as_ref())
    } else {
        (snap.sink.as_ref(), snap.source.as_ref())
    };
    let Some(sink) = main else {
        return Content::default();
    };
    let source = if cfg.source { Some(sink) } else { other };
    let volume = sink.volume.unwrap_or(0);
    let mut classes = vec![];
    let state = cfg.label.states.state(volume as f64);
    let format = if st.alt && cfg.label.has_alt() {
        cfg.label.format(None, None, true).clone()
    } else {
        let mut name = "format".to_string();
        if sink.bluetooth() {
            name += "-bluetooth";
            classes.push("bluetooth".to_string());
        }
        if sink.muted {
            if name != "format" && cfg.raw.get(format!("{name}-muted")).is_none() {
                name = "format".into();
            }
            name += "-muted";
            classes.push("muted".into());
            classes.push(
                if cfg.source {
                    "source-muted"
                } else {
                    "sink-muted"
                }
                .into(),
            );
        }
        state
            .and_then(|s| cfg.get(&format!("{name}-{s}")))
            .or_else(|| cfg.get(&name))
            .unwrap_or_else(|| cfg.label.format(None, None, false).clone())
    };
    if let Some(s) = state {
        classes.push(s.to_string());
    }
    let source_muted = source.is_some_and(|s| s.muted);
    if source_muted && !cfg.source {
        classes.push("source-muted".into());
    }
    if sink.volume.is_none() {
        classes.push("no-volume".into());
    }
    let source_volume = source.and_then(|s| s.volume).unwrap_or(0);
    let source_desc = source
        .map(|s| markup::escape(&single_line(&s.name)))
        .unwrap_or_default();
    let desc = markup::escape(&single_line(&sink.name));
    let format_source = if source_muted {
        cfg.get("format-source-muted")
    } else {
        cfg.get("format-source")
    }
    .unwrap_or_else(|| FormatString::new("{volume}%"))
    .render(
        &Args::new()
            .arg("volume", source_volume)
            .arg("source_desc", source_desc.as_str()),
    );
    // waybar's getPulseIcon: the device name, then the port, with `-muted` variants.
    let mut alts = vec![];
    if sink.muted {
        alts.push(format!("{}-muted", sink.name));
    }
    alts.push(sink.name.clone());
    if let Some(s) = source {
        alts.push(s.name.clone());
    }
    if let Some(p) = sink.port() {
        if sink.muted {
            alts.push(format!("{p}-muted"));
        }
        alts.push(p.to_string());
    }
    if sink.muted {
        alts.push("default-muted".into());
    }
    let icon = cfg
        .label
        .icons
        .get_any(Some(volume as f64), alts.iter().map(String::as_str), 100);
    let args = Args::new()
        .arg("desc", desc.as_str())
        .arg("volume", volume)
        .arg("format_source", format_source)
        .arg("source_volume", source_volume)
        .arg("source_desc", source_desc.as_str())
        .arg("icon", icon);
    let text = format.render(&args);
    let tooltip = cfg.label.tooltip.then(|| {
        let mut t = match cfg.label.tooltip_format(state) {
            Some(f) if !f.is_empty() => f.render(&args),
            _ => desc.clone(),
        };
        if sink.volume.is_none() {
            t += "\n(no volume control on this device)";
        }
        t
    });
    Content {
        visible: !text.is_empty(),
        text,
        markup: true,
        classes,
        tooltip: tooltip
            .filter(|t| !t.is_empty())
            .map(|text| TooltipContent { text, markup: true }),
        value: sink.volume.map(|v| v as f64 / 100.0),
        ..Default::default()
    }
}

/// `noren audio volume` arguments: `+5%`, `-5%`, `40%`, `40`, `0.4` (a fraction below 1 with a
/// dot). Returns the new volume in percent.
pub fn parse_volume(arg: &str, current: u16) -> Result<u16, String> {
    let a = arg.trim();
    let (sign, rest) = match a.chars().next() {
        Some('+') => (1.0, &a[1..]),
        Some('-') => (-1.0, &a[1..]),
        _ => (0.0, a),
    };
    let num = rest.trim_end_matches('%');
    let mut v: f64 = num
        .parse()
        .map_err(|_| format!("not a volume: {arg:?} (try +5%, -5% or 40%)"))?;
    if !rest.ends_with('%') && num.contains('.') && v <= 1.0 {
        v *= 100.0;
    }
    let target = if sign == 0.0 {
        v
    } else {
        current as f64 + sign * v
    };
    Ok(target.round().clamp(0.0, 100.0) as u16)
}

/// The volume after one scroll step, as waybar's `changeVolume`.
pub fn stepped(current: u16, up: bool, step: f64, max: u16) -> u16 {
    let v = current as f64 + if up { step } else { -step };
    v.round().clamp(0.0, max as f64) as u16
}

pub fn create(config: &Value) -> Box<dyn Module> {
    Box::new(Pulseaudio(Config::from(config)))
}

struct Pulseaudio(Config);

impl Module for Pulseaudio {
    fn run(self: Box<Self>, mut ctx: Ctx) -> BoxFuture {
        Box::pin(async move {
            let cfg = self.0;
            let mut st = LabelState::default();
            let (tx, mut changes) = tokio::sync::mpsc::unbounded_channel();
            let _sub = audio::on_change(move || {
                let _ = tx.send(());
            });
            let read = |ignored: Vec<String>| async move {
                tokio::task::spawn_blocking(move || snapshot(&ignored))
                    .await
                    .unwrap_or_default()
            };
            let mut snap = read(cfg.ignored.clone()).await;
            loop {
                ctx.publish(render(&cfg, &st, &snap));
                tokio::select! {
                    Some(()) = changes.recv() => {
                        // Volume drags send bursts; let them settle.
                        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
                        while changes.try_recv().is_ok() {}
                    }
                    cmd = ctx.commands.recv() => match cmd {
                        None => return,
                        Some(Command::Event { name, .. }) => {
                            let up = matches!(name.as_str(), "on-scroll-up" | "on-scroll-right");
                            let down = matches!(name.as_str(), "on-scroll-down" | "on-scroll-left");
                            if (up || down) && !cfg.scroll_overridden {
                                let end = if cfg.source { &snap.source } else { &snap.sink };
                                if let Some(e) = end.as_ref().filter(|e| e.volume.is_some()) {
                                    let v = stepped(e.volume.unwrap_or(0), up, cfg.step, cfg.max_volume);
                                    let (id, input) = (e.id, cfg.source);
                                    tokio::task::spawn_blocking(move || audio::set_volume(id, input, v as f32 / 100.0));
                                }
                                continue;
                            }
                            if !st.handle_event(&cfg.label, &name) {
                                continue;
                            }
                        }
                        Some(Command::SetValue(v)) => {
                            let end = if cfg.source { &snap.source } else { &snap.sink };
                            if let Some(e) = end {
                                let (id, input) = (e.id, cfg.source);
                                tokio::task::spawn_blocking(move || audio::set_volume(id, input, v as f32));
                            }
                            continue;
                        }
                        Some(Command::Refresh) => {}
                        Some(_) => continue,
                    },
                }
                snap = read(cfg.ignored.clone()).await;
            }
        })
    }
}

/// `pulseaudio/slider`: the volume as a scale (`min`, `max`, `target`).
pub fn create_slider(config: &Value) -> Box<dyn Module> {
    let min = config.get("min").and_then(Value::as_f64).unwrap_or(0.0);
    let max = config.get("max").and_then(Value::as_f64).unwrap_or(100.0);
    Box::new(Slider {
        source: config.get("target").and_then(Value::as_str) == Some("source"),
        min,
        max: if max > min { max } else { min + 1.0 },
    })
}

struct Slider {
    source: bool,
    min: f64,
    max: f64,
}

impl Slider {
    /// Volume percent → slider position (0..=1).
    fn position(&self, volume: f64) -> f64 {
        ((volume - self.min) / (self.max - self.min)).clamp(0.0, 1.0)
    }

    /// Slider position → volume percent.
    fn volume(&self, pos: f64) -> f64 {
        (self.min + pos * (self.max - self.min)).clamp(0.0, 100.0)
    }
}

impl Module for Slider {
    fn run(self: Box<Self>, mut ctx: Ctx) -> BoxFuture {
        Box::pin(async move {
            let (tx, mut changes) = tokio::sync::mpsc::unbounded_channel();
            let _sub = audio::on_change(move || {
                let _ = tx.send(());
            });
            let input = self.source;
            loop {
                let end = tokio::task::spawn_blocking(move || read_end(input, &[]))
                    .await
                    .ok()
                    .flatten();
                let value = end
                    .as_ref()
                    .and_then(|e| e.volume)
                    .map(|v| self.position(v as f64));
                ctx.publish(Content {
                    visible: end.is_some(),
                    value,
                    tooltip: end.as_ref().map(|e| TooltipContent {
                        text: markup::escape(&e.name),
                        markup: true,
                    }),
                    classes: end
                        .as_ref()
                        .filter(|e| e.muted)
                        .map(|_| vec!["muted".to_string()])
                        .unwrap_or_default(),
                    ..Default::default()
                });
                tokio::select! {
                    Some(()) = changes.recv() => while changes.try_recv().is_ok() {},
                    cmd = ctx.commands.recv() => match cmd {
                        None => return,
                        Some(Command::SetValue(pos)) => {
                            if let Some(e) = end {
                                let v = self.volume(pos) / 100.0;
                                tokio::task::spawn_blocking(move || audio::set_volume(e.id, input, v as f32));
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

    fn snap(
        name: &str,
        transport: &str,
        ds: Option<&str>,
        vol: Option<u16>,
        muted: bool,
    ) -> Snapshot {
        Snapshot {
            sink: Some(End {
                id: 1,
                name: name.into(),
                transport: transport.into(),
                data_source: ds.map(str::to_owned),
                volume: vol,
                muted,
            }),
            source: Some(End {
                id: 2,
                name: "MacBook Pro Microphone".into(),
                transport: "bltn".into(),
                data_source: Some("imic".into()),
                volume: Some(60),
                muted: false,
            }),
        }
    }

    fn lucas() -> Config {
        Config::from(&json!({
            "format": "{icon}  {volume}%",
            "format-muted": "M  muted",
            "format-icons": {"headphone": "H", "default": ["a", "b", "c"]},
            "scroll-step": 5,
            "tooltip-format": "{desc}"
        }))
    }

    #[test]
    fn ports_and_icons() {
        let st = LabelState::default();
        let speakers = snap(
            "MacBook Pro Speakers",
            "bltn",
            Some("ispk"),
            Some(70),
            false,
        );
        let c = render(&lucas(), &st, &speakers);
        assert_eq!(c.text, "c  70%");
        assert_eq!(c.tooltip.unwrap().text, "MacBook Pro Speakers");
        assert_eq!(c.value, Some(0.7));
        let jack = snap(
            "MacBook Pro Speakers",
            "bltn",
            Some("hdpn"),
            Some(10),
            false,
        );
        assert_eq!(render(&lucas(), &st, &jack).text, "H  10%");
        let airpods = snap("Lucas's AirPods", "blue", None, Some(40), false);
        let c = render(&lucas(), &st, &airpods);
        assert_eq!(c.text, "H  40%");
        assert_eq!(c.classes, ["bluetooth"]);
        assert_eq!(airpods.sink.unwrap().port(), Some("headphone"));
        assert_eq!(
            snap("LG HDR 4K", "dprt", None, None, false)
                .sink
                .unwrap()
                .port(),
            Some("hdmi")
        );
    }

    #[test]
    fn muted_bluetooth_and_source_formats() {
        let st = LabelState::default();
        let muted = snap("Lucas's AirPods", "blue", None, Some(40), true);
        // No format-bluetooth-muted: the plain muted format.
        let c = render(&lucas(), &st, &muted);
        assert_eq!(c.text, "M  muted");
        assert_eq!(c.classes, ["bluetooth", "muted", "sink-muted"]);
        let cfg = Config::from(&json!({
            "format": "{volume}% {format_source}",
            "format-bluetooth-muted": "BT muted",
            "format-source": "mic {volume}%",
            "format-source-muted": "mic off",
            "states": {"low": 20}
        }));
        assert_eq!(render(&cfg, &st, &muted).text, "BT muted");
        let mut s = snap("Speakers", "bltn", Some("ispk"), Some(15), false);
        assert_eq!(render(&cfg, &st, &s).text, "15% mic 60%");
        assert_eq!(render(&cfg, &st, &s).classes, ["low"]);
        s.source.as_mut().unwrap().muted = true;
        let c = render(&cfg, &st, &s);
        assert_eq!(c.text, "15% mic off");
        assert!(c.classes.contains(&"source-muted".to_string()));
    }

    #[test]
    fn no_volume_and_source_target() {
        let st = LabelState::default();
        let hdmi = snap("LG HDR 4K", "hdmi", None, None, false);
        let c = render(&lucas(), &st, &hdmi);
        assert!(c.classes.contains(&"no-volume".to_string()));
        assert!(c
            .tooltip
            .unwrap()
            .text
            .ends_with("(no volume control on this device)"));
        let src = Config::from(&json!({"node-type": "Audio/Source", "format": "{desc} {volume}"}));
        assert_eq!(render(&src, &st, &hdmi).text, "MacBook Pro Microphone 60");
        assert!(render(&lucas(), &st, &Snapshot::default()).text.is_empty());
    }

    #[test]
    fn volume_arguments() {
        assert_eq!(parse_volume("+5%", 50), Ok(55));
        assert_eq!(parse_volume("-5%", 3), Ok(0));
        assert_eq!(parse_volume("40%", 90), Ok(40));
        assert_eq!(parse_volume("40", 90), Ok(40));
        assert_eq!(parse_volume("0.4", 90), Ok(40));
        assert_eq!(parse_volume("150%", 0), Ok(100));
        assert!(parse_volume("loud", 0).is_err());
    }

    #[test]
    fn scrolling_and_slider_math() {
        assert_eq!(stepped(50, true, 5.0, 100), 55);
        assert_eq!(stepped(98, true, 5.0, 100), 100);
        assert_eq!(stepped(3, false, 5.0, 100), 0);
        assert_eq!(stepped(60, true, 5.0, 60), 60);
        let cfg = Config::from(&json!({"max-volume": 150}));
        assert_eq!(cfg.max_volume, 100, "CoreAudio can't over-amplify");
        let s = Slider {
            source: false,
            min: 20.0,
            max: 80.0,
        };
        assert_eq!(s.position(50.0), 0.5);
        assert_eq!(s.volume(1.0), 80.0);
        assert_eq!(s.position(10.0), 0.0);
    }
}
