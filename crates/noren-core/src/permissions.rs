//! Which modules need which macOS permission (NORE-110), and how to fix a missing one
//! (NORE-113). Platform-free: the state queries live in `noren_macos::permissions`.

use std::collections::BTreeSet;

use serde_json::Value;

/// A TCC permission some module needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Permission {
    Accessibility,
    ScreenRecording,
    SystemAudio,
    Location,
    Bluetooth,
}

impl Permission {
    pub const ALL: [Permission; 5] = [
        Permission::Accessibility,
        Permission::ScreenRecording,
        Permission::SystemAudio,
        Permission::Location,
        Permission::Bluetooth,
    ];

    /// The name `noren permissions open <name>` takes.
    pub fn name(self) -> &'static str {
        match self {
            Permission::Accessibility => "accessibility",
            Permission::ScreenRecording => "screen-recording",
            Permission::SystemAudio => "system-audio",
            Permission::Location => "location",
            Permission::Bluetooth => "bluetooth",
        }
    }

    pub fn parse(s: &str) -> Option<Permission> {
        Permission::ALL.into_iter().find(|p| p.name() == s)
    }

    /// Its name as System Settings shows it, localized (NORE-486).
    pub fn title(self) -> String {
        crate::i18n::tr(&format!("perm-{}", self.name()), &[])
    }

    /// Where System Settings lists it, localized.
    pub fn pane(self) -> String {
        let id = match self {
            Permission::SystemAudio => "pane-screen-recording".to_string(),
            p => format!("pane-{}", p.name()),
        };
        crate::i18n::tr(&id, &[])
    }

    /// The System Settings deep link to that pane.
    pub fn settings_url(self) -> &'static str {
        match self {
            Permission::Accessibility => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility"
            }
            Permission::ScreenRecording => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture"
            }
            Permission::SystemAudio => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_AudioCapture"
            }
            Permission::Location => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_LocationServices"
            }
            Permission::Bluetooth => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_Bluetooth"
            }
        }
    }

    /// macOS asks only apps whose Info.plist explains the use: these work from Noren.app, not
    /// from a bare `noren` binary.
    pub fn needs_bundle(self) -> bool {
        matches!(
            self,
            Permission::SystemAudio | Permission::Location | Permission::Bluetooth
        )
    }

    /// The fix, as a module's tooltip shows it (NORE-112).
    pub fn hint(self) -> String {
        crate::i18n::tr(
            "permission-hint",
            &[
                ("permission", &self.title()),
                ("pane", &self.pane()),
                ("name", self.name()),
            ],
        )
    }
}

/// One module's use of a permission.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Need {
    pub permission: Permission,
    /// What it gives the module: a message id (`why-…`); [`Need::reason`] is the text.
    pub why: &'static str,
    /// Without it the module hides (`true`) or degrades (`false`).
    pub required: bool,
}

impl Need {
    /// What it gives the module, localized.
    pub fn reason(&self) -> String {
        crate::i18n::tr(self.why, &[])
    }
}

/// What a module of `kind` (`tray`, `network#wifi` → `network`) with `config` needs.
pub fn needs(kind: &str, config: &Value) -> Vec<Need> {
    let kind = kind.split('#').next().unwrap_or(kind);
    let need = |permission, why, required| Need {
        permission,
        why,
        required,
    };
    match kind {
        "tray" => {
            let mut v = vec![need(Permission::Accessibility, "why-tray-list", true)];
            if config.get("icons").and_then(Value::as_bool) != Some(false) {
                v.push(need(Permission::ScreenRecording, "why-tray-icons", false));
            }
            v
        }
        "macos/window" => vec![need(Permission::Accessibility, "why-window-title", false)],
        "network" => vec![need(Permission::Location, "why-wifi", false)],
        "bluetooth" => vec![need(Permission::Bluetooth, "why-bluetooth", true)],
        "upower" => vec![need(Permission::Bluetooth, "why-upower", false)],
        "cava" => vec![need(Permission::SystemAudio, "why-cava", true)],
        _ => vec![],
    }
}

