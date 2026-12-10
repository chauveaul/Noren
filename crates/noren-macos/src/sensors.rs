//! Temperature sensors (NORE-316/317), for the `temperature` module and `noren sensors`.
//!
//! - Apple Silicon: the HID event system's temperature services (`IOHIDEventSystemClient`, an
//!   IOKit SPI `dlsym`ed at runtime, ADR-008): `PMU tdie1`…, `PMU tdev1`…, `NAND CH0 temp`.
//!   No permission or entitlement.
//! - Intel: the SMC (`AppleSMC` user client), every `T…` key (`TC0P` CPU proximity, `TC0D`
//!   CPU die, `TG0P` GPU, …). Apple Silicon has an SMC too; [`smc_temperatures`] reads it there
//!   as well, which is how this path is tested.
//!
//! Readings outside -40…150 °C are dropped: unused channels report about -9200 °C.

use std::ffi::{c_char, c_void, CStr};
use std::sync::OnceLock;

use crate::cf::{self, CFTypeRef, Owned};

/// One sensor's reading.
#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    /// `PMU tdie1` (HID) or `TC0P` (SMC). Several HID services can share a name.
    pub name: String,
    pub celsius: f64,
}

fn plausible(c: f64) -> bool {
    (-40.0..=150.0).contains(&c)
}

/// Every temperature sensor: HID on Apple Silicon, the SMC when HID has none (Intel).
pub fn temperatures() -> Vec<Reading> {
    let hid = hid_temperatures();
    if hid.is_empty() {
        smc_temperatures()
    } else {
        hid
    }
}

// ---------------- HID (Apple Silicon) ----------------

type Create = unsafe extern "C" fn(CFTypeRef) -> CFTypeRef;
type SetMatching = unsafe extern "C" fn(CFTypeRef, CFTypeRef) -> i32;
type CopyServices = unsafe extern "C" fn(CFTypeRef) -> CFTypeRef;
type CopyProperty = unsafe extern "C" fn(CFTypeRef, CFTypeRef) -> CFTypeRef;
type CopyEvent = unsafe extern "C" fn(CFTypeRef, i64, i32, i64) -> CFTypeRef;
type GetFloat = unsafe extern "C" fn(CFTypeRef, i32) -> f64;

struct Hid {
    create: Create,
    set_matching: SetMatching,
    copy_services: CopyServices,
    copy_property: CopyProperty,
    copy_event: CopyEvent,
    get_float: GetFloat,
}

fn dlsym<T: Copy>(h: *mut c_void, name: &CStr) -> Option<T> {
    // SAFETY: looking up a symbol in a handle we opened.
    let p = unsafe { libc::dlsym(h, name.as_ptr()) };
    // SAFETY: callers name the matching function-pointer type.
    (!p.is_null()).then(|| unsafe { std::mem::transmute_copy::<*mut c_void, T>(&p) })
}

fn hid() -> Option<&'static Hid> {
    static HID: OnceLock<Option<Hid>> = OnceLock::new();
    HID.get_or_init(|| {
        // SAFETY: dlopen of a system framework; the handle is kept for the process lifetime.
        let lib = unsafe {
            libc::dlopen(
                c"/System/Library/Frameworks/IOKit.framework/IOKit".as_ptr(),
                libc::RTLD_LAZY,
            )
        };
        if lib.is_null() {
            return None;
        }
        Some(Hid {
            create: dlsym(lib, c"IOHIDEventSystemClientCreate")?,
            set_matching: dlsym(lib, c"IOHIDEventSystemClientSetMatching")?,
            copy_services: dlsym(lib, c"IOHIDEventSystemClientCopyServices")?,
            copy_property: dlsym(lib, c"IOHIDServiceClientCopyProperty")?,
            copy_event: dlsym(lib, c"IOHIDServiceClientCopyEvent")?,
            get_float: dlsym(lib, c"IOHIDEventGetFloatValue")?,
        })
    })
    .as_ref()
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFDictionaryCreate(
        alloc: CFTypeRef,
        keys: *const CFTypeRef,
        values: *const CFTypeRef,
        count: isize,
        key_callbacks: *const c_void,
        value_callbacks: *const c_void,
    ) -> CFTypeRef;
    fn CFNumberCreate(alloc: CFTypeRef, ty: isize, value: *const c_void) -> CFTypeRef;
    static kCFTypeDictionaryKeyCallBacks: c_void;
    static kCFTypeDictionaryValueCallBacks: c_void;
}

