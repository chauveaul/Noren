//! All noren modules. Each group sits behind a cargo feature (see `Cargo.toml`), so a build
//! with `--no-default-features --features clock,system` only compiles those modules.
//!
//! For now this crate only holds the registry; the modules arrive in M2–M4.

use noren_core::ModuleInfo;

macro_rules! modules {
    ($($feature:literal => $group:ident: [$($name:literal),* $(,)?]),* $(,)?) => {
        /// Every module type compiled into this build, in registry order.
        pub const COMPILED: &[ModuleInfo] = &[
            $($(
                #[cfg(feature = $feature)]
                ModuleInfo { name: $name, group: noren_core::ModuleGroup::$group },
            )*)*
        ];
    };
}

modules! {
    "clock" => Clock: ["clock"],
    "system" => System: ["cpu", "memory", "disk", "load", "temperature", "cpu-graph"],
    "network" => Network: ["network", "wwan"],
    "audio" => Audio: ["pulseaudio", "pulseaudio/slider", "wireplumber"],
    "media" => Media: ["mpris", "mpd", "cava"],
    "power" => Power: ["battery", "backlight", "backlight/slider", "power-profiles-daemon", "idle_inhibitor", "inhibitor"],
    "wm-makiwm" => WmMakiwm: ["niri/workspaces", "niri/window", "niri/language"],
    "wm-aerospace" => WmAerospace: ["aerospace/workspaces", "aerospace/window", "aerospace/mode"],
    "wm-yabai" => WmYabai: ["yabai/workspaces", "yabai/window"],
    "tray" => Tray: ["tray"],
    "bluetooth" => Bluetooth: ["bluetooth"],
    "privacy" => Privacy: ["privacy"],
    "scripting" => Scripting: ["custom", "custom-graph", "image", "user", "cffi", "group", "menu"],
}

/// Looks up a compiled-in module type by its waybar name. Custom modules (`custom/<name>`) and
/// CFFI modules (`cffi/<name>`) resolve to their base type.
pub fn find(name: &str) -> Option<&'static ModuleInfo> {
    let base = match name.split_once('/') {
        Some(("custom", _)) => "custom",
        Some(("cffi", _)) => "cffi",
        Some(("group", _)) => "group",
        _ => name,
    };
    // `clock#utc`-style instance suffixes share the base module.
    let base = base.split_once('#').map_or(base, |(b, _)| b);
    COMPILED.iter().find(|m| m.name == base)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_unique() {
        let mut names: Vec<_> = COMPILED.iter().map(|m| m.name).collect();
        names.sort_unstable();
        let before = names.len();
        names.dedup();
        assert_eq!(before, names.len());
    }

    #[cfg(all(feature = "clock", feature = "scripting"))]
    #[test]
    fn find_strips_instance_and_custom_names() {
        assert_eq!(find("clock#utc").map(|m| m.name), Some("clock"));
        assert_eq!(find("custom/weather").map(|m| m.name), Some("custom"));
        assert_eq!(find("group/hardware").map(|m| m.name), Some("group"));
        assert!(find("sway/workspaces").is_none());
    }

    #[cfg(not(feature = "tray"))]
    #[test]
    fn disabled_groups_are_not_compiled() {
        assert!(find("tray").is_none());
    }
}
