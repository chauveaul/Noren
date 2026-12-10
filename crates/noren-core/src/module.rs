//! Module metadata shared by the module registry and the CLI.

/// The cargo feature group a module belongs to (see `noren-modules`' `[features]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ModuleGroup {
    Clock,
    System,
    Network,
    Audio,
    Media,
    Power,
    WmMakiwm,
    WmAerospace,
    WmYabai,
    Tray,
    Bluetooth,
    Privacy,
    Scripting,
}

impl ModuleGroup {
    /// The cargo feature name that compiles this group in.
    pub const fn feature(self) -> &'static str {
        match self {
            Self::Clock => "clock",
            Self::System => "system",
            Self::Network => "network",
            Self::Audio => "audio",
            Self::Media => "media",
            Self::Power => "power",
            Self::WmMakiwm => "wm-makiwm",
            Self::WmAerospace => "wm-aerospace",
            Self::WmYabai => "wm-yabai",
            Self::Tray => "tray",
            Self::Bluetooth => "bluetooth",
            Self::Privacy => "privacy",
            Self::Scripting => "scripting",
        }
    }
}

/// A module type that can appear in `modules-left` / `modules-center` / `modules-right`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModuleInfo {
    /// The waybar module type name, e.g. `"clock"` or `"niri/workspaces"`.
    pub name: &'static str,
    pub group: ModuleGroup,
}
