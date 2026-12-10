//! `power-profiles-daemon` (NORE-336), after waybar's `power_profiles_daemon.cpp`, mapped to
//! macOS: Low Power Mode on → `power-saver`, otherwise `balanced` (macOS has no performance
//! profile a user process can read). `{profile}`, `{icon}`; the tooltip's `{cpu_driver}` is
//! `macOS`, `{platform_driver}` and `{driver}` are the thermal state (`nominal`, `fair`,
//! `serious`, `critical`), also noren's `{thermal_state}`. The profile is the class.
//!
//! waybar cycles profiles on click; switching Low Power Mode needs an administrator
//! (`sudo pmset -a lowpowermode 1`), so a click only runs `on-click`. Polled every 5 s.

use std::time::Duration;

use noren_format::{Args, FormatString};
use serde_json::Value;

use crate::label::Icons;
use crate::runtime::{BoxFuture, Command, Content, Ctx, Module, TooltipContent};

pub struct Config {
    format: String,
    tooltip_format: String,
    tooltip: bool,
    icons: Icons,
}

impl Config {
    pub fn from_config(c: &Value) -> Self {
        let s = |k: &str, d: &str| c.get(k).and_then(Value::as_str).unwrap_or(d).to_string();
        Config {
            format: s("format", "{icon}"),
            tooltip_format: s(
                "tooltip-format",
                "Power profile: {profile}\nCPU driver: {cpu_driver}\nPlatform driver: {platform_driver}",
            ),
            tooltip: c.get("tooltip").and_then(Value::as_bool).unwrap_or(true),
            icons: Icons::from_config(c),
        }
    }
}

/// The profile name for Low Power Mode.
pub fn profile(low_power: bool) -> &'static str {
    if low_power {
        "power-saver"
    } else {
        "balanced"
    }
}

pub fn render(cfg: &Config, low_power: bool, thermal: &str) -> Content {
    let p = profile(low_power);
    let args = Args::new()
        .arg("profile", p)
        .arg("icon", cfg.icons.get(Some(0.0), Some(p), 100))
        .arg("cpu_driver", "macOS")
        .arg("platform_driver", thermal.to_string())
        .arg("driver", thermal.to_string())
        .arg("thermal_state", thermal.to_string());
    let text = FormatString::new(&cfg.format).render(&args);
    Content {
        visible: !text.is_empty(),
        text,
        markup: true,
        tooltip: cfg.tooltip.then(|| TooltipContent {
            text: FormatString::new(&cfg.tooltip_format).render(&args),
            markup: true,
        }),
        classes: vec![p.to_string()],
        ..Default::default()
    }
}

pub fn create(config: &Value) -> Box<dyn Module> {
    Box::new(PowerProfiles(Config::from_config(config)))
}

struct PowerProfiles(Config);

impl Module for PowerProfiles {
    fn run(self: Box<Self>, mut ctx: Ctx) -> BoxFuture {
        Box::pin(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(5));
            let mut last = None;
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
                let now = (
                    noren_macos::power::low_power_mode(),
                    noren_macos::power::thermal_state(),
                );
                if last != Some(now) {
                    ctx.publish(render(&self.0, now.0, now.1));
                    last = Some(now);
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
    fn profiles() {
        let cfg = Config::from_config(&json!({
            "format": "{icon} {profile}",
            "format-icons": {"default": "?", "power-saver": "LP", "balanced": "B"}
        }));
        let c = render(&cfg, true, "fair");
        assert_eq!(c.text, "LP power-saver");
        assert_eq!(c.classes, ["power-saver"]);
        assert_eq!(
            c.tooltip.unwrap().text,
            "Power profile: power-saver\nCPU driver: macOS\nPlatform driver: fair"
        );
        assert_eq!(render(&cfg, false, "nominal").classes, ["balanced"]);
    }
}
