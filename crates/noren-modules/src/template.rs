//! The template for a new module (docs/dev/modules.md). Copy this file, rename `Uptime`, and
//! register it in `lib.rs`. It's compiled with the tests so it can't drift from the API.
//!
//! `uptime` shows the time since boot: `{hours}`, `{minutes}`, with waybar's usual label
//! options (`format`, `format-alt`, `states`, `tooltip-format`, `interval`, …).

use std::time::Duration;

use serde_json::Value;

use crate::label::{LabelConfig, LabelState, Render};
use crate::runtime::{BoxFuture, Command, Ctx, Module};
use crate::schedule::Ticker;

/// Builds the module from its config (the `Registration::factory`).
pub fn create(config: &Value) -> Box<dyn Module> {
    Box::new(Uptime {
        // The default `format`, and whether `states` match values below (battery) or above.
        label: LabelConfig::from_config(config, "{hours}h {minutes}m", false),
        interval: Ticker::interval_from(config, 60.0),
    })
}

struct Uptime {
    label: LabelConfig,
    interval: Duration,
}

impl Uptime {
    /// Reads the data. Blocking calls (sysctl, IOKit) are fine when short; anything slow goes
    /// in `tokio::task::spawn_blocking`.
    fn read() -> u64 {
        // A real module would call sysctl(kern.boottime) through noren-macos.
        3 * 3600 + 25 * 60
    }

    fn render(&self, state: &LabelState, secs: u64) -> crate::runtime::Content {
        let (hours, minutes) = ((secs / 3600) as i64, (secs / 60 % 60) as i64);
        state.render(
            &self.label,
            Render {
                args: noren_format::Args::new()
                    .arg("hours", hours)
                    .arg("minutes", minutes),
                // `states` compare against this; `format-<state>` and a class follow.
                state_value: Some(hours as f64),
                ..Default::default()
            },
        )
    }
}

impl Module for Uptime {
    fn run(self: Box<Self>, mut ctx: Ctx) -> BoxFuture {
        Box::pin(async move {
            let mut state = LabelState::default();
            let mut ticker = Ticker::new(self.interval, false);
            let mut secs = Self::read();
            loop {
                ctx.publish(self.render(&state, secs));
                tokio::select! {
                    _ = ticker.tick() => secs = Self::read(),
                    cmd = ctx.commands.recv() => match cmd {
                        // `format-alt-click` and friends.
                        Some(Command::Event { name, .. }) => {
                            state.handle_event(&self.label, &name);
                        }
                        Some(Command::Refresh) => secs = Self::read(),
                        Some(_) => {}
                        // The host dropped the module.
                        None => return,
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
    fn renders_with_label_options() {
        let config = json!({"format": "up {hours}:{minutes:02}", "states": {"long": 3}});
        let _boxed = create(&config);
        let m = Uptime {
            label: LabelConfig::from_config(&config, "{hours}h", false),
            interval: Duration::from_secs(60),
        };
        let c = m.render(&LabelState::default(), Uptime::read());
        assert_eq!(c.text, "up 3:25");
        assert!(c.classes.iter().any(|c| c == "long"));
    }
}
