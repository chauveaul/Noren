//! Safe wrappers over the macOS frameworks noren needs: AppKit, IOKit, CoreAudio, CoreWLAN,
//! Accessibility and a few private frameworks (each private use is listed in
//! `docs/adr/008-unsupported-features.md`).
//!
//! Every `unsafe` block here carries a `// SAFETY:` comment (`clippy::undocumented_unsafe_blocks`).
