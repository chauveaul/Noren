//! macOS glue for noren: displays, the bar panel, system colors and notifications.
//!
//! Everything here that touches AppKit takes a [`MainThreadMarker`] (ADR-003). The data it
//! produces ([`noren_core::geometry::Display`], theme colors) is plain Rust so the
//! platform-free crates can use it.

pub mod a11y;
pub mod app;
pub mod apps;
pub mod audio;
pub mod audio_tap;
pub mod bluetooth;
pub mod brightness;
pub mod camera;
pub mod cf;
pub mod clicks;
pub mod ddc;
pub mod display;
pub mod events;
pub mod input;
pub mod input_source;
pub mod location;
pub mod menu;
pub mod net;
pub mod nowplaying;
pub mod oslog;
pub mod panel;
pub mod permissions;
pub mod power;
pub mod sensors;
pub mod spaces;
pub mod system;
pub mod theme;
pub mod tray;
pub mod windows;

pub use objc2::MainThreadMarker;

/// Run `f` on the main thread, from any thread (libdispatch main queue).
pub fn on_main(f: impl FnOnce(MainThreadMarker) + Send + 'static) {
    dispatch2::DispatchQueue::main().exec_async(move || {
        // SAFETY: blocks on the main dispatch queue run on the main thread.
        let mtm = unsafe { MainThreadMarker::new_unchecked() };
        f(mtm)
    });
}
