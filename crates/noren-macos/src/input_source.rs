//! Keyboard input sources (for `niri/language`): the current one, the enabled ones, and change
//! notifications, through Text Input Sources (Carbon's HIToolbox).
//!
//! TIS must be used on the main thread: recent macOS asserts on it. [`watch`] registers for
//! the distributed "selected/enabled input source changed" notifications there, reads the
//! state there, and hands subscribers a plain [`Snapshot`].

use std::ffi::c_void;
use std::sync::{Mutex, OnceLock};

use objc2::MainThreadMarker;

use crate::cf::{self, CFTypeRef, Notifier, Owned, Subscription};

#[link(name = "Carbon", kind = "framework")]
extern "C" {
    fn TISCopyCurrentKeyboardInputSource() -> CFTypeRef;
    fn TISCreateInputSourceList(properties: CFTypeRef, include_all_installed: u8) -> CFTypeRef;
    fn TISGetInputSourceProperty(source: CFTypeRef, key: CFTypeRef) -> CFTypeRef;
    fn TISSelectInputSource(source: CFTypeRef) -> i32;
    static kTISPropertyInputSourceID: CFTypeRef;
    static kTISPropertyLocalizedName: CFTypeRef;
    static kTISPropertyInputSourceLanguages: CFTypeRef;
    static kTISPropertyInputSourceCategory: CFTypeRef;
    static kTISPropertyInputSourceIsSelectCapable: CFTypeRef;
    static kTISCategoryKeyboardInputSource: CFTypeRef;
    static kTISNotifySelectedKeyboardInputSourceChanged: CFTypeRef;
    static kTISNotifyEnabledKeyboardInputSourcesChanged: CFTypeRef;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFNotificationCenterGetDistributedCenter() -> CFTypeRef;
    fn CFNotificationCenterAddObserver(
        center: CFTypeRef,
        observer: *const c_void,
        callback: extern "C" fn(CFTypeRef, *mut c_void, CFTypeRef, *const c_void, CFTypeRef),
        name: CFTypeRef,
        object: *const c_void,
        behavior: isize,
    );
    fn CFDictionaryCreate(
        alloc: CFTypeRef,
        keys: *const CFTypeRef,
        values: *const CFTypeRef,
        count: isize,
        key_callbacks: *const c_void,
        value_callbacks: *const c_void,
    ) -> CFTypeRef;
    static kCFTypeDictionaryKeyCallBacks: c_void;
    static kCFTypeDictionaryValueCallBacks: c_void;
    static kCFBooleanTrue: CFTypeRef;
}

/// `CFNotificationSuspensionBehaviorDeliverImmediately`.
const DELIVER_IMMEDIATELY: isize = 4;

/// One input source.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Source {
    /// `com.apple.keylayout.US`, `com.apple.inputmethod.Kotoeri.RomajiTyping.Japanese`.
    pub id: String,
    /// The localized name: "U.S.", "Canadian French - CSA".
    pub name: String,
    /// BCP 47 languages it types, most relevant first: `["en"]`, `["fr", "en"]`.
    pub languages: Vec<String>,
}

/// The current source and the enabled (selectable) keyboard sources, in the system's order.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Snapshot {
    pub current: Option<Source>,
    pub enabled: Vec<Source>,
}

/// SAFETY: `src` is a valid TISInputSourceRef.
unsafe fn source(src: CFTypeRef) -> Source {
    let prop = |key: CFTypeRef| {
        // SAFETY: a valid source and property key; the result follows the Get rule.
        let v = unsafe { TISGetInputSourceProperty(src, key) };
        // SAFETY: TIS returns CF property-list values (or null).
        (!v.is_null()).then(|| unsafe { cf::to_json(v) })
    };
    let text = |key| match prop(key) {
        Some(serde_json::Value::String(s)) => s,
        _ => String::new(),
    };
    // SAFETY: TIS's constant property keys.
    let (k_id, k_name, k_langs) = unsafe {
        (
            kTISPropertyInputSourceID,
            kTISPropertyLocalizedName,
            kTISPropertyInputSourceLanguages,
        )
    };
    let languages = match prop(k_langs) {
        Some(serde_json::Value::Array(a)) => a
            .into_iter()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect(),
        _ => vec![],
    };
    Source {
        id: text(k_id),
        name: text(k_name),
        languages,
    }
}

