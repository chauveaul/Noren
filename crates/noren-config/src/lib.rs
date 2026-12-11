//! Config and style discovery, JSONC loading and validation (see `docs/adr/004-config-format.md`).
//!
//! noren reads waybar's config schema unchanged. It looks in `noren/` first and falls back to
//! `waybar/`, so an existing waybar setup works without copying files.

pub mod expand;
pub mod jsonc;
pub mod load;
pub mod menu;
pub mod migrate;
pub mod paths;
pub mod schema;
pub mod themes;
pub mod trust;

pub use load::{load, LoadError, Loaded};
pub use paths::{
    find_first, resolve_config, resolve_style, search_paths, style_names, ConfigEnv, CONFIG_ENV,
    CONFIG_NAMES, STYLE_NAMES,
};
pub use schema::{json_schema, validate, BarOptions, Diagnostic, Severity};

/// The bundled default config (NORE-199), used when no config is found and printed by
/// `noren print-default-config`.
pub const DEFAULT_CONFIG: &str = include_str!("../resources/config.jsonc");
/// The bundled default style sheet.
pub const DEFAULT_STYLE: &str = include_str!("../resources/style.css");
