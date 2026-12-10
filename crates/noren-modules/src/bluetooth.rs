//! `bluetooth` (NORE-330), after waybar's `modules/bluetooth.cpp`, on
//! `noren_macos::bluetooth`, plus the shared Bluetooth poller `upower` also reads.
//!
//! States: `no-controller`, `off`, `on`, `connected` (macOS has no rfkill, so no `disabled`;
//! nor does it expose `discoverable`/`discovering`/`pairable`). The focused device is the first
//! connected one named in `format-device-preference`, else the last connected one.
//! `format-connected-battery`, `tooltip-format-<state>`, `{device_enumerate}` with
//! `tooltip-format-enumerate-connected(-battery)` and every placeholder follow waybar.
//! `{controller_address_type}`/`{device_address_type}` are always `public`.
//!
//! IOBluetooth needs the Bluetooth permission, which only `Noren.app` can ask for; a bare
//! `noren` sees no controller (`no-controller`) and only Magic peripherals' batteries.
//! Polled every `interval` (5 s): macOS's connect notifications need an IOBluetooth run loop
//! the permission rules make awkward, and a poll is cheap.

use std::time::Duration;

use noren_format::{markup, Args, FormatString};
use noren_macos::bluetooth::{Device, Snapshot};
use serde_json::Value;

use crate::label::{Icons, LabelConfig, LabelState};
use crate::runtime::{BoxFuture, Command, Content, Ctx, Module, TooltipContent};
use crate::schedule::{subscribe, Subscription, Ticker};

/// The shared poller (one per interval).
pub fn provider(interval: Duration) -> Subscription<Snapshot> {
    let key = format!("bluetooth|{}", interval.as_millis());
    subscribe(&key, Snapshot::default(), move |tx| async move {
        let mut ticker = Ticker::new(interval, false);
        loop {
            let s = tokio::task::spawn_blocking(noren_macos::bluetooth::snapshot)
                .await
                .unwrap_or_default();
            tx.send_if_modified(|old| {
                let changed = *old != s;
                *old = s;
                changed
            });
            ticker.tick().await;
        }
    })
}

/// waybar's `toSingleLine` + markup escaping, for device-chosen names.
fn alias(s: &str) -> String {
    markup::escape(&s.replace(['\n', '\r'], " "))
}

pub struct Config {
    pub label: LabelConfig,
    pub icons: Icons,
    pub raw: Value,
    pub preference: Vec<String>,
    pub interval: Duration,
}

impl Config {
    pub fn from_config(c: &Value) -> Self {
        Config {
            label: LabelConfig::from_config(c, " {status}", false),
            icons: Icons::from_config(c),
            raw: c.clone(),
            preference: c
                .get("format-device-preference")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default(),
            interval: Ticker::interval_from(c, 5.0),
        }
    }

    fn string(&self, key: &str) -> Option<&str> {
        self.raw.get(key).and_then(Value::as_str)
    }
}

