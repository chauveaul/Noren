//! Core Foundation property lists as `serde_json` values, and a run-loop thread for
//! notification sources that need one (IOKit power sources, SystemConfiguration).
//!
//! The readers in this crate return plain JSON so the modules that interpret it stay
//! platform-free and can be tested with recorded data.

use std::ffi::{c_char, c_void, CStr};
use std::sync::{Arc, Mutex, OnceLock};

use serde_json::{Map, Value};

pub type CFTypeRef = *const c_void;
pub type CFIndex = isize;
pub type CFTypeID = usize;

const UTF8: u32 = 0x0800_0100;
const NUMBER_F64: i32 = 13;
const NUMBER_I64: i32 = 4;

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFGetTypeID(cf: CFTypeRef) -> CFTypeID;
    fn CFStringGetTypeID() -> CFTypeID;
    fn CFNumberGetTypeID() -> CFTypeID;
    fn CFBooleanGetTypeID() -> CFTypeID;
    fn CFDictionaryGetTypeID() -> CFTypeID;
    fn CFArrayGetTypeID() -> CFTypeID;
    fn CFDataGetTypeID() -> CFTypeID;
    fn CFStringGetLength(s: CFTypeRef) -> CFIndex;
    fn CFStringGetMaximumSizeForEncoding(len: CFIndex, enc: u32) -> CFIndex;
    fn CFStringGetCString(s: CFTypeRef, buf: *mut c_char, size: CFIndex, enc: u32) -> u8;
    fn CFStringCreateWithCString(alloc: CFTypeRef, s: *const c_char, enc: u32) -> CFTypeRef;
    fn CFNumberIsFloatType(n: CFTypeRef) -> u8;
    fn CFNumberGetValue(n: CFTypeRef, ty: i32, out: *mut c_void) -> u8;
    fn CFBooleanGetValue(b: CFTypeRef) -> u8;
    fn CFDictionaryGetCount(d: CFTypeRef) -> CFIndex;
    fn CFDictionaryGetKeysAndValues(d: CFTypeRef, keys: *mut CFTypeRef, values: *mut CFTypeRef);
    fn CFArrayGetCount(a: CFTypeRef) -> CFIndex;
    fn CFArrayGetValueAtIndex(a: CFTypeRef, i: CFIndex) -> CFTypeRef;
    fn CFDataGetLength(d: CFTypeRef) -> CFIndex;
    pub fn CFRelease(cf: CFTypeRef);
    fn CFRunLoopGetCurrent() -> CFTypeRef;
    fn CFRunLoopAddSource(rl: CFTypeRef, source: CFTypeRef, mode: CFTypeRef);
    fn CFRunLoopRun();
    static kCFRunLoopDefaultMode: CFTypeRef;
}

/// An owned CF object (released on drop).
pub struct Owned(pub CFTypeRef);

impl Drop for Owned {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: we own one reference (a Create/Copy result).
            unsafe { CFRelease(self.0) };
        }
    }
}

// SAFETY: CF objects are thread-safe to retain/release and to read when immutable.
unsafe impl Send for Owned {}

/// A new CF string.
pub fn string(s: &str) -> Owned {
    let c = std::ffi::CString::new(s).unwrap_or_default();
    // SAFETY: a valid NUL-terminated UTF-8 C string.
    Owned(unsafe { CFStringCreateWithCString(std::ptr::null(), c.as_ptr(), UTF8) })
}

/// A CF string's contents.
///
/// # Safety
/// `s` must be a valid CFString.
pub unsafe fn to_string(s: CFTypeRef) -> String {
    // SAFETY: the caller passes a CFString; the buffer is sized for the encoding.
    unsafe {
        let len = CFStringGetLength(s);
        let size = CFStringGetMaximumSizeForEncoding(len, UTF8) + 1;
        let mut buf = vec![0 as c_char; size.max(1) as usize];
        if CFStringGetCString(s, buf.as_mut_ptr(), size, UTF8) == 0 {
            return String::new();
        }
        CStr::from_ptr(buf.as_ptr()).to_string_lossy().into_owned()
    }
}

/// A CFArray's items (borrowed from the array).
///
/// # Safety
/// `a` must be null or a valid CFArray, kept alive while the items are used.
pub unsafe fn array_items(a: CFTypeRef) -> Vec<CFTypeRef> {
    if a.is_null() {
        return vec![];
    }
    // SAFETY: a valid CFArray, indexed in bounds.
    unsafe {
        (0..CFArrayGetCount(a))
            .map(|i| CFArrayGetValueAtIndex(a, i))
            .collect()
    }
}

