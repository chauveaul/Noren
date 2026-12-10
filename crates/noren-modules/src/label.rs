//! The options every label module shares, with waybar's `ALabel` / `AModule` semantics
//! (NORE-227). Formats are parsed once, when the module is created (NORE-224).
//!
//! - **Format resolution** (NORE-228): `format-<status>-<state>`, then `format-<status>`, then
//!   `format-<state>`, then `format`; `format-alt` replaces the result while toggled.
//! - **`format-alt`** (NORE-229) toggles on `format-alt-click` (default: left click).
//! - **`format-icons`** (NORE-230): a string, an array bucketed by percentage with waybar's
//!   integer arithmetic, or an object keyed by alt (`default` otherwise).
//! - **`states`** (NORE-231): thresholds → one class, ascending or descending per module.
//! - **Tooltips** (NORE-232): `tooltip` (default true), `tooltip-format`,
//!   `tooltip-format-<status>`.
//! - **`escape`**, empty-format hiding (NORE-234) and **`on-update`** (NORE-235).

use std::collections::HashMap;

use noren_format::markup;
use noren_format::{Args, FormatString};
use serde_json::Value;

use crate::runtime::{Content, TooltipContent};

/// The `states` thresholds, sorted the way waybar sorts them for the module's direction.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct States {
    states: Vec<(String, f64)>,
    lesser: bool,
}

impl States {
    /// `lesser`: a state applies when the value is at or *below* its threshold (battery);
    /// otherwise at or above (cpu, memory).
    pub fn from_config(config: &Value, lesser: bool) -> Self {
        let mut states: Vec<(String, f64)> = config
            .get("states")
            .and_then(Value::as_object)
            .map(|m| {
                m.iter()
                    .filter_map(|(k, v)| v.as_f64().filter(|n| *n >= 0.0).map(|n| (k.clone(), n)))
                    .collect()
            })
            .unwrap_or_default();
        // waybar sorts so the first match is the most severe: ascending for lesser,
        // descending otherwise. The sort is stable, so equal thresholds keep config order.
        if lesser {
            states.sort_by(|a, b| a.1.total_cmp(&b.1));
        } else {
            states.sort_by(|a, b| b.1.total_cmp(&a.1));
        }
        States { states, lesser }
    }

    /// The state that applies to `value`, if any.
    pub fn state(&self, value: f64) -> Option<&str> {
        self.states
            .iter()
            .find(|(_, t)| {
                if self.lesser {
                    value <= *t
                } else {
                    value >= *t
                }
            })
            .map(|(n, _)| n.as_str())
    }

    pub fn is_empty(&self) -> bool {
        self.states.is_empty()
    }
}

/// `format-icons`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Icons(Value);

impl Icons {
    pub fn from_config(config: &Value) -> Self {
        Icons(config.get("format-icons").cloned().unwrap_or(Value::Null))
    }

    /// waybar's `getIcon(percentage, alt, max)`: an object picks `alt` (else `default`), an
    /// array picks `percentage / (max / len)` with integer division, clamped.
    pub fn get(&self, percentage: Option<f64>, alt: Option<&str>, max: u32) -> String {
        self.get_any(percentage, alt.into_iter(), max)
    }

    /// The several-alts overload: the first alt present in the object wins.
    pub fn get_any<'a>(
        &self,
        percentage: Option<f64>,
        alts: impl Iterator<Item = &'a str>,
        max: u32,
    ) -> String {
        let mut icons = &self.0;
        if icons.is_object() {
            let mut picked = None;
            for alt in alts {
                if let Some(v) = icons.get(alt).filter(|v| v.is_string() || v.is_array()) {
                    picked = Some(v);
                    break;
                }
            }
            icons = picked.unwrap_or(&icons["default"]);
        }
        if let Some(list) = icons.as_array() {
            if list.is_empty() {
                return String::new();
            }
            let size = list.len() as u32;
            let max = if max == 0 { 100 } else { max };
            let pct = percentage.unwrap_or(0.0).clamp(0.0, u16::MAX as f64) as u32;
            let step = (max / size).max(1);
            let idx = (pct / step).min(size - 1);
            icons = &list[idx as usize];
        }
        icons.as_str().unwrap_or_default().to_owned()
    }

    pub fn is_set(&self) -> bool {
        !self.0.is_null()
    }
}

