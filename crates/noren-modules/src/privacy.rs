//! `privacy` (NORE-338), after waybar's `modules/privacy/`: `box#privacy >
//! box.privacy-item.<type> > image` per configured type, shown while in use.
//!
//! - `audio-in`: apps recording (CoreAudio's process objects, macOS 14.2+), or any input
//!   device running when that list is unavailable.
//! - `audio-out`: apps playing audio.
//! - `screenshare`: a camera in use (CoreMediaIO; PipeWire counts cameras as video sources
//!   too). Screen capture itself has no public "in use" signal.
//! - `location`: never shown; macOS has no public "location in use" signal.
//!
//! `modules` (default `screenshare`, `audio-in`, `location`), `icon-size` (20), `icon-name` per
//! type (any noren image source; default SF Symbols), `ignore` (`{type, name}` by app name or
//! bundle id), plus a built-in ignore of Siri's always-on listener. The tooltip lists the apps
//! per type as text. `ignore-monitor`, `transition-duration` and `tooltip-icon-size` don't
//! apply. Polled every second.

use std::time::Duration;

use noren_format::markup;
use serde_json::Value;

use crate::runtime::{BoxFuture, Command, Content, Ctx, Module, TooltipContent, Widget};

/// Siri's listener shows as recording all the time.
const ALWAYS_IGNORED: &[&str] = &["com.apple.CoreSpeech", "com.apple.SiriNCService"];

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub kind: String,
    pub icon: String,
}

pub struct Config {
    items: Vec<Item>,
    icon_size: f32,
    ignore: Vec<(String, String)>,
    tooltip: bool,
}

fn default_icon(kind: &str) -> &'static str {
    match kind {
        "audio-in" => "sf:mic.fill",
        "audio-out" => "sf:speaker.wave.2.fill",
        "screenshare" => "sf:video.fill",
        _ => "sf:location.fill",
    }
}

impl Config {
    pub fn from_config(c: &Value) -> Self {
        let default = serde_json::json!([{"type": "screenshare"}, {"type": "audio-in"}, {"type": "location"}]);
        let modules = c
            .get("modules")
            .filter(|m| m.is_array())
            .unwrap_or(&default);
        let items = modules
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|m| {
                let kind = m.get("type")?.as_str()?.to_string();
                let icon = m
                    .get("icon-name")
                    .and_then(Value::as_str)
                    .filter(|i| i.contains(':') || i.contains('/'))
                    .map(str::to_owned)
                    .unwrap_or_else(|| default_icon(&kind).to_string());
                Some(Item { kind, icon })
            })
            .collect();
        let ignore = c
            .get("ignore")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|i| {
                Some((
                    i.get("type")?.as_str()?.to_string(),
                    i.get("name")?.as_str()?.to_string(),
                ))
            })
            .collect();
        Config {
            items,
            icon_size: c.get("icon-size").and_then(Value::as_f64).unwrap_or(20.0) as f32,
            ignore,
            tooltip: c.get("tooltip").and_then(Value::as_bool).unwrap_or(true),
        }
    }
}

/// An app using a device.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct App {
    pub name: String,
    pub bundle: String,
}

/// What's in use right now.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Usage {
    /// `None`: the process list isn't available, only "some input is running".
    pub recording: Option<Vec<App>>,
    pub input_running: bool,
    pub playing: Vec<App>,
    pub camera: bool,
}

fn kept<'a>(cfg: &Config, kind: &str, apps: &'a [App]) -> Vec<&'a App> {
    apps.iter()
        .filter(|a| !ALWAYS_IGNORED.contains(&a.bundle.as_str()))
        .filter(|a| {
            !cfg.ignore
                .iter()
                .any(|(t, n)| t == kind && (n == &a.name || n == &a.bundle))
        })
        .collect()
}

