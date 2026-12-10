//! Which bars go on which displays: waybar's `output` and `output-dimensions` keys (NORE-67),
//! and the names macOS displays answer to (NORE-71, NORE-72).
//!
//! waybar matches `output` against a Wayland output's *name* (connector, `eDP-1`) and
//! *identifier* (description, `Dell Inc. DELL U2720Q ABC123`). On macOS a display answers to:
//!
//! - its connector name: makiwm's name for it when makiwm runs, else a synthesized one
//!   (`eDP-1` for the built-in panel, then `DP-1`, `DP-2`… for externals, left to right);
//! - its localized name (`DELL U2720Q`), also with spaces as dashes (`DELL-U2720Q`), the form
//!   used as a CSS class;
//! - its UUID.
//!
//! Two identical monitors share a localized name. [`assign_names`] numbers them
//! `DELL U2720Q (1)`, `(2)` left to right, as System Settings does.

use serde_json::Value;

use crate::geometry::Display;

/// The names one display answers to, in [`is_valid_output`] terms.
#[derive(Clone, Debug, PartialEq)]
pub struct OutputNames {
    pub connector: String,
    pub name: String,
    pub uuid: String,
    pub width: f64,
    pub height: f64,
}

impl OutputNames {
    pub fn of(d: &Display) -> OutputNames {
        OutputNames {
            connector: d.connector.clone(),
            name: d.name.clone(),
            uuid: d.uuid.clone(),
            width: d.frame.w,
            height: d.frame.h,
        }
    }

    fn matches(&self, pattern: &str) -> bool {
        pattern == self.connector
            || pattern == self.name
            || pattern == css_class_name(&self.name)
            || pattern.eq_ignore_ascii_case(&self.uuid)
    }
}

/// The display's name as a CSS class: runs of characters that can't appear in a class become
/// one `-`, trimmed at the ends (`DELL U2720Q (2)` → `DELL-U2720Q-2`).
pub fn css_class_name(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        if c.is_alphanumeric() || c == '_' {
            out.push(c);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_string()
}

/// Fill in connector names and disambiguate duplicate localized names (NORE-71/72).
/// `makiwm` maps a display UUID or localized name to makiwm's output name, when makiwm runs.
pub fn assign_names(displays: &mut [Display], makiwm: &dyn Fn(&Display) -> Option<String>) {
    // Left to right, then top to bottom: stable across reboots for a fixed desk layout.
    let mut order: Vec<usize> = (0..displays.len()).collect();
    order.sort_by(|&a, &b| {
        let (fa, fb) = (displays[a].frame, displays[b].frame);
        fa.x.total_cmp(&fb.x)
            .then(fa.y.total_cmp(&fb.y))
            .then(displays[a].id.cmp(&displays[b].id))
    });
    let mut dp = 0;
    for &i in &order {
        displays[i].connector = match makiwm(&displays[i]) {
            Some(n) => n,
            None if displays[i].builtin => "eDP-1".into(),
            None => {
                dp += 1;
                format!("DP-{dp}")
            }
        };
    }
    for &i in &order {
        let name = displays[i].name.clone();
        let same: Vec<usize> = order
            .iter()
            .copied()
            .filter(|&j| displays[j].name == name)
            .collect();
        if same.len() > 1 {
            for (n, j) in same.into_iter().enumerate() {
                displays[j].name = format!("{name} ({})", n + 1);
            }
        }
    }
}

/// waybar's `isValidOutput` (src/config.cpp), verbatim semantics:
///
/// - `output` as an array: entries are tried in order. `!name` excludes the display and stops
///   the search, `name` includes it, and an entry starting with `*` includes everything
///   after the exclusions before it. No match means excluded.
/// - `output` as a string: `name` or `!name`.
/// - `$VAR` is replaced by the environment variable's value.
/// - With no `output`, `output-dimensions` entries (`"width > 2000"`, `"height < 1200"`)
///   filter by size.
pub fn is_valid_output(
    config: &Value,
    out: &OutputNames,
    env: &dyn Fn(&str) -> Option<String>,
    warnings: &mut Vec<String>,
) -> bool {
    let mut matches = |pattern: &str| -> bool {
        if let Some(var) = pattern.strip_prefix('$') {
            match env(var) {
                Some(v) => return out.matches(&v),
                None => warnings.push(format!(
                    "the environment variable in output {pattern:?} is not set"
                )),
            }
        }
        out.matches(pattern)
    };
    match config.get("output") {
        Some(Value::Array(list)) => {
            for entry in list.iter().filter_map(Value::as_str) {
                if let Some(excluded) = entry.strip_prefix('!') {
                    if matches(excluded) {
                        return false;
                    }
                    continue;
                }
                if matches(entry) || entry.starts_with('*') {
                    return true;
                }
            }
            return false;
        }
        Some(Value::String(s)) if !s.is_empty() => {
            return match s.strip_prefix('!') {
                Some(excluded) => !matches(excluded),
                None => matches(s),
            };
        }
        _ => {}
    }
    let dims = match config.get("output-dimensions") {
        Some(Value::String(s)) => vec![s.as_str()],
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).collect(),
        _ => vec![],
    };
    for entry in dims {
        let parts: Vec<&str> = entry.split(' ').collect();
        let [dimension, comparator, value] = parts[..] else {
            warnings.push(format!("ignoring malformed output-dimensions entry {entry:?} (expected '<dimension> <comparator> <value>')"));
            continue;
        };
        let Ok(value) = value.parse::<i64>() else {
            warnings.push(format!(
                "ignoring output-dimensions entry with non-integer value: {entry:?}"
            ));
            continue;
        };
        let actual = match dimension {
            "width" => out.width,
            "height" => out.height,
            _ => continue,
        } as i64;
        if (comparator == "<" && actual >= value) || (comparator == ">" && actual <= value) {
            return false;
        }
    }
    true
}