/// A property list as JSON. Data becomes its length (nothing here reads blobs); unknown
/// types become null.
///
/// # Safety
/// `cf` must be null or a valid CF object.
pub unsafe fn to_json(cf: CFTypeRef) -> Value {
    if cf.is_null() {
        return Value::Null;
    }
    // SAFETY: `cf` is a valid CF object; each branch checks its type first.
    unsafe {
        let ty = CFGetTypeID(cf);
        if ty == CFStringGetTypeID() {
            Value::String(to_string(cf))
        } else if ty == CFBooleanGetTypeID() {
            Value::Bool(CFBooleanGetValue(cf) != 0)
        } else if ty == CFNumberGetTypeID() {
            if CFNumberIsFloatType(cf) != 0 {
                let mut v = 0f64;
                CFNumberGetValue(cf, NUMBER_F64, (&mut v as *mut f64).cast());
                serde_json::Number::from_f64(v).map_or(Value::Null, Value::Number)
            } else {
                let mut v = 0i64;
                CFNumberGetValue(cf, NUMBER_I64, (&mut v as *mut i64).cast());
                Value::from(v)
            }
        } else if ty == CFDictionaryGetTypeID() {
            let n = CFDictionaryGetCount(cf).max(0) as usize;
            let mut keys = vec![std::ptr::null(); n];
            let mut values = vec![std::ptr::null(); n];
            CFDictionaryGetKeysAndValues(cf, keys.as_mut_ptr(), values.as_mut_ptr());
            let mut map = Map::new();
            for (k, v) in keys.into_iter().zip(values) {
                if CFGetTypeID(k) == CFStringGetTypeID() {
                    map.insert(to_string(k), to_json(v));
                }
            }
            Value::Object(map)
        } else if ty == CFArrayGetTypeID() {
            (0..CFArrayGetCount(cf))
                .map(|i| to_json(CFArrayGetValueAtIndex(cf, i)))
                .collect()
        } else if ty == CFDataGetTypeID() {
            Value::from(CFDataGetLength(cf) as i64)
        } else {
            Value::Null
        }
    }
}

type Callback = Arc<dyn Fn() + Send + Sync>;

/// Subscribers to one notification source, run on its run-loop thread.
#[derive(Default)]
pub struct Notifier {
    subs: Mutex<Vec<(u64, Callback)>>,
    next: Mutex<u64>,
}

/// Unsubscribes on drop.
pub struct Subscription {
    notifier: &'static Notifier,
    id: u64,
}

impl Drop for Subscription {
    fn drop(&mut self) {
        if let Ok(mut s) = self.notifier.subs.lock() {
            s.retain(|(i, _)| *i != self.id);
        }
    }
}

impl Notifier {
    pub fn subscribe(&'static self, f: impl Fn() + Send + Sync + 'static) -> Subscription {
        let id = {
            let mut n = self.next.lock().unwrap_or_else(|e| e.into_inner());
            *n += 1;
            *n
        };
        self.subs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((id, Arc::new(f)));
        Subscription { notifier: self, id }
    }

    pub fn notify(&self) {
        let subs: Vec<Callback> = self
            .subs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .map(|(_, f)| f.clone())
            .collect();
        for f in subs {
            f();
        }
    }
}

/// Starts (once per `started`) a thread that adds the source `make` creates to its own run loop
/// and runs it forever. `make` runs on that thread and returns an owned source, or null.
pub fn run_loop_thread(
    name: &str,
    started: &'static OnceLock<()>,
    make: impl FnOnce() -> CFTypeRef + Send + 'static,
) {
    started.get_or_init(|| {
        let spawned = std::thread::Builder::new()
            .name(name.to_string())
            .spawn(move || {
                let source = make();
                if source.is_null() {
                    tracing::warn!("no run-loop source; relying on polling");
                    return;
                }
                // SAFETY: a valid source added to this thread's run loop, which then runs for
                // the life of the process (the source is never released).
                unsafe {
                    CFRunLoopAddSource(CFRunLoopGetCurrent(), source, kCFRunLoopDefaultMode);
                    CFRunLoopRun();
                }
            });
        if let Err(e) = spawned {
            tracing::warn!("couldn't start the {name} thread: {e}");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strings_round_trip() {
        let s = string("héllo");
        // SAFETY: a CFString we just created.
        assert_eq!(unsafe { to_string(s.0) }, "héllo");
        // SAFETY: same.
        assert_eq!(unsafe { to_json(s.0) }, Value::String("héllo".into()));
        // SAFETY: null is allowed.
        assert_eq!(unsafe { to_json(std::ptr::null()) }, Value::Null);
    }
}