/// The module references in a bar, groups included (bounded depth).
pub fn module_refs(bar: &Value) -> BTreeSet<String> {
    let mut refs = BTreeSet::new();
    let mut queue: Vec<(Value, usize)> = ["modules-left", "modules-center", "modules-right"]
        .iter()
        .filter_map(|k| bar.get(*k).cloned())
        .map(|v| (v, 0))
        .collect();
    while let Some((list, depth)) = queue.pop() {
        for name in list
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            if refs.insert(name.to_string()) && depth < 8 && name.starts_with("group/") {
                if let Some(children) = bar.get(name).and_then(|g| g.get("modules")) {
                    queue.push((children.clone(), depth + 1));
                }
            }
        }
    }
    refs
}

/// Every permission a whole config (one bar or an array of bars) uses, with the module
/// instances that use it, in [`Permission::ALL`] order.
pub fn used(config: &Value) -> Vec<(Permission, Vec<(String, Need)>)> {
    let bars: Vec<&Value> = match config {
        Value::Array(a) => a.iter().collect(),
        v => vec![v],
    };
    let mut out: Vec<(Permission, Vec<(String, Need)>)> = vec![];
    for bar in bars {
        for name in module_refs(bar) {
            let cfg = bar.get(&name).cloned().unwrap_or(Value::Null);
            for need in needs(&name, &cfg) {
                let i = match out.iter().position(|(p, _)| *p == need.permission) {
                    Some(i) => i,
                    None => {
                        out.push((need.permission, vec![]));
                        out.len() - 1
                    }
                };
                if !out[i].1.iter().any(|(n, _)| *n == name) {
                    out[i].1.push((name.clone(), need));
                }
            }
        }
    }
    out.sort_by_key(|(p, _)| Permission::ALL.iter().position(|q| q == p));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn names_round_trip_and_links_point_at_privacy() {
        for p in Permission::ALL {
            assert_eq!(Permission::parse(p.name()), Some(p));
            assert!(p.settings_url().contains("Privacy_"));
            assert!(p.hint().contains(p.name()));
        }
        assert_eq!(Permission::parse("camera"), None);
    }

    #[test]
    fn config_maps_to_permissions() {
        let cfg = json!([{
            "modules-left": ["group/g", "clock"],
            "modules-right": ["tray", "network#wifi"],
            "group/g": {"modules": ["cava", "bluetooth"]},
            "tray": {"icons": false}
        }, {
            "modules-center": ["tray", "upower"]
        }]);
        let got = used(&cfg);
        let perms: Vec<Permission> = got.iter().map(|(p, _)| *p).collect();
        assert_eq!(
            perms,
            [
                Permission::Accessibility,
                Permission::ScreenRecording,
                Permission::SystemAudio,
                Permission::Location,
                Permission::Bluetooth
            ]
        );
        // Only the second bar's tray (icons on by default) captures.
        assert_eq!(got[1].1.len(), 1);
        let bt: Vec<&str> = got[4].1.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(bt, ["bluetooth", "upower"]);
        assert!(used(&json!({"modules-left": ["clock", "cpu"]})).is_empty());
    }

    /// NORE-115: Noren.app's Info.plist explains every permission macOS asks about through it.
    #[test]
    fn bundle_has_usage_strings() {
        let plist = include_str!("../../../packaging/Info.plist");
        for p in Permission::ALL.into_iter().filter(|p| p.needs_bundle()) {
            let key = match p {
                Permission::SystemAudio => "NSAudioCaptureUsageDescription",
                Permission::Location => "NSLocationUsageDescription",
                Permission::Bluetooth => "NSBluetoothAlwaysUsageDescription",
                _ => unreachable!(),
            };
            assert!(plist.contains(&format!("<key>{key}</key>")), "{key}");
        }
        assert!(plist.contains("NSLocationWhenInUseUsageDescription"));
        assert!(plist.contains("NSAppleEventsUsageDescription"));
    }
}