/// A mouse button as waybar numbers them (GTK): 1 left, 2 middle, 3 right, 8 back, 9 forward.
pub fn button_suffix(button: u8) -> Option<&'static str> {
    match button {
        1 => Some(""),
        2 => Some("-middle"),
        3 => Some("-right"),
        8 => Some("-backward"),
        9 => Some("-forward"),
        _ => None,
    }
}

/// The waybar event name for a click: `on-click`, `on-double-click-right`,
/// `on-click-middle-release`, … (NORE-238).
pub fn click_event(button: u8, count: u8, release: bool) -> Option<String> {
    let suffix = button_suffix(button)?;
    Some(match (release, count) {
        (true, _) => format!("on-click{suffix}-release"),
        (false, 2) => format!("on-double-click{suffix}"),
        (false, 3) => format!("on-triple-click{suffix}"),
        (false, _) => format!("on-click{suffix}"),
    })
}

/// The common options of a label module.
#[derive(Debug, Clone)]
pub struct LabelConfig {
    formats: HashMap<String, FormatString>,
    format: FormatString,
    alt: Option<FormatString>,
    /// The event that toggles `format-alt`.
    alt_event: String,
    pub icons: Icons,
    pub states: States,
    pub tooltip: bool,
    tooltip_format: Option<FormatString>,
    tooltip_formats: HashMap<String, FormatString>,
    pub escape: bool,
    pub on_update: Option<String>,
}

fn alt_event(config: &Value) -> String {
    match config.get("format-alt-click") {
        Some(Value::Number(n)) => n
            .as_u64()
            .and_then(|b| click_event(b as u8, 1, false))
            .unwrap_or_else(|| "on-click".into()),
        // Some configs write the event name: "click-right", "on-click-right".
        Some(Value::String(s)) => {
            let s = s.strip_prefix("on-").unwrap_or(s);
            format!("on-{s}")
        }
        _ => "on-click".into(),
    }
}

impl LabelConfig {
    /// Reads the common options. `default_format` is the module's default `format`;
    /// `lesser` the direction of its `states`.
    pub fn from_config(config: &Value, default_format: &str, lesser: bool) -> Self {
        let mut formats = HashMap::new();
        let mut tooltip_formats = HashMap::new();
        if let Some(obj) = config.as_object() {
            for (k, v) in obj {
                let Some(s) = v.as_str() else { continue };
                if let Some(rest) = k.strip_prefix("tooltip-format-") {
                    tooltip_formats.insert(rest.to_string(), FormatString::new(s));
                } else if let Some(rest) = k.strip_prefix("format-") {
                    if !matches!(rest, "alt" | "alt-click" | "icons") {
                        formats.insert(rest.to_string(), FormatString::new(s));
                    }
                }
            }
        }
        let s = |k: &str| config.get(k).and_then(Value::as_str);
        LabelConfig {
            formats,
            format: FormatString::new(s("format").unwrap_or(default_format)),
            alt: s("format-alt").map(FormatString::new),
            alt_event: alt_event(config),
            icons: Icons::from_config(config),
            states: States::from_config(config, lesser),
            tooltip: config
                .get("tooltip")
                .and_then(Value::as_bool)
                .unwrap_or(true),
            tooltip_format: s("tooltip-format").map(FormatString::new),
            tooltip_formats,
            escape: config
                .get("escape")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            on_update: s("on-update").map(str::to_owned),
        }
    }

    /// The format to render (NORE-228).
    pub fn format(&self, status: Option<&str>, state: Option<&str>, alt: bool) -> &FormatString {
        if alt {
            if let Some(f) = &self.alt {
                return f;
            }
        }
        let get = |k: String| self.formats.get(&k);
        if let (Some(st), Some(state)) = (status, state) {
            if let Some(f) = get(format!("{st}-{state}")) {
                return f;
            }
        }
        status
            .and_then(|st| get(st.to_string()))
            .or_else(|| state.and_then(|s| get(s.to_string())))
            .unwrap_or(&self.format)
    }

    /// The tooltip format: `tooltip-format-<status>` before `tooltip-format`.
    pub fn tooltip_format(&self, status: Option<&str>) -> Option<&FormatString> {
        status
            .and_then(|s| self.tooltip_formats.get(s))
            .or(self.tooltip_format.as_ref())
    }

    pub fn has_alt(&self) -> bool {
        self.alt.is_some()
    }

    /// Whether `event` toggles `format-alt`.
    pub fn toggles_alt(&self, event: &str) -> bool {
        self.alt.is_some() && event == self.alt_event
    }
}

/// What a module knows at one update, rendered through a [`LabelConfig`].
#[derive(Debug, Clone, Default)]
pub struct LabelState {
    /// `format-alt` toggled on.
    pub alt: bool,
}

