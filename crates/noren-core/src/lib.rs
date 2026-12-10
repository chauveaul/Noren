//! Platform-independent core of noren: the bar model, the node tree that modules render into,
//! the module trait and the update scheduler.
//!
//! Nothing in this crate touches AppKit, so it can be unit-tested anywhere. See
//! `docs/adr/003-threading-model.md` for how updates flow from module workers to the main thread.

pub mod module;

pub use module::{ModuleGroup, ModuleInfo};