pub fn render(cfg: &Config, u: &Usage) -> Content {
    let mut lines = vec![];
    let children: Vec<Widget> = cfg
        .items
        .iter()
        .map(|item| {
            let (active, apps): (bool, Vec<&App>) = match item.kind.as_str() {
                "audio-in" => match &u.recording {
                    Some(r) => {
                        let k = kept(cfg, "audio-in", r);
                        (!k.is_empty(), k)
                    }
                    None => (u.input_running, vec![]),
                },
                "audio-out" => {
                    let k = kept(cfg, "audio-out", &u.playing);
                    (!k.is_empty(), k)
                }
                "screenshare" => (u.camera, vec![]),
                _ => (false, vec![]),
            };
            if active {
                let names: Vec<String> = apps.iter().map(|a| markup::escape(&a.name)).collect();
                lines.push(if names.is_empty() {
                    item.kind.clone()
                } else {
                    format!("{}: {}", item.kind, names.join(", "))
                });
            }
            Widget::image(item.icon.clone(), cfg.icon_size)
                .class("privacy-item")
                .class(&item.kind)
                .hidden(!active)
        })
        .collect();
    Content {
        visible: !lines.is_empty(),
        tooltip: (cfg.tooltip && !lines.is_empty()).then(|| TooltipContent {
            text: lines.join("\n"),
            markup: true,
        }),
        children,
        ..Default::default()
    }
}

/// A process's name (`proc_name`), else the bundle id's last part.
fn app_name(pid: i32, bundle: &str) -> String {
    let mut buf = [0u8; 256];
    // SAFETY: proc_name writes at most buf.len() bytes.
    let n = unsafe { libc::proc_name(pid, buf.as_mut_ptr() as *mut _, buf.len() as u32) };
    if n > 0 {
        return String::from_utf8_lossy(&buf[..n as usize]).into_owned();
    }
    bundle.rsplit('.').next().unwrap_or(bundle).to_string()
}

fn usage() -> Usage {
    let procs = noren_macos::audio::audio_processes();
    let app = |p: &noren_macos::audio::AudioProcess| App {
        name: app_name(p.pid, &p.bundle),
        bundle: p.bundle.clone(),
    };
    let me = std::process::id() as i32;
    Usage {
        recording: (!procs.is_empty() || noren_macos::audio::audio_processes_supported())
            .then(|| procs.iter().filter(|p| p.input).map(app).collect()),
        input_running: noren_macos::audio::input_running(),
        playing: procs
            .iter()
            .filter(|p| p.output && p.pid != me)
            .map(app)
            .collect(),
        camera: noren_macos::camera::in_use(),
    }
}

pub fn create(config: &Value) -> Box<dyn Module> {
    Box::new(Privacy(Config::from_config(config)))
}

struct Privacy(Config);

impl Module for Privacy {
    fn run(self: Box<Self>, mut ctx: Ctx) -> BoxFuture {
        Box::pin(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(1));
            let mut last: Option<Usage> = None;
            loop {
                tokio::select! {
                    _ = tick.tick() => {}
                    cmd = ctx.commands.recv() => match cmd {
                        None => return,
                        Some(Command::Refresh) => last = None,
                        Some(_) => continue,
                    },
                }
                crate::schedule::pause_point().await;
                let u = tokio::task::spawn_blocking(usage).await.unwrap_or_default();
                if last.as_ref() != Some(&u) {
                    ctx.publish(render(&self.0, &u));
                    last = Some(u);
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn app(name: &str, bundle: &str) -> App {
        App {
            name: name.into(),
            bundle: bundle.into(),
        }
    }

    #[test]
    fn items_and_ignores() {
        let cfg = Config::from_config(&json!({
            "modules": [{"type": "audio-in"}, {"type": "screenshare", "icon-name": "sf:camera.fill"}, {"type": "audio-out"}],
            "ignore": [{"type": "audio-out", "name": "Music"}]
        }));
        let idle = Usage {
            recording: Some(vec![app("corespeechd", "com.apple.CoreSpeech")]),
            ..Default::default()
        };
        assert!(
            !render(&cfg, &idle).visible,
            "Siri's listener doesn't count"
        );
        let busy = Usage {
            recording: Some(vec![app("zoom.us", "us.zoom.xos")]),
            playing: vec![app("Music", "com.apple.Music")],
            camera: true,
            ..Default::default()
        };
        let c = render(&cfg, &busy);
        assert!(c.visible);
        assert!(!c.children[0].hidden && !c.children[1].hidden);
        assert!(c.children[2].hidden, "Music is ignored");
        assert_eq!(c.children[1].image.as_deref(), Some("sf:camera.fill"));
        assert_eq!(c.children[0].classes, ["privacy-item", "audio-in"]);
        assert_eq!(c.tooltip.unwrap().text, "audio-in: zoom.us\nscreenshare");
        // Before macOS 14.2: only "an input is running".
        let old = Usage {
            recording: None,
            input_running: true,
            ..Default::default()
        };
        assert!(render(&cfg, &old).visible);
    }
}
