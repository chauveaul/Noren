//! Platform-independent core of noren: the bar model, display geometry and output matching,
//! the layout engine, the module trait and the update scheduler.
//!
//! Nothing in this crate touches AppKit, so it can be unit-tested anywhere. See
//! `docs/adr/003-threading-model.md` for how updates flow from module workers to the main thread.

pub mod bar;
pub mod ddc;
pub mod geometry;
pub mod i18n;
pub mod layout;
pub mod menu;
pub mod module;
pub mod output;
pub mod permissions;
pub mod version;
pub mod visibility;

pub use module::{ModuleGroup, ModuleInfo, ModuleRef};
