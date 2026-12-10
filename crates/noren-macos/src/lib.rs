//! macOS glue for noren: displays, the bar panel, system colors and notifications.
//!
//! Everything here that touches AppKit takes a [`MainThreadMarker`] (ADR-003). The data it
//! produces ([`noren_core::geometry::Display`], theme colors) is plain Rust so the
//! platform-free crates can use it.

pub mod app;
pub mod display;
pub mod events;
pub mod input;
pub mod panel;
pub mod theme;

pub use objc2::MainThreadMarker;

/// Run `f` on the main thread, from any thread (libdispatch main queue).
pub fn on_main(f: impl FnOnce(MainThreadMarker) + Send + 'static) {
    dispatch2::DispatchQueue::main().exec_async(move || {
        // SAFETY: blocks on the main dispatch queue run on the main thread.
        let mtm = unsafe { MainThreadMarker::new_unchecked() };
        f(mtm)
    });
}