/// `kCFNumberSInt32Type`.
const CF_SINT32: isize = 3;
/// `kIOHIDEventTypeTemperature`.
const HID_TEMPERATURE: i64 = 15;

/// The HID temperature services (empty on Intel, or if the SPI is gone).
pub fn hid_temperatures() -> Vec<Reading> {
    let Some(h) = hid() else { return vec![] };
    let mut out = vec![];
    // SAFETY: private but long-stable SPI (stats, macmon) with matching signatures; every
    // Create/Copy result is owned and released.
    unsafe {
        let client = Owned((h.create)(std::ptr::null()));
        if client.0.is_null() {
            return out;
        }
        let (page, usage) = (0xff00i32, 5i32);
        let keys = [cf::string("PrimaryUsagePage"), cf::string("PrimaryUsage")];
        let values = [
            Owned(CFNumberCreate(
                std::ptr::null(),
                CF_SINT32,
                &page as *const _ as _,
            )),
            Owned(CFNumberCreate(
                std::ptr::null(),
                CF_SINT32,
                &usage as *const _ as _,
            )),
        ];
        let k: Vec<CFTypeRef> = keys.iter().map(|o| o.0).collect();
        let v: Vec<CFTypeRef> = values.iter().map(|o| o.0).collect();
        let matching = Owned(CFDictionaryCreate(
            std::ptr::null(),
            k.as_ptr(),
            v.as_ptr(),
            k.len() as isize,
            &kCFTypeDictionaryKeyCallBacks,
            &kCFTypeDictionaryValueCallBacks,
        ));
        (h.set_matching)(client.0, matching.0);
        let services = Owned((h.copy_services)(client.0));
        if services.0.is_null() {
            return out;
        }
        let product = cf::string("Product");
        for s in cf::array_items(services.0) {
            let name = Owned((h.copy_property)(s, product.0));
            let name = if name.0.is_null() {
                continue;
            } else {
                cf::to_string(name.0)
            };
            let ev = Owned((h.copy_event)(s, HID_TEMPERATURE, 0, 0));
            if ev.0.is_null() {
                continue;
            }
            let c = (h.get_float)(ev.0, (HID_TEMPERATURE << 16) as i32);
            if plausible(c) {
                out.push(Reading { name, celsius: c });
            }
        }
    }
    out
}

// ---------------- SMC (Intel) ----------------

#[link(name = "IOKit", kind = "framework")]
extern "C" {
    fn IOServiceMatching(name: *const c_char) -> CFTypeRef;
    fn IOServiceGetMatchingService(main_port: u32, matching: CFTypeRef) -> u32;
    fn IOServiceOpen(service: u32, task: u32, kind: u32, connect: *mut u32) -> i32;
    fn IOServiceClose(connect: u32) -> i32;
    fn IOObjectRelease(object: u32) -> i32;
    fn IOConnectCallStructMethod(
        connect: u32,
        selector: u32,
        input: *const c_void,
        input_size: usize,
        output: *mut c_void,
        output_size: *mut usize,
    ) -> i32;
}

extern "C" {
    static mach_task_self_: u32;
}

/// `SMCKeyData_t` from AppleSMC's user client (as in smcFanControl), 80 bytes.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SmcKeyData {
    key: u32,
    vers: [u8; 6],
    plimit: [u16; 8],
    key_info: SmcKeyInfo,
    result: u8,
    status: u8,
    data8: u8,
    data32: u32,
    bytes: [u8; 32],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SmcKeyInfo {
    data_size: u32,
    data_type: u32,
    attributes: u8,
}

const SMC_HANDLE_YPC_EVENT: u32 = 2;
const SMC_READ_KEY: u8 = 5;
const SMC_GET_KEY_FROM_INDEX: u8 = 8;
const SMC_GET_KEY_INFO: u8 = 9;

fn fourcc(s: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*s)
}

fn fourcc_str(v: u32) -> String {
    String::from_utf8_lossy(&v.to_be_bytes()).into_owned()
}

/// Decodes an SMC value: `sp78` (signed 7.8 fixed), `flt ` (f32), `fpe2`, `ui8 `/`ui16`/`ui32`.
pub fn smc_decode(data_type: &str, bytes: &[u8]) -> Option<f64> {
    let b = |n: usize| bytes.get(..n);
    Some(match data_type {
        "sp78" => i16::from_be_bytes(b(2)?.try_into().ok()?) as f64 / 256.0,
        "flt " => f32::from_le_bytes(b(4)?.try_into().ok()?) as f64,
        "fpe2" => u16::from_be_bytes(b(2)?.try_into().ok()?) as f64 / 4.0,
        "ui8 " => *bytes.first()? as f64,
        "ui16" => u16::from_be_bytes(b(2)?.try_into().ok()?) as f64,
        "ui32" => u32::from_be_bytes(b(4)?.try_into().ok()?) as f64,
        _ => return None,
    })
}

