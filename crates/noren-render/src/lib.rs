//! The CALayer + CoreText renderer (ADR-001). Layout is computed in `noren-core`; this crate
//! measures text for it ([`text::Measurer`]) and turns the styled, laid-out tree into a layer
//! tree ([`renderer::Renderer`]). Everything here runs on the main thread.

pub mod images;
pub mod paint;
pub mod renderer;
pub mod text;

pub use renderer::Renderer;
pub use text::{font_installed, Label, Measurer, TextEngine};
