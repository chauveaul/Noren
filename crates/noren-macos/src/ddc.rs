//! External monitors' brightness over DDC/CI (NORE-323), on Apple Silicon: each external
//! display's `DCPAVServiceProxy` in the IORegistry gives an `IOAVService` that reads and
//! writes the monitor's I²C bus. `IOAVService*` are private IOKit symbols, looked up at
//! runtime (ADR-008); the packets are in `noren_core::ddc`.
//!
//! The registry lists each display's attributes (`DisplayAttributes` on `AppleCLCD2` /
//! `IOMobileFramebufferShim`) just before its `DCPAVServiceProxy`, which is how services are
//! matched to CoreGraphics displays (as MonitorControl does). Reads are slow (tens of ms) and
//! some monitors dislike being polled, so a monitor is read at most every 10 s; between reads
//! the last written value stands.
//!
//! Untested on hardware here (no external monitor was attached when this was written).

use std::ffi::{c_char, c_void, CStr};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use noren_core::ddc::{self, Ident};

use crate::cf::{self, CFTypeRef, Owned};

type CreateWithService = unsafe extern "C" fn(CFTypeRef, u32) -> CFTypeRef;
type I2c = unsafe extern "C" fn(CFTypeRef, u32, u32, *mut c_void, u32) -> i32;

struct Av {
    create: CreateWithService,
    read: I2c,
    write: I2c,
}

fn av() -> Option<&'static Av> {
    static AV: OnceLock<Option<Av>> = OnceLock::new();
    AV.get_or_init(|| {
        // SAFETY: dlopen of a system framework; the handle lives for the process.
        let lib = unsafe {
            libc::dlopen(
                c"/System/Library/Frameworks/IOKit.framework/IOKit".as_ptr(),
                libc::RTLD_LAZY,
            )
        };
        if lib.is_null() {
            return None;
        }
        let sym = |name: &CStr| {
            // SAFETY: looking up a symbol in a handle we opened.
            let p = unsafe { libc::dlsym(lib, name.as_ptr()) };
            (!p.is_null()).then_some(p)
        };
        // SAFETY: the symbols have these signatures (m1ddc, MonitorControl).
        unsafe {
            Some(Av {
                create: std::mem::transmute::<*mut c_void, CreateWithService>(sym(
                    c"IOAVServiceCreateWithService",
                )?),
                read: std::mem::transmute::<*mut c_void, I2c>(sym(c"IOAVServiceReadI2C")?),
                write: std::mem::transmute::<*mut c_void, I2c>(sym(c"IOAVServiceWriteI2C")?),
            })
        }
    })
    .as_ref()
}

#[link(name = "IOKit", kind = "framework")]
extern "C" {
    fn IORegistryCreateIterator(port: u32, plane: *const c_char, options: u32, it: *mut u32)
        -> i32;
    fn IOIteratorNext(it: u32) -> u32;
    fn IOObjectGetClass(o: u32, name: *mut c_char) -> i32;
    fn IORegistryEntryCreateCFProperty(
        entry: u32,
        key: CFTypeRef,
        alloc: CFTypeRef,
        opts: u32,
    ) -> CFTypeRef;
    fn IOObjectRelease(o: u32) -> i32;
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGGetOnlineDisplayList(max: u32, displays: *mut u32, count: *mut u32) -> i32;
    fn CGDisplayIsBuiltin(display: u32) -> bool;
    fn CGDisplayVendorNumber(display: u32) -> u32;
    fn CGDisplayModelNumber(display: u32) -> u32;
    fn CGDisplaySerialNumber(display: u32) -> u32;
}

struct Monitor {
    id: u32,
    service: Owned,
    max: u16,
    /// The last value read or written, and when it was read.
    value: Option<u16>,
    read_at: Option<Instant>,
}

#[derive(Default)]
struct State {
    /// The online display list the monitors were found for.
    online: Vec<u32>,
    monitors: Vec<Monitor>,
}

fn state() -> &'static Mutex<State> {
    static S: OnceLock<Mutex<State>> = OnceLock::new();
    S.get_or_init(Mutex::default)
}

const READ_EVERY: Duration = Duration::from_secs(10);
const WAIT: Duration = Duration::from_millis(50);

