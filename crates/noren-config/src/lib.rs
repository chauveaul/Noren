//! Config and style discovery, JSONC loading and validation (see `docs/adr/004-config-format.md`).
//!
//! noren reads waybar's config schema unchanged. It looks in `noren/` first and falls back to
//! `waybar/`, so an existing waybar setup works without copying files.

pub mod jsonc;
pub mod paths;

pub use paths::{find_first, search_paths, ConfigEnv, CONFIG_NAMES, STYLE_NAMES};
