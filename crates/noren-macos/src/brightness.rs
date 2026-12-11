//! Display brightness (NORE-322) through DisplayServices, a private framework `dlopen`ed at
//! runtime (ADR-008): the built-in panel, and Apple displays that DisplayServices can drive.
//! There's no change notification, so readers poll (a read is about 2.5 ms).
//!
//! Other external monitors go over DDC/CI ([`crate::ddc`], NORE-323).

use std::ffi::c_void;
use std::sync::OnceLock;

type GetBrightness = unsafe extern "C" fn(u32, *mut f32) -> i32;
type SetBrightness = unsafe extern "C" fn(u32, f32) -> i32;
type CanChange = unsafe extern "C" fn(u32) -> bool;

struct Ds {
    get: GetBrightness,
    set: SetBrightness,
    can_change: Option<CanChange>,
}

fn dlsym<T: Copy>(h: *mut c_void, name: &std::ffi::CStr) -> Option<T> {
    // SAFETY: looking up a symbol in a handle we opened.
    let p = unsafe { libc::dlsym(h, name.as_ptr()) };
    // SAFETY: callers name the matching function-pointer type.
    (!p.is_null()).then(|| unsafe { std::mem::transmute_copy::<*mut c_void, T>(&p) })
}

fn ds() -> Option<&'static Ds> {
    static DS: OnceLock<Option<Ds>> = OnceLock::new();
    DS.get_or_init(|| {
        // SAFETY: dlopen of a system framework; the handle lives for the process.
        let lib = unsafe {
            libc::dlopen(
                c"/System/Library/PrivateFrameworks/DisplayServices.framework/DisplayServices"
                    .as_ptr(),
                libc::RTLD_LAZY,
            )
        };
        if lib.is_null() {
            return None;
        }
        Some(Ds {
            get: dlsym(lib, c"DisplayServicesGetBrightness")?,
            set: dlsym(lib, c"DisplayServicesSetBrightness")?,
            can_change: dlsym(lib, c"DisplayServicesCanChangeBrightness"),
        })
    })
    .as_ref()
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGGetOnlineDisplayList(max: u32, displays: *mut u32, count: *mut u32) -> i32;
    fn CGDisplayIsBuiltin(display: u32) -> bool;
}

/// A display whose brightness can be read.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Panel {
    /// `CGDirectDisplayID`.
    pub id: u32,
    pub builtin: bool,
    /// 0…1.
    pub brightness: f32,
}

/// Whether DisplayServices drives display `id` (else it's DDC/CI's).
fn ds_drives(id: u32) -> bool {
    // SAFETY: a plain call on a display id.
    ds().is_some_and(|ds| ds.can_change.is_none_or(|f| unsafe { f(id) }))
}

/// The brightness of display `id` (0…1).
pub fn get(id: u32) -> Option<f32> {
    if !ds_drives(id) {
        return crate::ddc::get(id);
    }
    let ds = ds()?;
    let mut v = 0f32;
    // SAFETY: a plain call with an out-pointer to a live f32.
    let r = unsafe { (ds.get)(id, &mut v) };
    (r == 0 && v.is_finite()).then_some(v.clamp(0.0, 1.0))
}

/// Sets display `id`'s brightness (clamped to 0…1).
pub fn set(id: u32, value: f32) -> bool {
    if !ds_drives(id) {
        return crate::ddc::set(id, value);
    }
    let Some(ds) = ds() else { return false };
    // SAFETY: a plain call.
    unsafe { (ds.set)(id, value.clamp(0.0, 1.0)) == 0 }
}

/// Every online display whose brightness can be read (DisplayServices, then DDC/CI),
/// built-in first.
pub fn panels() -> Vec<Panel> {
    let mut out = ds_panels();
    for id in crate::ddc::displays() {
        if out.iter().any(|p| p.id == id) {
            continue;
        }
        if let Some(brightness) = crate::ddc::get(id) {
            out.push(Panel {
                id,
                builtin: false,
                brightness,
            });
        }
    }
    out
}

fn ds_panels() -> Vec<Panel> {
    let Some(ds) = ds() else { return vec![] };
    let mut ids = [0u32; 16];
    let mut n = 0u32;
    // SAFETY: the buffer holds 16 ids and `n` receives the count.
    if unsafe { CGGetOnlineDisplayList(16, ids.as_mut_ptr(), &mut n) } != 0 {
        return vec![];
    }
    let mut out: Vec<Panel> = ids[..n as usize]
        .iter()
        .filter(|&&id| {
            // SAFETY: a plain call on a display id CoreGraphics gave us.
            ds.can_change.is_none_or(|f| unsafe { f(id) })
        })
        .filter_map(|&id| {
            Some(Panel {
                id,
                // SAFETY: a plain CoreGraphics call.
                builtin: unsafe { CGDisplayIsBuiltin(id) },
                brightness: get(id)?,
            })
        })
        .collect();
    out.sort_by_key(|p| !p.builtin);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_panels() {
        // A headless CI Mac has none; this one has the built-in panel.
        for p in panels() {
            println!("{p:?}");
            assert!((0.0..=1.0).contains(&p.brightness));
        }
    }
}