struct Smc(u32);

impl Drop for Smc {
    fn drop(&mut self) {
        // SAFETY: a connection we opened.
        unsafe { IOServiceClose(self.0) };
    }
}

impl Smc {
    fn open() -> Option<Smc> {
        // SAFETY: plain IOKit calls; the service object is released after opening.
        unsafe {
            let service = IOServiceGetMatchingService(0, IOServiceMatching(c"AppleSMC".as_ptr()));
            if service == 0 {
                return None;
            }
            let mut conn = 0u32;
            let r = IOServiceOpen(service, mach_task_self_, 0, &mut conn);
            IOObjectRelease(service);
            (r == 0).then_some(Smc(conn))
        }
    }

    fn call(&self, input: &SmcKeyData) -> Option<SmcKeyData> {
        let mut out = SmcKeyData::default();
        let mut size = std::mem::size_of::<SmcKeyData>();
        // SAFETY: both buffers are SmcKeyData-sized, as the user client expects.
        let r = unsafe {
            IOConnectCallStructMethod(
                self.0,
                SMC_HANDLE_YPC_EVENT,
                input as *const _ as *const c_void,
                std::mem::size_of::<SmcKeyData>(),
                &mut out as *mut _ as *mut c_void,
                &mut size,
            )
        };
        (r == 0 && out.result == 0).then_some(out)
    }

    fn info(&self, key: u32) -> Option<SmcKeyInfo> {
        self.call(&SmcKeyData {
            key,
            data8: SMC_GET_KEY_INFO,
            ..Default::default()
        })
        .map(|o| o.key_info)
    }

    /// A key's type and raw bytes.
    fn read(&self, key: u32) -> Option<(String, Vec<u8>)> {
        let info = self.info(key)?;
        let out = self.call(&SmcKeyData {
            key,
            key_info: info,
            data8: SMC_READ_KEY,
            ..Default::default()
        })?;
        let n = (info.data_size as usize).min(32);
        Some((fourcc_str(info.data_type), out.bytes[..n].to_vec()))
    }

    fn key_at(&self, index: u32) -> Option<u32> {
        self.call(&SmcKeyData {
            data8: SMC_GET_KEY_FROM_INDEX,
            data32: index,
            ..Default::default()
        })
        .map(|o| o.key)
    }

    fn key_count(&self) -> u32 {
        self.read(fourcc(b"#KEY"))
            .and_then(|(_, b)| {
                b.get(..4)
                    .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
            })
            .unwrap_or(0)
    }
}

/// Every SMC temperature key (`T…`) with a plausible value.
pub fn smc_temperatures() -> Vec<Reading> {
    let Some(smc) = Smc::open() else {
        return vec![];
    };
    // The key list doesn't change while running: enumerate it once.
    static KEYS: OnceLock<Vec<u32>> = OnceLock::new();
    let keys = KEYS.get_or_init(|| {
        (0..smc.key_count())
            .filter_map(|i| smc.key_at(i))
            .filter(|k| k.to_be_bytes()[0] == b'T')
            .collect()
    });
    keys.iter()
        .filter_map(|&k| {
            let (ty, bytes) = smc.read(k)?;
            let c = smc_decode(&ty, &bytes)?;
            plausible(c).then(|| Reading {
                name: fourcc_str(k),
                celsius: c,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smc_values_decode() {
        assert_eq!(smc_decode("sp78", &[0x2a, 0x80]), Some(42.5));
        assert_eq!(smc_decode("flt ", &41.25f32.to_le_bytes()), Some(41.25));
        assert_eq!(smc_decode("fpe2", &[0x00, 0x0a]), Some(2.5));
        assert_eq!(smc_decode("ch8*", &[1]), None);
        assert_eq!(std::mem::size_of::<SmcKeyData>(), 80);
    }

    #[test]
    fn reads_sensors() {
        // Shapes only: CI Macs may have neither source.
        for r in temperatures() {
            assert!(plausible(r.celsius), "{r:?}");
        }
        for r in smc_temperatures().iter().take(5) {
            println!("smc {r:?}");
        }
    }
}
