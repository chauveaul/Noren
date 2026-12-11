//! All noren modules. Each group sits behind a cargo feature (see `Cargo.toml`), so a build
//! with `--no-default-features --features clock,system` only compiles those modules.
//!
//! The runtime every module runs on ([`runtime`], [`schedule`], [`exec`]) and the options
//! label modules share ([`label`]) live here too. Module types without an implementation yet
//! are still registered, so configs naming them validate; the host shows a placeholder.

#[cfg(feature = "audio")]
pub mod audio;
#[cfg(feature = "power")]
pub mod backlight;
#[cfg(feature = "power")]
pub mod battery;
#[cfg(any(feature = "bluetooth", feature = "power"))]
pub mod bluetooth;
#[cfg(feature = "media")]
pub mod cava;
#[cfg(feature = "scripting")]
pub mod cffi;
#[cfg(feature = "clock")]
pub mod clock;
pub mod exec;
#[cfg(feature = "system")]
pub mod failed_units;
#[cfg(feature = "power")]
pub mod idle;
#[cfg(feature = "system")]
pub mod keyboard_state;
pub mod label;
pub mod language;
#[cfg(feature = "media")]
pub mod mpd;
#[cfg(feature = "media")]
pub mod mpris;
#[cfg(feature = "network")]
pub mod network;
pub mod niri;
pub mod percent;
#[cfg(feature = "power")]
pub mod power_profiles;
#[cfg(feature = "privacy")]
pub mod privacy;
pub mod rewrite;
pub mod runtime;
pub mod schedule;
#[cfg(feature = "system")]
pub mod system;
#[cfg(feature = "tray")]
pub mod taskbar;
#[cfg(feature = "system")]
pub mod temperature;
pub mod time;
#[cfg(feature = "tray")]
pub mod tray;
#[cfg(feature = "power")]
pub mod upower;
#[cfg(feature = "system")]
pub mod user;

#[cfg(feature = "scripting")]
pub mod custom;
#[cfg(any(feature = "system", feature = "scripting"))]
pub mod graph;
#[cfg(feature = "scripting")]
pub mod image;
#[cfg(feature = "wm-makiwm")]
pub mod niri_language;
#[cfg(any(
    feature = "wm-makiwm",
    feature = "wm-aerospace",
    feature = "wm-yabai",
    feature = "wm-macos"
))]
pub mod niri_window;
#[cfg(any(
    feature = "wm-makiwm",
    feature = "wm-aerospace",
    feature = "wm-yabai",
    feature = "wm-macos"
))]
pub mod niri_workspaces;
#[cfg(test)]
mod template;
#[cfg(any(
    feature = "wm-makiwm",
    feature = "wm-aerospace",
    feature = "wm-yabai",
    feature = "wm-macos"
))]
pub mod wm;

use noren_core::ModuleInfo;
use runtime::Registration;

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
    "system" => System: ["cpu", "memory", "disk", "load", "temperature", "cpu_graph", "keyboard-state", "user", "systemd-failed-units"],
    "network" => Network: ["network", "wwan"],
    "audio" => Audio: ["pulseaudio", "pulseaudio/slider", "wireplumber"],
    "media" => Media: ["mpris", "mpd", "cava"],
    "power" => Power: ["battery", "upower", "backlight", "backlight/slider", "power-profiles-daemon", "idle_inhibitor", "inhibitor"],
    "wm-makiwm" => WmMakiwm: ["niri/workspaces", "niri/window", "niri/language"],
    "wm-aerospace" => WmAerospace: ["aerospace/workspaces", "aerospace/window", "aerospace/mode"],
    "wm-yabai" => WmYabai: ["yabai/workspaces", "yabai/window"],
    "wm-macos" => WmMacos: ["macos/spaces", "macos/window", "workspaces", "window"],
    "tray" => Tray: ["tray", "wlr/taskbar"],
    "bluetooth" => Bluetooth: ["bluetooth"],
    "privacy" => Privacy: ["privacy"],
    "scripting" => Scripting: ["custom", "custom-graph", "image", "cffi", "group", "menu"],
}

/// Looks up a compiled-in module type by its waybar name. Custom modules (`custom/<name>`) and
/// CFFI modules (`cffi/<name>`) resolve to their base type.
pub fn find(name: &str) -> Option<&'static ModuleInfo> {
    let base = noren_core::ModuleRef::parse(name).base();
    COMPILED.iter().find(|m| m.name == base)
}