/// One render's inputs.
#[derive(Debug, Default)]
pub struct Render<'a> {
    pub args: Args<'a>,
    /// The module's status (`charging`, `wifi`, `muted`): picks `format-<status>` and adds a
    /// class.
    pub status: Option<&'a str>,
    /// The value `states` thresholds compare against.
    pub state_value: Option<f64>,
    /// Extra classes.
    pub classes: Vec<String>,
    /// The tooltip when no `tooltip-format` is set: `None` uses the label text.
    pub default_tooltip: Option<String>,
}

impl LabelState {
    /// Handles an event the host forwarded; true if the label changed (an alt toggle).
    pub fn handle_event(&mut self, cfg: &LabelConfig, event: &str) -> bool {
        if cfg.toggles_alt(event) {
            self.alt = !self.alt;
            return true;
        }
        false
    }

    /// Renders the label: picks the format, formats it, applies states and tooltip. An empty
    /// result hides the module (NORE-234).
    pub fn render(&self, cfg: &LabelConfig, r: Render) -> Content {
        let state = r.state_value.and_then(|v| cfg.states.state(v));
        let format = cfg.format(r.status, state, self.alt);
        let text = format.render(&r.args);
        let mut classes = r.classes;
        if let Some(st) = r.status {
            classes.push(st.to_string());
        }
        if let Some(s) = state {
            classes.push(s.to_string());
        }
        let tooltip = cfg.tooltip.then(|| {
            let text = match cfg.tooltip_format(r.status) {
                Some(f) => f.render(&r.args),
                None => r.default_tooltip.clone().unwrap_or_else(|| text.clone()),
            };
            TooltipContent { text, markup: true }
        });
        let tooltip = tooltip.filter(|t| !t.text.is_empty());
        if let Some(cmd) = &cfg.on_update {
            crate::exec::spawn_detached(cmd, &[]);
        }
        Content {
            visible: !text.is_empty(),
            text,
            markup: true,
            tooltip,
            classes,
            bar_classes: vec![],
            value: None,
            ..Default::default()
        }
    }
}