/// waybar's `update()`.
pub fn render(cfg: &Config, st: &LabelState, snap: &Snapshot) -> Content {
    let connected: Vec<&Device> = snap.devices.iter().filter(|d| d.connected).collect();
    let focused: Option<&Device> = cfg
        .preference
        .iter()
        .find_map(|p| connected.iter().find(|d| &d.alias == p).copied())
        .or_else(|| connected.last().copied());
    let state = match &snap.controller {
        None => "no-controller",
        Some(c) if !c.powered => "off",
        Some(_) if !connected.is_empty() => "connected",
        Some(_) => "on",
    };
    let battery = focused
        .and_then(|d| d.battery)
        .filter(|_| state == "connected");
    let icon = cfg.icons.get(Some(0.0), Some(state), 100);
    let battery_icon = |p: u8| cfg.icons.get(Some(p as f64), None, 100);

    let mut icon_label = icon.clone();
    let format = if st.alt && cfg.label.has_alt() {
        cfg.label.format(None, None, true).source().to_owned()
    } else if let (Some(p), Some(f)) = (battery, cfg.string("format-connected-battery")) {
        icon_label = battery_icon(p);
        f.to_owned()
    } else if let Some(f) = cfg.string(&format!("format-{state}")) {
        f.to_owned()
    } else {
        cfg.string("format").unwrap_or(" {status}").to_owned()
    };
    let mut icon_tooltip = icon.clone();
    let tooltip_format =
        if let (Some(p), Some(f)) = (battery, cfg.string("tooltip-format-connected-battery")) {
            icon_tooltip = battery_icon(p);
            Some(f)
        } else {
            cfg.string(&format!("tooltip-format-{state}"))
                .or_else(|| cfg.string("tooltip-format"))
        };

    let controller_alias = snap
        .controller
        .as_ref()
        .map(|c| alias(&c.alias))
        .unwrap_or_else(|| "null".into());
    let controller_address = snap
        .controller
        .as_ref()
        .map(|c| c.address.clone())
        .unwrap_or_else(|| "null".into());
    let controller_type = if snap.controller.is_some() {
        "public"
    } else {
        "null"
    };
    let base = |icon: String| {
        let d = focused.cloned().unwrap_or_default();
        Args::new()
            .arg("status", state)
            .arg("num_connections", connected.len() as i64)
            .arg("controller_address", controller_address.clone())
            .arg("controller_address_type", controller_type)
            .arg("controller_alias", controller_alias.clone())
            .arg("device_address", d.address.clone())
            .arg(
                "device_address_type",
                if focused.is_some() { "public" } else { "" },
            )
            .arg("device_alias", alias(&d.alias))
            .arg("icon", icon)
            .arg("device_battery_percentage", d.battery.unwrap_or(0) as i64)
            .arg(
                "device_battery_percentage_peripheral",
                d.battery_peripheral.unwrap_or(0) as i64,
            )
    };

    let text = FormatString::new(&format).render(&base(icon_label));
    let tooltip = (cfg.label.tooltip)
        .then_some(tooltip_format)
        .flatten()
        .map(|tf| {
            let each = cfg.string("tooltip-format-enumerate-connected");
            let each_battery = cfg.string("tooltip-format-enumerate-connected-battery");
            let mut lines = vec![];
            if each.is_some() || each_battery.is_some() {
                for d in &connected {
                    let (f, icon) = match (each_battery, d.battery) {
                        (Some(f), Some(p)) => (f, battery_icon(p)),
                        _ => match each {
                            Some(f) => (f, String::new()),
                            None => continue,
                        },
                    };
                    let args = Args::new()
                        .arg("device_address", d.address.clone())
                        .arg("device_address_type", "public")
                        .arg("device_alias", alias(&d.alias))
                        .arg("icon", icon)
                        .arg("device_battery_percentage", d.battery.unwrap_or(0) as i64)
                        .arg(
                            "device_battery_percentage_peripheral",
                            d.battery_peripheral.unwrap_or(0) as i64,
                        )
                        .arg("status", state)
                        .arg("num_connections", connected.len() as i64)
                        .arg("controller_address", controller_address.clone())
                        .arg("controller_address_type", controller_type)
                        .arg("controller_alias", controller_alias.clone());
                    lines.push(FormatString::new(f).render(&args));
                }
            }
            let args = base(icon_tooltip.clone()).arg("device_enumerate", lines.join("\n"));
            TooltipContent {
                text: FormatString::new(tf).render(&args),
                markup: true,
            }
        })
        .filter(|t| !t.text.is_empty());
    Content {
        visible: !format.is_empty() && !text.is_empty(),
        text,
        markup: true,
        tooltip,
        classes: vec![state.to_string()],
        ..Default::default()
    }
}

pub fn create(config: &Value) -> Box<dyn Module> {
    Box::new(Bluetooth(Config::from_config(config)))
}

struct Bluetooth(Config);