/// waybar's `getOutputConfigs`: the bar configs (a top-level object, or each object of a
/// top-level array) that apply to a display.
pub fn configs_for<'a>(
    config: &'a Value,
    out: &OutputNames,
    env: &dyn Fn(&str) -> Option<String>,
    warnings: &mut Vec<String>,
) -> Vec<&'a Value> {
    match config {
        Value::Array(bars) => bars
            .iter()
            .filter(|b| b.is_object() && is_valid_output(b, out, env, warnings))
            .collect(),
        other if is_valid_output(other, out, env, warnings) => vec![other],
        _ => vec![],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Rect;
    use serde_json::json;

    fn disp(id: u32, name: &str, x: f64, builtin: bool) -> Display {
        Display {
            id,
            uuid: format!("UUID-{id}"),
            name: name.into(),
            connector: String::new(),
            frame: Rect::new(
                x,
                0.0,
                if builtin { 1800.0 } else { 2560.0 },
                if builtin { 1169.0 } else { 1440.0 },
            ),
            visible_frame: Rect::default(),
            scale: 2.0,
            builtin,
            notch: None,
        }
    }

    fn names() -> Vec<OutputNames> {
        let mut d = vec![
            disp(7, "DELL U2720Q", 4360.0, false),
            disp(1, "Built-in Retina Display", 0.0, true),
            disp(5, "DELL U2720Q", 1800.0, false),
        ];
        assign_names(&mut d, &|_| None);
        d.iter().map(OutputNames::of).collect()
    }

    fn valid(config: serde_json::Value, out: &OutputNames) -> bool {
        is_valid_output(
            &config,
            out,
            &|v| (v == "MAIN").then(|| "DP-2".to_string()),
            &mut vec![],
        )
    }

    #[test]
    fn naming() {
        let n = names();
        assert_eq!(
            (n[1].connector.as_str(), n[1].name.as_str()),
            ("eDP-1", "Built-in Retina Display")
        );
        assert_eq!(
            (n[2].connector.as_str(), n[2].name.as_str()),
            ("DP-1", "DELL U2720Q (1)")
        );
        assert_eq!(
            (n[0].connector.as_str(), n[0].name.as_str()),
            ("DP-2", "DELL U2720Q (2)")
        );
        assert_eq!(css_class_name("DELL U2720Q (2)"), "DELL-U2720Q-2");
        let mut d = vec![disp(1, "Built-in Retina Display", 0.0, true)];
        assign_names(&mut d, &|_| Some("eDP-1-maki".into()));
        assert_eq!(d[0].connector, "eDP-1-maki");
    }

    // NORE-458: names after unplugging, in clamshell (externals only) and after replugging.
    #[test]
    fn hotplug_keeps_names_stable() {
        let names = |ds: &mut Vec<Display>| {
            assign_names(ds, &|_| None);
            let mut v: Vec<(String, String)> = ds
                .iter()
                .map(|d| (d.connector.clone(), d.name.clone()))
                .collect();
            v.sort();
            v
        };
        let desk = || {
            vec![
                disp(1, "Built-in Retina Display", 0.0, true),
                disp(2, "DELL U2720Q", 1800.0, false),
                disp(3, "LG UltraFine", 4360.0, false),
            ]
        };
        let full = names(&mut desk());
        assert!(full.contains(&("eDP-1".into(), "Built-in Retina Display".into())));
        // Unplug the LG: the others keep their names.
        let mut two = desk();
        two.pop();
        let two = names(&mut two);
        assert!(two.iter().all(|n| full.contains(n)), "{two:?} vs {full:?}");
        // Clamshell: the lid closes, the built-in panel goes away.
        let mut shut: Vec<Display> = desk().into_iter().filter(|d| !d.builtin).collect();
        let shut = names(&mut shut);
        assert_eq!(shut.len(), 2);
        assert!(shut.iter().all(|(c, _)| c.starts_with("DP-")), "{shut:?}");
        assert!(
            shut.iter().all(|n| full.contains(n)),
            "{shut:?} vs {full:?}"
        );
        // Back to the full desk: the same names as before.
        assert_eq!(names(&mut desk()), full);
    }

    #[test]
    fn waybar_output_semantics() {
        let n = names();
        let (dell2, builtin, dell1) = (&n[0], &n[1], &n[2]);
        assert!(valid(json!({}), builtin), "no output key: every display");
        assert!(valid(json!({"output": "eDP-1"}), builtin));
        assert!(!valid(json!({"output": "eDP-1"}), dell1));
        assert!(
            valid(json!({"output": "Built-in-Retina-Display"}), builtin),
            "CSS-class form"
        );
        assert!(
            valid(json!({"output": "uuid-1"}), builtin),
            "UUID, case-insensitive"
        );
        assert!(valid(json!({"output": "!eDP-1"}), dell1));
        assert!(!valid(json!({"output": "!eDP-1"}), builtin));
        assert!(valid(json!({"output": ["DP-1", "DP-2"]}), dell2));
        assert!(!valid(json!({"output": ["DP-1"]}), dell2));
        assert!(valid(json!({"output": ["!eDP-1", "*"]}), dell1));
        assert!(!valid(json!({"output": ["!eDP-1", "*"]}), builtin));
        assert!(
            valid(json!({"output": ["*", "!eDP-1"]}), builtin),
            "`*` before the exclusion wins, as in waybar"
        );
        assert!(valid(json!({"output": "$MAIN"}), dell2));
        assert!(
            valid(json!({"output": ""}), dell2),
            "empty string: no filter"
        );
    }

    #[test]
    fn dimensions_and_configs() {
        let n = names();
        assert!(valid(json!({"output-dimensions": "width > 2000"}), &n[0]));
        assert!(!valid(
            json!({"output-dimensions": ["width > 2000"]}),
            &n[1]
        ));
        assert!(valid(
            json!({"output-dimensions": ["height < 1200"]}),
            &n[1]
        ));
        let mut w = vec![];
        assert!(is_valid_output(
            &json!({"output-dimensions": ["width>2000", "width > x"]}),
            &n[1],
            &|_| None,
            &mut w
        ));
        assert_eq!(w.len(), 2);
        let cfg =
            json!([{"output": "eDP-1", "name": "laptop"}, {"output": "!eDP-1", "name": "ext"}, 3]);
        let names = |o: &OutputNames| -> Vec<String> {
            configs_for(&cfg, o, &|_| None, &mut vec![])
                .iter()
                .map(|c| c["name"].as_str().unwrap().to_string())
                .collect()
        };
        assert_eq!(names(&n[1]), ["laptop"]);
        assert_eq!(names(&n[0]), ["ext"]);
    }
}
