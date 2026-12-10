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
    WmMacos,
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
            Self::WmMacos => "wm-macos",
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

/// A module reference from `modules-left`/`-center`/`-right` (NORE-197), split the way waybar's
/// factory splits it: `type#instance`, where the type may carry a `custom/`, `group/`,
/// `cffi/` or `custom-graph/` name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModuleRef<'a> {
    /// The full reference, which is also the module's config key: `custom/media#big`.
    pub name: &'a str,
    /// Everything before `#`: `custom/media`, `battery`, `niri/workspaces`.
    pub kind: &'a str,
    /// After `#`, if present: becomes a CSS class on the module.
    pub instance: Option<&'a str>,
}

/// Module kinds whose part after `/` is a user-chosen name rather than part of the type.
const NAMED_KINDS: &[&str] = &["custom", "custom-graph", "group", "cffi"];

impl<'a> ModuleRef<'a> {
    pub fn parse(name: &'a str) -> Self {
        let (kind, instance) = match name.split_once('#') {
            Some((k, i)) => (k, Some(i)),
            None => (name, None),
        };
        ModuleRef {
            name,
            kind,
            instance,
        }
    }

    /// The module type to instantiate: `custom` for `custom/x`, otherwise the whole kind.
    pub fn base(&self) -> &'a str {
        match self.kind.split_once('/') {
            Some((b, n)) if NAMED_KINDS.contains(&b) && !n.is_empty() => b,
            _ => self.kind,
        }
    }

    /// The user-chosen name of a `custom/x`, `group/x` or `cffi/x` module.
    pub fn user_name(&self) -> Option<&'a str> {
        match self.kind.split_once('/') {
            Some((b, n)) if NAMED_KINDS.contains(&b) && !n.is_empty() => Some(n),
            _ => None,
        }
    }

    pub fn is_group(&self) -> bool {
        self.base() == "group"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refs() {
        let r = ModuleRef::parse("custom/media#big");
        assert_eq!(
            (r.kind, r.instance, r.base(), r.user_name()),
            ("custom/media", Some("big"), "custom", Some("media"))
        );
        let r = ModuleRef::parse("battery#bat2");
        assert_eq!(
            (r.kind, r.instance, r.base(), r.user_name()),
            ("battery", Some("bat2"), "battery", None)
        );
        let r = ModuleRef::parse("niri/workspaces");
        assert_eq!((r.base(), r.user_name()), ("niri/workspaces", None));
        assert!(ModuleRef::parse("group/hw").is_group());
        assert_eq!(
            ModuleRef::parse("custom/").base(),
            "custom/",
            "an empty name isn't a custom module"
        );
        assert_eq!(ModuleRef::parse("cffi/x").base(), "cffi");
    }
}