/// Escapes text a module inserts into markup when `escape` is set.
pub fn maybe_escape(cfg: &LabelConfig, s: &str) -> String {
    if cfg.escape {
        markup::escape(s)
    } else {
        s.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn states_sort_and_pick() {
        let cfg = json!({"states": {"warning": 30, "critical": 15, "good": 95, "bad": "x"}});
        let battery = States::from_config(&cfg, true);
        assert_eq!(battery.state(10.0), Some("critical"));
        assert_eq!(battery.state(15.0), Some("critical"));
        assert_eq!(battery.state(20.0), Some("warning"));
        assert_eq!(battery.state(90.0), Some("good"), "lesser: 90 <= 95");
        assert_eq!(battery.state(99.0), None);
        let cpu = States::from_config(&json!({"states": {"warning": 70, "critical": 90}}), false);
        assert_eq!(cpu.state(95.0), Some("critical"));
        assert_eq!(cpu.state(75.0), Some("warning"));
        assert_eq!(cpu.state(10.0), None);
        assert!(States::from_config(&json!({}), false).is_empty());
    }

    #[test]
    fn icons_match_waybar_buckets() {
        let five = Icons::from_config(&json!({"format-icons": ["a", "b", "c", "d", "e"]}));
        let got: String = [0.0, 19.0, 20.0, 39.0, 40.0, 79.0, 80.0, 100.0]
            .iter()
            .map(|p| five.get(Some(*p), None, 100))
            .collect();
        assert_eq!(got, "aabbcdee");
        // 3 icons: 100 / 3 = 33 per step, so 99 → 3 → clamped to the last.
        let three = Icons::from_config(&json!({"format-icons": ["x", "y", "z"]}));
        assert_eq!(three.get(Some(32.0), None, 100), "x");
        assert_eq!(three.get(Some(33.0), None, 100), "y");
        assert_eq!(three.get(Some(66.0), None, 100), "z");
        assert_eq!(three.get(Some(150.0), None, 100), "z");
        let obj = Icons::from_config(&json!({"format-icons": {
            "default": ["lo", "hi"], "headphone": "🎧", "muted": ["m1", "m2"]}}));
        assert_eq!(obj.get(Some(80.0), Some("headphone"), 100), "🎧");
        assert_eq!(obj.get(Some(80.0), Some("speaker"), 100), "hi");
        assert_eq!(obj.get(Some(10.0), Some("muted"), 100), "m1");
        assert_eq!(
            obj.get_any(Some(10.0), ["nope", "muted"].into_iter(), 100),
            "m1"
        );
        assert_eq!(
            Icons::from_config(&json!({"format-icons": "★"})).get(None, None, 100),
            "★"
        );
        assert_eq!(Icons::from_config(&json!({})).get(Some(5.0), None, 100), "");
    }

    #[test]
    fn click_event_names() {
        assert_eq!(click_event(1, 1, false).unwrap(), "on-click");
        assert_eq!(click_event(3, 1, false).unwrap(), "on-click-right");
        assert_eq!(click_event(2, 2, false).unwrap(), "on-double-click-middle");
        assert_eq!(click_event(1, 3, false).unwrap(), "on-triple-click");
        assert_eq!(click_event(8, 1, false).unwrap(), "on-click-backward");
        assert_eq!(click_event(9, 1, true).unwrap(), "on-click-forward-release");
        assert!(click_event(6, 1, false).is_none());
    }

    #[test]
    fn format_resolution_order() {
        let cfg = LabelConfig::from_config(
            &json!({
                "format": "F", "format-charging": "C", "format-warning": "W",
                "format-charging-critical": "CC", "format-alt": "ALT",
                "format-icons": ["i"], "format-alt-click": "click-right"
            }),
            "default",
            true,
        );
        let f = |st, s, alt| cfg.format(st, s, alt).source().to_string();
        assert_eq!(f(Some("charging"), Some("critical"), false), "CC");
        assert_eq!(f(Some("charging"), Some("warning"), false), "C");
        assert_eq!(f(Some("discharging"), Some("warning"), false), "W");
        assert_eq!(f(None, None, false), "F");
        assert_eq!(f(Some("charging"), None, true), "ALT");
        assert!(cfg.toggles_alt("on-click-right") && !cfg.toggles_alt("on-click"));
        let d = LabelConfig::from_config(
            &json!({"format-alt": "x", "format-alt-click": 2}),
            "{}",
            false,
        );
        assert!(d.toggles_alt("on-click-middle"));
        let d = LabelConfig::from_config(&json!({"format-alt": "x"}), "{}", false);
        assert!(d.toggles_alt("on-click"));
        assert_eq!(
            LabelConfig::from_config(&json!({}), "D", false)
                .format(None, None, true)
                .source(),
            "D"
        );
    }

    #[test]
    fn render_states_tooltips_and_hiding() {
        let cfg = LabelConfig::from_config(
            &json!({
                "format": "{capacity}%", "format-critical": "!{capacity}%",
                "states": {"critical": 15}, "tooltip-format": "cap {capacity}",
                "tooltip-format-charging": "charging {capacity}"
            }),
            "{}",
            true,
        );
        let st = LabelState::default();
        let c = st.render(
            &cfg,
            Render {
                args: Args::new().arg("capacity", 10),
                state_value: Some(10.0),
                ..Default::default()
            },
        );
        assert_eq!(c.text, "!10%");
        assert_eq!(c.classes, ["critical"]);
        assert_eq!(c.tooltip.unwrap().text, "cap 10");
        let c = st.render(
            &cfg,
            Render {
                args: Args::new().arg("capacity", 50),
                status: Some("charging"),
                state_value: Some(50.0),
                ..Default::default()
            },
        );
        assert_eq!(c.classes, ["charging"]);
        assert_eq!(c.tooltip.unwrap().text, "charging 50");
        assert!(c.visible);

        let empty = LabelConfig::from_config(&json!({"format": "", "tooltip": false}), "{}", false);
        let c = st.render(&empty, Render::default());
        assert!(!c.visible && c.tooltip.is_none());

        let mut st = LabelState::default();
        let alt = LabelConfig::from_config(&json!({"format": "a", "format-alt": "b"}), "", false);
        assert!(st.handle_event(&alt, "on-click"));
        assert_eq!(st.render(&alt, Render::default()).text, "b");
        assert!(!st.handle_event(&alt, "on-click-right"));
    }

    #[test]
    fn escaping() {
        let cfg = LabelConfig::from_config(&json!({"escape": true}), "{}", false);
        assert_eq!(maybe_escape(&cfg, "a<b>&"), "a&lt;b&gt;&amp;");
        let cfg = LabelConfig::from_config(&json!({}), "{}", false);
        assert_eq!(maybe_escape(&cfg, "a<b>"), "a<b>");
    }
}