fn online() -> Vec<u32> {
    let mut ids = [0u32; 16];
    let mut n = 0u32;
    // SAFETY: the buffer holds 16 ids and `n` receives the count.
    if unsafe { CGGetOnlineDisplayList(16, ids.as_mut_ptr(), &mut n) } != 0 {
        return vec![];
    }
    ids[..n as usize].to_vec()
}

fn property(entry: u32, key: &str) -> serde_json::Value {
    let k = cf::string(key);
    // SAFETY: a registry entry we hold; the property is released by Owned.
    unsafe {
        let v = Owned(IORegistryEntryCreateCFProperty(
            entry,
            k.0,
            std::ptr::null(),
            0,
        ));
        cf::to_json(v.0)
    }
}

/// A display's EDID numbers from its `ProductAttributes`. The vendor is
/// `LegacyManufacturerID` (CoreGraphics' vendor number) or a three-letter `ManufacturerID`;
/// newer entries give an OUI there instead. `ProductID` counts only as a 16-bit EDID product
/// code: Apple's panels put an ASCII model string in it.
fn ident(pa: &serde_json::Value) -> Option<Ident> {
    let vendor = pa["LegacyManufacturerID"]
        .as_u64()
        .map(|v| v as u32)
        .or_else(|| pa["ManufacturerID"].as_str().and_then(ddc::eisa_id))?;
    let model = pa["ProductID"].as_u64().filter(|&p| p <= 0xFFFF)? as u32;
    Some(Ident {
        vendor,
        model,
        serial: pa["SerialNumber"].as_u64().unwrap_or(0) as u32,
    })
}

/// The external displays' I²C services in registry order, each with the EDID numbers of the
/// display attributes listed before it.
fn services(av: &Av) -> Vec<(Option<Ident>, Owned)> {
    let mut out = vec![];
    let mut attrs: Option<Ident> = None;
    // SAFETY: a standard registry walk; every entry is released.
    unsafe {
        let mut it = 0u32;
        if IORegistryCreateIterator(0, c"IOService".as_ptr(), 1, &mut it) != 0 {
            return out;
        }
        loop {
            let e = IOIteratorNext(it);
            if e == 0 {
                break;
            }
            let mut class = [0 as c_char; 128];
            IOObjectGetClass(e, class.as_mut_ptr());
            match CStr::from_ptr(class.as_ptr()).to_bytes() {
                b"AppleCLCD2" | b"IOMobileFramebufferShim" => {
                    attrs = ident(&property(e, "DisplayAttributes")["ProductAttributes"]);
                }
                b"DCPAVServiceProxy" => {
                    // The attributes before it are this display's, external or not.
                    let a = attrs.take();
                    if property(e, "Location").as_str() == Some("External") {
                        let s = (av.create)(std::ptr::null(), e);
                        if !s.is_null() {
                            out.push((a, Owned(s)));
                        }
                    }
                }
                _ => {}
            }
            IOObjectRelease(e);
        }
        IOObjectRelease(it);
    }
    out
}

/// Re-finds the monitors when the display list changed.
fn refresh(st: &mut State) {
    let now = online();
    if now == st.online {
        return;
    }
    st.online = now.clone();
    st.monitors.clear();
    let Some(av) = av() else { return };
    let externals: Vec<(u32, Ident)> = now
        .iter()
        // SAFETY: plain CoreGraphics calls on ids it gave us.
        .filter(|&&id| unsafe { !CGDisplayIsBuiltin(id) })
        // SAFETY: as above.
        .map(|&id| unsafe {
            (
                id,
                Ident {
                    vendor: CGDisplayVendorNumber(id),
                    model: CGDisplayModelNumber(id),
                    serial: CGDisplaySerialNumber(id),
                },
            )
        })
        .collect();
    if externals.is_empty() {
        return;
    }
    let mut found = services(av);
    let idents: Vec<Option<Ident>> = found.iter().map(|(i, _)| *i).collect();
    let mut pairs = ddc::pair(&idents, &externals);
    // Take the services out from the back so the indices stay valid.
    pairs.sort_by_key(|&(i, _)| std::cmp::Reverse(i));
    for (i, id) in pairs {
        let (_, service) = found.swap_remove(i);
        tracing::info!(display = id, "DDC/CI brightness available");
        st.monitors.push(Monitor {
            id,
            service,
            max: 100,
            value: None,
            read_at: None,
        });
    }
}

