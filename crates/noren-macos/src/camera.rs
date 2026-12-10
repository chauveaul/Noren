//! Whether a camera is in use (for `privacy`), through CoreMediaIO's
//! `kCMIODevicePropertyDeviceIsRunningSomewhere`. Public API, no permission.

use std::ffi::c_void;

#[repr(C)]
struct Address {
    selector: u32,
    scope: u32,
    element: u32,
}

#[link(name = "CoreMediaIO", kind = "framework")]
extern "C" {
    fn CMIOObjectGetPropertyDataSize(
        obj: u32,
        addr: *const Address,
        qual_size: u32,
        qual: *const c_void,
        size: *mut u32,
    ) -> i32;
    fn CMIOObjectGetPropertyData(
        obj: u32,
        addr: *const Address,
        qual_size: u32,
        qual: *const c_void,
        size: u32,
        used: *mut u32,
        data: *mut c_void,
    ) -> i32;
}

const fn fourcc(s: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*s)
}

fn property(obj: u32, selector: &[u8; 4]) -> Vec<u32> {
    let a = Address {
        selector: fourcc(selector),
        scope: fourcc(b"glob"),
        element: 0,
    };
    let mut size = 0u32;
    // SAFETY: a size query, then a read into a buffer of that size.
    unsafe {
        if CMIOObjectGetPropertyDataSize(obj, &a, 0, std::ptr::null(), &mut size) != 0 {
            return vec![];
        }
        let mut out = vec![0u32; size as usize / 4];
        let mut used = 0u32;
        if CMIOObjectGetPropertyData(
            obj,
            &a,
            0,
            std::ptr::null(),
            size,
            &mut used,
            out.as_mut_ptr() as *mut c_void,
        ) != 0
        {
            return vec![];
        }
        out.truncate(used as usize / 4);
        out
    }
}

/// Whether any camera (including virtual ones) is running.
pub fn in_use() -> bool {
    property(1, b"dev#")
        .into_iter()
        .any(|d| property(d, b"gone").first().copied().unwrap_or(0) != 0)
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_cameras() {
        let _ = super::in_use();
    }
}