impl Module for Bluetooth {
    fn run(self: Box<Self>, mut ctx: Ctx) -> BoxFuture {
        Box::pin(async move {
            let cfg = self.0;
            let mut st = LabelState::default();
            let sub = provider(cfg.interval);
            let mut rx = sub.rx.clone();
            loop {
                ctx.publish(render(&cfg, &st, &rx.borrow_and_update()));
                tokio::select! {
                    r = rx.changed() => if r.is_err() { return },
                    cmd = ctx.commands.recv() => match cmd {
                        None => return,
                        Some(Command::Event { name, .. }) => {
                            st.handle_event(&cfg.label, &name);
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
    use noren_macos::bluetooth::Controller;
    use serde_json::json;

    fn snap(powered: bool, devices: Vec<Device>) -> Snapshot {
        Snapshot {
            controller: Some(Controller {
                powered,
                address: "aa:bb:cc:dd:ee:ff".into(),
                alias: "Mac".into(),
            }),
            devices,
        }
    }

    fn dev(alias: &str, connected: bool, battery: Option<u8>) -> Device {
        Device {
            alias: alias.into(),
            address: format!("00:00:00:00:00:{:02x}", alias.len()),
            connected,
            battery,
            battery_peripheral: None,
        }
    }

    fn show(c: Value, s: &Snapshot) -> Content {
        render(&Config::from_config(&c), &LabelState::default(), s)
    }

    #[test]
    fn states_and_classes() {
        let none = Snapshot::default();
        let c = show(json!({}), &none);
        assert_eq!(
            (c.text.as_str(), c.classes[0].as_str()),
            (" no-controller", "no-controller")
        );
        assert_eq!(show(json!({}), &snap(false, vec![])).classes, ["off"]);
        assert_eq!(
            show(json!({}), &snap(true, vec![dev("Mouse", false, None)])).classes,
            ["on"]
        );
        let c = show(
            json!({"format-connected": "{device_alias} ({num_connections})"}),
            &snap(
                true,
                vec![dev("Mouse", true, None), dev("Keys & Co", true, None)],
            ),
        );
        assert_eq!(c.classes, ["connected"]);
        // The last connected device is focused; aliases are escaped.
        assert_eq!(c.text, "Keys &amp; Co (2)");
        // An empty format hides it.
        assert!(!show(json!({"format-off": ""}), &snap(false, vec![])).visible);
    }

    #[test]
    fn preference_battery_and_enumerate() {
        let s = snap(
            true,
            vec![
                dev("AirPods", true, Some(80)),
                dev("Keyboard", true, None),
                dev("Old", false, Some(10)),
            ],
        );
        let c = show(
            json!({
                "format-device-preference": ["AirPods"],
                "format-connected": "{device_alias}",
                "format-connected-battery": "{icon} {device_alias} {device_battery_percentage}%",
                "format-icons": ["low", "mid", "full"],
                "tooltip-format-connected": "{controller_alias}\n{device_enumerate}",
                "tooltip-format-enumerate-connected": "· {device_alias}",
                "tooltip-format-enumerate-connected-battery": "· {device_alias} {device_battery_percentage}%"
            }),
            &s,
        );
        // waybar: 80 / (100 / 3) = 2 → the third icon.
        assert_eq!(c.text, "full AirPods 80%");
        assert_eq!(c.tooltip.unwrap().text, "Mac\n· AirPods 80%\n· Keyboard");
        // Without the preference the last connected one (no battery) is shown.
        let c = show(
            json!({"format-connected": "{device_alias}", "format-connected-battery": "B"}),
            &s,
        );
        assert_eq!(c.text, "Keyboard");
    }

    #[test]
    fn icons_by_state() {
        let c = show(
            json!({"format": "{icon}", "format-icons": {"on": "ON", "off": "OFF", "default": "?"}}),
            &snap(false, vec![]),
        );
        assert_eq!(c.text, "OFF");
    }
}