/// The implemented module types.
const IMPLEMENTED: &[Registration] = &[
    #[cfg(feature = "clock")]
    Registration {
        kind: "clock",
        instancing: runtime::Instancing::Shared,
        factory: clock::create,
    },
    #[cfg(feature = "system")]
    Registration {
        kind: "cpu",
        instancing: runtime::Instancing::Shared,
        factory: system::create_cpu,
    },
    #[cfg(feature = "system")]
    Registration {
        kind: "cpu_graph",
        instancing: runtime::Instancing::Shared,
        factory: system::create_cpu_graph,
    },
    #[cfg(feature = "system")]
    Registration {
        kind: "memory",
        instancing: runtime::Instancing::Shared,
        factory: system::create_memory,
    },
    #[cfg(feature = "system")]
    Registration {
        kind: "load",
        instancing: runtime::Instancing::Shared,
        factory: system::create_load,
    },
    #[cfg(feature = "system")]
    Registration {
        kind: "disk",
        instancing: runtime::Instancing::Shared,
        factory: system::create_disk,
    },
    #[cfg(feature = "audio")]
    Registration {
        kind: "pulseaudio",
        instancing: runtime::Instancing::Shared,
        factory: audio::create,
    },
    #[cfg(feature = "audio")]
    Registration {
        kind: "wireplumber",
        instancing: runtime::Instancing::Shared,
        factory: audio::create,
    },
    #[cfg(feature = "audio")]
    Registration {
        kind: "pulseaudio/slider",
        instancing: runtime::Instancing::Shared,
        factory: audio::create_slider,
    },
    #[cfg(feature = "tray")]
    Registration {
        kind: "tray",
        instancing: runtime::Instancing::Shared,
        factory: tray::create,
    },
    #[cfg(feature = "network")]
    Registration {
        kind: "network",
        instancing: runtime::Instancing::Shared,
        factory: network::create,
    },
    #[cfg(feature = "power")]
    Registration {
        kind: "battery",
        instancing: runtime::Instancing::Shared,
        factory: battery::create,
    },
    #[cfg(feature = "power")]
    Registration {
        kind: "backlight",
        instancing: runtime::Instancing::Shared,
        factory: backlight::create,
    },
    #[cfg(feature = "power")]
    Registration {
        kind: "backlight/slider",
        instancing: runtime::Instancing::Shared,
        factory: backlight::create_slider,
    },
    #[cfg(feature = "power")]
    Registration {
        kind: "upower",
        instancing: runtime::Instancing::Shared,
        factory: upower::create,
    },
    #[cfg(feature = "bluetooth")]
    Registration {
        kind: "bluetooth",
        instancing: runtime::Instancing::Shared,
        factory: bluetooth::create,
    },
    #[cfg(feature = "scripting")]
    Registration {
        kind: "cffi",
        instancing: runtime::Instancing::Shared,
        factory: cffi::create,
    },
    #[cfg(feature = "scripting")]
    Registration {
        kind: "image",
        // Scripts may read `$WAYBAR_OUTPUT_NAME`, as with custom.
        instancing: runtime::Instancing::PerOutput,
        factory: image::create,
    },
    #[cfg(feature = "tray")]
    Registration {
        kind: "wlr/taskbar",
        // Each bar shows its own output's windows.
        instancing: runtime::Instancing::PerOutput,
        factory: taskbar::create,
    },
    #[cfg(feature = "media")]
    Registration {
        kind: "cava",
        instancing: runtime::Instancing::Shared,
        factory: cava::create,
    },
    #[cfg(feature = "media")]
    Registration {
        kind: "mpd",
        instancing: runtime::Instancing::Shared,
        factory: mpd::create,
    },
    #[cfg(feature = "media")]
    Registration {
        kind: "mpris",
        instancing: runtime::Instancing::Shared,
        factory: mpris::create,
    },
    #[cfg(feature = "system")]
    Registration {
        kind: "keyboard-state",
        instancing: runtime::Instancing::Shared,
        factory: keyboard_state::create,
    },
    #[cfg(feature = "system")]
    Registration {
        kind: "user",
        instancing: runtime::Instancing::Shared,
        factory: user::create,
    },
    #[cfg(feature = "system")]
    Registration {
        kind: "systemd-failed-units",
        instancing: runtime::Instancing::Shared,
        factory: failed_units::create,
    },
    #[cfg(feature = "power")]
    Registration {
        kind: "idle_inhibitor",
        instancing: runtime::Instancing::Shared,
        factory: idle::create_idle,
    },
    #[cfg(feature = "power")]
    Registration {
        kind: "inhibitor",
        instancing: runtime::Instancing::Shared,
        factory: idle::create_inhibitor,
    },
    #[cfg(feature = "power")]
    Registration {
        kind: "power-profiles-daemon",
        instancing: runtime::Instancing::Shared,
        factory: power_profiles::create,
    },
    #[cfg(feature = "privacy")]
    Registration {
        kind: "privacy",
        instancing: runtime::Instancing::Shared,
        factory: privacy::create,
    },
    #[cfg(feature = "system")]
    Registration {
        kind: "temperature",
        instancing: runtime::Instancing::Shared,
        factory: temperature::create,
    },
    #[cfg(feature = "scripting")]
    Registration {
        kind: "custom",
        // waybar runs one script per bar, and scripts read `$WAYBAR_OUTPUT_NAME`.
        instancing: runtime::Instancing::PerOutput,
        factory: custom::create,
    },
    #[cfg(feature = "scripting")]
    Registration {
        kind: "custom-graph",
        // waybar runs one script per bar, and scripts read `$WAYBAR_OUTPUT_NAME`.
        instancing: runtime::Instancing::PerOutput,
        factory: custom::create_graph,
    },
    #[cfg(feature = "wm-makiwm")]
    Registration {
        kind: "niri/workspaces",
        // Each bar shows its own output's workspaces.
        instancing: runtime::Instancing::PerOutput,
        factory: niri_workspaces::create,
    },
    #[cfg(feature = "wm-makiwm")]
    Registration {
        kind: "niri/window",
        instancing: runtime::Instancing::PerOutput,
        factory: niri_window::create,
    },
    #[cfg(feature = "wm-aerospace")]
    Registration {
        kind: "aerospace/workspaces",
        instancing: runtime::Instancing::PerOutput,
        factory: wm::aerospace_workspaces,
    },
    #[cfg(feature = "wm-aerospace")]
    Registration {
        kind: "aerospace/window",
        instancing: runtime::Instancing::PerOutput,
        factory: wm::aerospace_window,
    },
    #[cfg(feature = "wm-aerospace")]
    Registration {
        kind: "aerospace/mode",
        instancing: runtime::Instancing::Shared,
        factory: wm::aerospace_mode_module,
    },
    #[cfg(feature = "wm-yabai")]
    Registration {
        kind: "yabai/workspaces",
        instancing: runtime::Instancing::PerOutput,
        factory: wm::yabai_workspaces,
    },
    #[cfg(feature = "wm-yabai")]
    Registration {
        kind: "yabai/window",
        instancing: runtime::Instancing::PerOutput,
        factory: wm::yabai_window,
    },
    #[cfg(feature = "wm-macos")]
    Registration {
        kind: "macos/spaces",
        instancing: runtime::Instancing::PerOutput,
        factory: wm::macos_spaces,
    },
    #[cfg(feature = "wm-macos")]
    Registration {
        kind: "macos/window",
        instancing: runtime::Instancing::PerOutput,
        factory: wm::macos_window,
    },
    #[cfg(feature = "wm-macos")]
    Registration {
        kind: "workspaces",
        instancing: runtime::Instancing::PerOutput,
        factory: wm::any_workspaces,
    },
    #[cfg(feature = "wm-macos")]
    Registration {
        kind: "window",
        instancing: runtime::Instancing::PerOutput,
        factory: wm::any_window,
    },
    #[cfg(feature = "wm-makiwm")]
    Registration {
        kind: "niri/language",
        instancing: runtime::Instancing::Shared,
        factory: niri_language::create,
    },
];

/// How to run a module reference (`custom/x#y` → the `custom` registration), if implemented.
pub fn registration(name: &str) -> Option<&'static Registration> {
    let base = noren_core::ModuleRef::parse(name).base();
    IMPLEMENTED.iter().find(|r| r.kind == base)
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
