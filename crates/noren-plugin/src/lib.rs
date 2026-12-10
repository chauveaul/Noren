//! Write native noren modules (`cffi/<name>`, ADR-006) in Rust.
//!
//! Implement [`Plugin`], then `noren_plugin::export!(MyPlugin);` in a `cdylib` crate. The macro
//! exports the C ABI of `include/noren_plugin.h` and catches panics at the boundary, so a panic
//! in the plugin is logged to stderr and dropped instead of unwinding into noren.
//!
//! ```ignore
//! struct Counter { host: noren_plugin::Host, n: u32 }
//! impl noren_plugin::Plugin for Counter {
//!     fn init(host: noren_plugin::Host, _config: &serde_json::Map<String, serde_json::Value>) -> Option<Self> {
//!         Some(Counter { host, n: 0 })
//!     }
//!     fn update(&mut self) {
//!         self.n += 1;
//!         self.host.set(&noren_plugin::Content::text(format!("{}", self.n)));
//!     }
//! }
//! noren_plugin::export!(Counter);
//! ```

use std::ffi::{c_char, c_void, CStr, CString};

/// The ABI version (`NOREN_PLUGIN_VERSION`).
pub const VERSION: usize = 1;

/// `noren_init_info`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct InitInfo {
    pub host: *mut c_void,
    pub queue_update: extern "C" fn(*mut c_void),
    pub set_content: extern "C" fn(*mut c_void, *const c_char),
}

/// `noren_config_entry`.
#[repr(C)]
pub struct ConfigEntry {
    pub key: *const c_char,
    pub json: *const c_char,
}

/// The plugin's handle on noren: thread-safe, valid until the instance is dropped.
#[derive(Clone, Copy)]
pub struct Host(InitInfo);

// SAFETY: noren's callbacks are documented thread-safe and `host` stays valid until deinit.
unsafe impl Send for Host {}
// SAFETY: as above.
unsafe impl Sync for Host {}

impl Host {
    /// Shows content.
    pub fn set(&self, c: &Content) {
        self.set_json(&c.to_json());
    }

    /// Shows content given as `custom`-style JSON.
    pub fn set_json(&self, json: &serde_json::Value) {
        if let Ok(s) = CString::new(json.to_string()) {
            (self.0.set_content)(self.0.host, s.as_ptr());
        }
    }

    /// Asks noren to call [`Plugin::update`] soon.
    pub fn queue_update(&self) {
        (self.0.queue_update)(self.0.host);
    }
}

/// What a module shows (a `custom` module's JSON output).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Content {
    pub text: String,
    pub alt: String,
    pub tooltip: Option<String>,
    pub class: Vec<String>,
    pub percentage: Option<f64>,
}

impl Content {
    pub fn text(t: impl Into<String>) -> Self {
        Content {
            text: t.into(),
            ..Default::default()
        }
    }

    pub fn to_json(&self) -> serde_json::Value {
        let mut v = serde_json::json!({ "text": self.text, "class": self.class });
        if !self.alt.is_empty() {
            v["alt"] = self.alt.clone().into();
        }
        if let Some(t) = &self.tooltip {
            v["tooltip"] = t.clone().into();
        }
        if let Some(p) = self.percentage {
            v["percentage"] = p.into();
        }
        v
    }
}

/// A native module.
pub trait Plugin: Sized + Send {
    /// Creates the instance from the module's config (every key but `module_path`).
    fn init(host: Host, config: &serde_json::Map<String, serde_json::Value>) -> Option<Self>;
    /// Called after [`Host::queue_update`], and once after `init`.
    fn update(&mut self);
    /// `noren msg signal N` with the module's `"signal": N`.
    fn refresh(&mut self, _signal: i32) {}
    /// An `actions` entry fired.
    fn action(&mut self, _name: &str) {}
}

fn guard<R>(what: &str, f: impl FnOnce() -> R) -> Option<R> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(r) => Some(r),
        Err(_) => {
            eprintln!("noren plugin: {what} panicked");
            None
        }
    }
}