fn write(av: &Av, service: CFTypeRef, packet: &[u8]) -> bool {
    let mut buf = packet.to_vec();
    let mut ok = false;
    // Two tries, as m1ddc does: some monitors drop the first packet.
    for _ in 0..2 {
        std::thread::sleep(Duration::from_millis(10));
        // SAFETY: a live IOAVService and a buffer of the given length.
        ok |= unsafe {
            (av.write)(
                service,
                ddc::CHIP_ADDRESS as u32,
                ddc::DATA_ADDRESS as u32,
                buf.as_mut_ptr().cast(),
                buf.len() as u32,
            )
        } == 0;
    }
    ok
}

fn read_brightness(av: &Av, service: CFTypeRef) -> Option<(u16, u16)> {
    if !write(av, service, &ddc::get_vcp(ddc::VCP_BRIGHTNESS)) {
        return None;
    }
    std::thread::sleep(WAIT);
    let mut r = [0u8; 12];
    // SAFETY: a live IOAVService and a 12-byte buffer.
    let err = unsafe {
        // m1ddc reads at the same data address it writes to.
        (av.read)(
            service,
            ddc::CHIP_ADDRESS as u32,
            ddc::DATA_ADDRESS as u32,
            r.as_mut_ptr().cast(),
            r.len() as u32,
        )
    };
    (err == 0)
        .then(|| ddc::parse_vcp_reply(ddc::VCP_BRIGHTNESS, &r))
        .flatten()
}

/// External displays with a DDC/CI service (display ids).
pub fn displays() -> Vec<u32> {
    let mut st = state().lock().unwrap_or_else(|e| e.into_inner());
    refresh(&mut st);
    st.monitors.iter().map(|m| m.id).collect()
}

/// Display `id`'s brightness (0…1), read at most every 10 s.
pub fn get(id: u32) -> Option<f32> {
    let av = av()?;
    let mut st = state().lock().unwrap_or_else(|e| e.into_inner());
    refresh(&mut st);
    let m = st.monitors.iter_mut().find(|m| m.id == id)?;
    if m.read_at.is_none_or(|t| t.elapsed() >= READ_EVERY) {
        m.read_at = Some(Instant::now());
        if let Some((cur, max)) = read_brightness(av, m.service.0) {
            m.value = Some(cur);
            m.max = max;
        }
    }
    m.value.map(|v| v as f32 / m.max as f32)
}

/// Sets display `id`'s brightness (0…1).
pub fn set(id: u32, value: f32) -> bool {
    let Some(av) = av() else { return false };
    let mut st = state().lock().unwrap_or_else(|e| e.into_inner());
    refresh(&mut st);
    let Some(m) = st.monitors.iter_mut().find(|m| m.id == id) else {
        return false;
    };
    let v = (value.clamp(0.0, 1.0) * m.max as f32).round() as u16;
    let ok = write(av, m.service.0, &ddc::set_vcp(ddc::VCP_BRIGHTNESS, v));
    if ok {
        m.value = Some(v);
    }
    ok
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    #[test]
    fn idents_from_product_attributes() {
        // An external monitor's entry, and this Mac's built-in panel (recorded).
        assert_eq!(
            super::ident(&json!({"ManufacturerID": "DEL", "ProductID": 41202, "SerialNumber": 7})),
            Some(super::Ident {
                vendor: 0x10AC,
                model: 41202,
                serial: 7
            })
        );
        let builtin = json!({"LegacyManufacturerID": 1552, "ManufacturerID": "00-10-fa",
            "ProductID": 57403046442049u64});
        assert_eq!(super::ident(&builtin), None, "ASCII product id: unknown");
        assert_eq!(
            super::ident(
                &json!({"LegacyManufacturerID": 7789, "ManufacturerID": "00-e0-4c", "ProductID": 23305})
            ),
            Some(super::Ident {
                vendor: 7789,
                model: 23305,
                serial: 0
            })
        );
    }

    #[test]
    fn walks_the_registry() {
        // With no external monitor this finds nothing, and must not crash or block.
        let found = super::displays();
        println!("DDC displays: {found:?}");
    }
}