/// Reads the input sources. Main thread only.
pub fn snapshot(_mtm: MainThreadMarker) -> Snapshot {
    // SAFETY: main thread (the marker); every Copy/Create result is owned and released, every
    // Get result is used while its owner lives.
    unsafe {
        let current = Owned(TISCopyCurrentKeyboardInputSource());
        let current = (!current.0.is_null()).then(|| source(current.0));

        let keys = [
            kTISPropertyInputSourceCategory,
            kTISPropertyInputSourceIsSelectCapable,
        ];
        let values = [kTISCategoryKeyboardInputSource, kCFBooleanTrue];
        let filter = Owned(CFDictionaryCreate(
            std::ptr::null(),
            keys.as_ptr(),
            values.as_ptr(),
            keys.len() as isize,
            &kCFTypeDictionaryKeyCallBacks,
            &kCFTypeDictionaryValueCallBacks,
        ));
        let list = Owned(TISCreateInputSourceList(filter.0, 0));
        let enabled = if list.0.is_null() {
            vec![]
        } else {
            cf::array_items(list.0)
                .into_iter()
                .map(|s| source(s))
                .collect()
        };
        Snapshot { current, enabled }
    }
}

/// Selects the enabled keyboard source with this id. Main thread only.
pub fn select(_mtm: MainThreadMarker, id: &str) -> bool {
    // SAFETY: main thread; the list is owned and released, its items used while it lives.
    unsafe {
        let keys = [
            kTISPropertyInputSourceCategory,
            kTISPropertyInputSourceIsSelectCapable,
        ];
        let values = [kTISCategoryKeyboardInputSource, kCFBooleanTrue];
        let filter = Owned(CFDictionaryCreate(
            std::ptr::null(),
            keys.as_ptr(),
            values.as_ptr(),
            keys.len() as isize,
            &kCFTypeDictionaryKeyCallBacks,
            &kCFTypeDictionaryValueCallBacks,
        ));
        let list = Owned(TISCreateInputSourceList(filter.0, 0));
        if list.0.is_null() {
            return false;
        }
        cf::array_items(list.0)
            .into_iter()
            .find(|&s| source(s).id == id)
            .is_some_and(|s| TISSelectInputSource(s) == 0)
    }
}

/// Selects `id` from any thread (on the main thread, asynchronously).
pub fn select_async(id: String) {
    crate::on_main(move |mtm| {
        if !select(mtm, &id) {
            tracing::debug!("couldn't select input source {id}");
        }
    });
}

static CHANGES: OnceLock<&'static Notifier> = OnceLock::new();
static LATEST: Mutex<Option<Snapshot>> = Mutex::new(None);
static REGISTERED: OnceLock<()> = OnceLock::new();

fn refresh(mtm: MainThreadMarker) {
    let s = snapshot(mtm);
    *LATEST.lock().unwrap_or_else(|e| e.into_inner()) = Some(s);
    if let Some(n) = CHANGES.get() {
        n.notify();
    }
}

extern "C" fn changed(
    _center: CFTypeRef,
    _observer: *mut c_void,
    _name: CFTypeRef,
    _object: *const c_void,
    _info: CFTypeRef,
) {
    // Registered from the main thread, so delivered on its run loop.
    if let Some(mtm) = MainThreadMarker::new() {
        refresh(mtm);
    }
}

/// The last snapshot [`watch`] read.
pub fn latest() -> Option<Snapshot> {
    LATEST.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Calls `f` (on the main thread) whenever the selected or enabled input sources change, and
/// once right away; read the state with [`latest`]. From any thread.
pub fn watch(f: impl Fn() + Send + Sync + 'static) -> Subscription {
    let notifier = *CHANGES.get_or_init(|| Box::leak(Box::default()));
    let sub = notifier.subscribe(f);
    crate::on_main(|mtm| {
        REGISTERED.get_or_init(|| {
            // SAFETY: the distributed center and the TIS names are process-lifetime constants;
            // the callback is a plain function and the observer pointer is never dereferenced.
            unsafe {
                let center = CFNotificationCenterGetDistributedCenter();
                for name in [
                    kTISNotifySelectedKeyboardInputSourceChanged,
                    kTISNotifyEnabledKeyboardInputSourcesChanged,
                ] {
                    CFNotificationCenterAddObserver(
                        center,
                        &REGISTERED as *const _ as *const c_void,
                        changed,
                        name,
                        std::ptr::null(),
                        DELIVER_IMMEDIATELY,
                    );
                }
            }
        });
        refresh(mtm);
    });
    sub
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_input_sources() {
        // TIS asserts off the main thread on recent macOS, and test threads aren't it: opt in
        // with NOREN_LIVE=1 on a desktop session.
        if std::env::var_os("NOREN_LIVE").is_none() {
            return;
        }
        // SAFETY: opt-in live check (see above).
        let s = snapshot(unsafe { MainThreadMarker::new_unchecked() });
        println!("{s:#?}");
        assert!(s.current.is_some());
    }
}