/// `noren_plugin_init` for `P`.
///
/// # Safety
/// `info` must point to a valid `noren_init_info` and `entries` to `len` valid entries.
pub unsafe fn init<P: Plugin>(
    info: *const InitInfo,
    entries: *const ConfigEntry,
    len: usize,
) -> *mut c_void {
    if info.is_null() {
        return std::ptr::null_mut();
    }
    // SAFETY: the caller passes a valid info and `len` valid entries with C strings.
    let (info, entries) = unsafe {
        (
            *info,
            if entries.is_null() || len == 0 {
                &[][..]
            } else {
                std::slice::from_raw_parts(entries, len)
            },
        )
    };
    let mut config = serde_json::Map::new();
    for e in entries {
        if e.key.is_null() || e.json.is_null() {
            continue;
        }
        // SAFETY: NUL-terminated strings from noren.
        let (k, v) = unsafe { (CStr::from_ptr(e.key), CStr::from_ptr(e.json)) };
        let v = serde_json::from_slice(v.to_bytes()).unwrap_or(serde_json::Value::Null);
        config.insert(k.to_string_lossy().into_owned(), v);
    }
    guard("init", || P::init(Host(info), &config))
        .flatten()
        .map(|p| Box::into_raw(Box::new(p)) as *mut c_void)
        .unwrap_or(std::ptr::null_mut())
}

/// # Safety
/// `instance` must come from [`init`] for the same `P` (or be null).
pub unsafe fn with<P: Plugin>(instance: *mut c_void, what: &str, f: impl FnOnce(&mut P)) {
    if instance.is_null() {
        return;
    }
    // SAFETY: an instance from `init::<P>`, used by one thread at a time (noren's contract).
    let p = unsafe { &mut *(instance as *mut P) };
    guard(what, || f(p));
}

/// # Safety
/// `instance` must come from [`init`] for the same `P` (or be null), and not be used again.
pub unsafe fn deinit<P: Plugin>(instance: *mut c_void) {
    if !instance.is_null() {
        // SAFETY: an instance from `init::<P>`, dropped once.
        let p = unsafe { Box::from_raw(instance as *mut P) };
        guard("deinit", move || drop(p));
    }
}

/// # Safety
/// `s` must be null or a NUL-terminated string.
pub unsafe fn str_arg<'a>(s: *const c_char) -> std::borrow::Cow<'a, str> {
    if s.is_null() {
        return "".into();
    }
    // SAFETY: as documented.
    unsafe { CStr::from_ptr(s) }.to_string_lossy()
}

/// Exports the C ABI for a [`Plugin`] type.
#[macro_export]
macro_rules! export {
    ($t:ty) => {
        #[no_mangle]
        pub static noren_plugin_version: usize = $crate::VERSION;

        /// # Safety
        /// Called by noren with valid arguments.
        #[no_mangle]
        pub unsafe extern "C" fn noren_plugin_init(
            info: *const $crate::InitInfo,
            entries: *const $crate::ConfigEntry,
            len: usize,
        ) -> *mut ::std::ffi::c_void {
            // SAFETY: forwarded from noren.
            unsafe { $crate::init::<$t>(info, entries, len) }
        }

        /// # Safety
        /// Called by noren with an instance from `noren_plugin_init`.
        #[no_mangle]
        pub unsafe extern "C" fn noren_plugin_deinit(instance: *mut ::std::ffi::c_void) {
            // SAFETY: forwarded from noren.
            unsafe { $crate::deinit::<$t>(instance) }
        }

        /// # Safety
        /// Called by noren with an instance from `noren_plugin_init`.
        #[no_mangle]
        pub unsafe extern "C" fn noren_plugin_update(instance: *mut ::std::ffi::c_void) {
            // SAFETY: forwarded from noren.
            unsafe { $crate::with::<$t>(instance, "update", |p| $crate::Plugin::update(p)) }
        }

        /// # Safety
        /// Called by noren with an instance from `noren_plugin_init`.
        #[no_mangle]
        pub unsafe extern "C" fn noren_plugin_refresh(
            instance: *mut ::std::ffi::c_void,
            signal: i32,
        ) {
            // SAFETY: forwarded from noren.
            unsafe {
                $crate::with::<$t>(instance, "refresh", |p| $crate::Plugin::refresh(p, signal))
            }
        }

        /// # Safety
        /// Called by noren with an instance from `noren_plugin_init` and a C string.
        #[no_mangle]
        pub unsafe extern "C" fn noren_plugin_doaction(
            instance: *mut ::std::ffi::c_void,
            action: *const ::std::ffi::c_char,
        ) {
            // SAFETY: forwarded from noren.
            let name = unsafe { $crate::str_arg(action) }.into_owned();
            // SAFETY: forwarded from noren.
            unsafe {
                $crate::with::<$t>(instance, "doaction", |p| $crate::Plugin::action(p, &name))
            }
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_json() {
        let c = Content {
            text: "42".into(),
            class: vec!["hot".into()],
            percentage: Some(42.0),
            ..Default::default()
        };
        let v = c.to_json();
        assert_eq!(v["text"], "42");
        assert_eq!(v["percentage"], 42.0);
        assert!(v.get("tooltip").is_none());
    }
}
