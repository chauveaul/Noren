//! CoreAudio (NORE-341/345/346/350): default devices, volume, mute, data source and transport,
//! setting them, and change notifications. Plain data out.

use std::collections::HashSet;
use std::ffi::c_void;
use std::sync::{Mutex, OnceLock};

use crate::cf::{self, CFTypeRef, Notifier, Owned};

type ObjectId = u32;

#[repr(C)]
#[derive(Clone, Copy)]
struct Address {
    selector: u32,
    scope: u32,
    element: u32,
}

type Listener = extern "C" fn(ObjectId, u32, *const Address, *mut c_void) -> i32;

#[link(name = "CoreAudio", kind = "framework")]
extern "C" {
    fn AudioObjectHasProperty(obj: ObjectId, addr: *const Address) -> u8;
    fn AudioObjectIsPropertySettable(obj: ObjectId, addr: *const Address, out: *mut u8) -> i32;
    fn AudioObjectGetPropertyDataSize(
        obj: ObjectId,
        addr: *const Address,
        qual_size: u32,
        qual: *const c_void,
        size: *mut u32,
    ) -> i32;
    fn AudioObjectGetPropertyData(
        obj: ObjectId,
        addr: *const Address,
        qual_size: u32,
        qual: *const c_void,
        size: *mut u32,
        data: *mut c_void,
    ) -> i32;
    fn AudioObjectSetPropertyData(
        obj: ObjectId,
        addr: *const Address,
        qual_size: u32,
        qual: *const c_void,
        size: u32,
        data: *const c_void,
    ) -> i32;
    fn AudioObjectAddPropertyListener(
        obj: ObjectId,
        addr: *const Address,
        listener: Listener,
        client: *mut c_void,
    ) -> i32;
}

const fn fourcc(s: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*s)
}

const SYSTEM: ObjectId = 1;
const GLOBAL: u32 = fourcc(b"glob");
const OUTPUT: u32 = fourcc(b"outp");
const INPUT: u32 = fourcc(b"inpt");
const DEFAULT_OUTPUT: u32 = fourcc(b"dOut");
const DEFAULT_INPUT: u32 = fourcc(b"dIn ");
const DEVICES: u32 = fourcc(b"dev#");
const VOLUME: u32 = fourcc(b"volm");
const MUTE: u32 = fourcc(b"mute");
const DATA_SOURCE: u32 = fourcc(b"ssrc");
const TRANSPORT: u32 = fourcc(b"tran");
const NAME: u32 = fourcc(b"lnam");
const UID: u32 = fourcc(b"uid ");
const STREAMS: u32 = fourcc(b"stm#");
const STEREO: u32 = fourcc(b"dch2");

fn scope(input: bool) -> u32 {
    if input {
        INPUT
    } else {
        OUTPUT
    }
}

fn addr(selector: u32, scope: u32, element: u32) -> Address {
    Address {
        selector,
        scope,
        element,
    }
}

fn has(obj: ObjectId, a: Address) -> bool {
    // SAFETY: a plain property query.
    unsafe { AudioObjectHasProperty(obj, &a) != 0 }
}

fn settable(obj: ObjectId, a: Address) -> bool {
    let mut out = 0u8;
    // SAFETY: a plain property query.
    unsafe { AudioObjectIsPropertySettable(obj, &a, &mut out) == 0 && out != 0 }
}

fn get<T: Copy + Default>(obj: ObjectId, a: Address) -> Option<T> {
    if !has(obj, a) {
        return None;
    }
    let mut v = T::default();
    let mut size = std::mem::size_of::<T>() as u32;
    // SAFETY: `v` has room for `size` bytes of a fixed-size property.
    let r = unsafe {
        AudioObjectGetPropertyData(
            obj,
            &a,
            0,
            std::ptr::null(),
            &mut size,
            (&mut v as *mut T).cast(),
        )
    };
    (r == 0).then_some(v)
}

fn set<T: Copy>(obj: ObjectId, a: Address, v: T) -> bool {
    // SAFETY: `v` is a fixed-size property value of the right type.
    unsafe {
        AudioObjectSetPropertyData(
            obj,
            &a,
            0,
            std::ptr::null(),
            std::mem::size_of::<T>() as u32,
            (&v as *const T).cast(),
        ) == 0
    }
}

fn get_u32s(obj: ObjectId, a: Address) -> Vec<u32> {
    let mut size = 0u32;
    // SAFETY: size query, then a buffer of that size.
    unsafe {
        if AudioObjectGetPropertyDataSize(obj, &a, 0, std::ptr::null(), &mut size) != 0 {
            return vec![];
        }
        let mut v = vec![0u32; size as usize / 4];
        if AudioObjectGetPropertyData(
            obj,
            &a,
            0,
            std::ptr::null(),
            &mut size,
            v.as_mut_ptr().cast(),
        ) != 0
        {
            return vec![];
        }
        v.truncate(size as usize / 4);
        v
    }
}

fn get_string(obj: ObjectId, a: Address) -> Option<String> {
    let s: usize = get(obj, a)?;
    if s == 0 {
        return None;
    }
    let owned = Owned(s as CFTypeRef);
    // SAFETY: the property is a CFString we now own.
    Some(unsafe { cf::to_string(owned.0) })
}

/// The default output (or input) device.
pub fn default_device(input: bool) -> Option<ObjectId> {
    let sel = if input { DEFAULT_INPUT } else { DEFAULT_OUTPUT };
    get::<u32>(SYSTEM, addr(sel, GLOBAL, 0)).filter(|d| *d != 0)
}

/// Makes `device` the default output (or input).
pub fn set_default(device: ObjectId, input: bool) -> bool {
    let sel = if input { DEFAULT_INPUT } else { DEFAULT_OUTPUT };
    set(SYSTEM, addr(sel, GLOBAL, 0), device)
}

/// One audio device.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Device {
    pub id: u32,
    pub name: String,
    pub uid: String,
    /// The transport FourCC as text: `bltn`, `blue`, `blea`, `usb `, `hdmi`, `dprt`, `airp`,
    /// `virt`, `aggr`, `thun`.
    pub transport: String,
    pub outputs: bool,
    pub inputs: bool,
}

fn fourcc_text(v: u32) -> String {
    String::from_utf8_lossy(&v.to_be_bytes()).into_owned()
}

pub fn device(id: ObjectId) -> Device {
    Device {
        id,
        name: get_string(id, addr(NAME, GLOBAL, 0)).unwrap_or_default(),
        uid: get_string(id, addr(UID, GLOBAL, 0)).unwrap_or_default(),
        transport: get::<u32>(id, addr(TRANSPORT, GLOBAL, 0))
            .map(fourcc_text)
            .unwrap_or_default(),
        outputs: !get_u32s(id, addr(STREAMS, OUTPUT, 0)).is_empty(),
        inputs: !get_u32s(id, addr(STREAMS, INPUT, 0)).is_empty(),
    }
}

pub fn devices() -> Vec<Device> {
    get_u32s(SYSTEM, addr(DEVICES, GLOBAL, 0))
        .into_iter()
        .map(device)
        .collect()
}

/// The elements carrying volume: the main one, or the stereo pair.
fn volume_elements(dev: ObjectId, input: bool) -> Vec<u32> {
    let sc = scope(input);
    if has(dev, addr(VOLUME, sc, 0)) {
        return vec![0];
    }
    let pair: [u32; 2] = get(dev, addr(STEREO, sc, 0)).unwrap_or([1, 2]);
    pair.into_iter()
        .filter(|e| has(dev, addr(VOLUME, sc, *e)))
        .collect()
}

/// The volume (0..=1, averaged over channels), or `None` when the device has no software
/// volume.
pub fn volume(dev: ObjectId, input: bool) -> Option<f32> {
    let els = volume_elements(dev, input);
    let vals: Vec<f32> = els
        .iter()
        .filter_map(|e| get::<f32>(dev, addr(VOLUME, scope(input), *e)))
        .collect();
    (!vals.is_empty()).then(|| vals.iter().sum::<f32>() / vals.len() as f32)
}

/// Sets every volume channel; `false` if the device has none that's settable.
pub fn set_volume(dev: ObjectId, input: bool, v: f32) -> bool {
    let v = v.clamp(0.0, 1.0);
    let mut any = false;
    for e in volume_elements(dev, input) {
        let a = addr(VOLUME, scope(input), e);
        if settable(dev, a) {
            any |= set(dev, a, v);
        }
    }
    any
}

pub fn muted(dev: ObjectId, input: bool) -> Option<bool> {
    get::<u32>(dev, addr(MUTE, scope(input), 0)).map(|m| m != 0)
}

pub fn set_muted(dev: ObjectId, input: bool, m: bool) -> bool {
    let a = addr(MUTE, scope(input), 0);
    settable(dev, a) && set(dev, a, u32::from(m))
}

/// The data source FourCC as text (`ispk` built-in speakers, `hdpn` headphones, `imic`).
pub fn data_source(dev: ObjectId, input: bool) -> Option<String> {
    get::<u32>(dev, addr(DATA_SOURCE, scope(input), 0)).map(fourcc_text)
}

// ---------- notifications ----------

static CHANGES: OnceLock<&'static Notifier> = OnceLock::new();
/// (object, selector, scope, element) already listened to.
type Watched = HashSet<(ObjectId, u32, u32, u32)>;
static WATCHED: Mutex<Option<Watched>> = Mutex::new(None);

extern "C" fn changed(obj: ObjectId, n: u32, addrs: *const Address, _: *mut c_void) -> i32 {
    // SAFETY: CoreAudio passes `n` addresses.
    let list = unsafe { std::slice::from_raw_parts(addrs, n as usize) };
    if obj == SYSTEM && list.iter().any(|a| a.selector == DEVICES) {
        watch_devices();
    }
    if let Some(n) = CHANGES.get() {
        n.notify();
    }
    0
}

fn listen(obj: ObjectId, a: Address) {
    if !has(obj, a) {
        return;
    }
    let key = (obj, a.selector, a.scope, a.element);
    let mut w = WATCHED.lock().unwrap_or_else(|e| e.into_inner());
    let set = w.get_or_insert_with(HashSet::new);
    if set.insert(key) {
        // SAFETY: a plain function listener with no client data, never removed.
        unsafe { AudioObjectAddPropertyListener(obj, &a, changed, std::ptr::null_mut()) };
    }
}

/// Listens to every device's volume, mute and data source (new devices too).
fn watch_devices() {
    for d in get_u32s(SYSTEM, addr(DEVICES, GLOBAL, 0)) {
        for sc in [OUTPUT, INPUT] {
            for e in [0, 1, 2] {
                listen(d, addr(VOLUME, sc, e));
            }
            listen(d, addr(MUTE, sc, 0));
            listen(d, addr(DATA_SOURCE, sc, 0));
        }
    }
}

/// Calls `f` (on a CoreAudio thread) when a default device, a device list, or a device's
/// volume, mute or data source changes.
pub fn on_change(f: impl Fn() + Send + Sync + 'static) -> cf::Subscription {
    let notifier = *CHANGES.get_or_init(|| {
        for sel in [DEFAULT_OUTPUT, DEFAULT_INPUT, DEVICES] {
            listen(SYSTEM, addr(sel, GLOBAL, 0));
        }
        watch_devices();
        Box::leak(Box::default())
    });
    notifier.subscribe(f)
}

/// A process using audio (macOS 14.2+'s process objects; empty before that).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioProcess {
    pub pid: i32,
    pub bundle: String,
    /// Recording.
    pub input: bool,
    /// Playing.
    pub output: bool,
}

/// The processes recording or playing audio right now (for `privacy`).
pub fn audio_processes() -> Vec<AudioProcess> {
    get_u32s(SYSTEM, addr(fourcc(b"prs#"), GLOBAL, 0))
        .into_iter()
        .filter_map(|p| {
            let input = get::<u32>(p, addr(fourcc(b"piri"), GLOBAL, 0)).unwrap_or(0) != 0;
            let output = get::<u32>(p, addr(fourcc(b"piro"), GLOBAL, 0)).unwrap_or(0) != 0;
            if !input && !output {
                return None;
            }
            Some(AudioProcess {
                pid: get::<i32>(p, addr(fourcc(b"ppid"), GLOBAL, 0)).unwrap_or(-1),
                bundle: get_string(p, addr(fourcc(b"pbid"), GLOBAL, 0)).unwrap_or_default(),
                input,
                output,
            })
        })
        .collect()
}

/// Whether any input device is running somewhere (some app has the mic open).
pub fn input_running() -> bool {
    get_u32s(SYSTEM, addr(DEVICES, GLOBAL, 0))
        .into_iter()
        .filter(|&d| !get_u32s(d, addr(fourcc(b"stm#"), INPUT, 0)).is_empty())
        .any(|d| get::<u32>(d, addr(fourcc(b"gone"), GLOBAL, 0)).unwrap_or(0) != 0)
}

/// Whether this macOS has audio process objects (14.2+).
pub fn audio_processes_supported() -> bool {
    has(SYSTEM, addr(fourcc(b"prs#"), GLOBAL, 0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_audio_processes() {
        // macOS 14.2+ has process objects; each reported one is recording or playing.
        if audio_processes_supported() {
            for p in audio_processes() {
                println!("{p:?}");
                assert!(p.input || p.output);
            }
        }
        let _ = input_running();
    }

    #[test]
    fn reads_devices() {
        // CI runners may have no audio devices at all; shapes are what matter.
        for d in devices() {
            assert!(d.id != 0);
        }
        if let Some(out) = default_device(false) {
            let d = device(out);
            assert!(d.outputs, "{d:?}");
            if let Some(v) = volume(out, false) {
                assert!((0.0..=1.0).contains(&v));
            }
        }
        assert_eq!(fourcc_text(fourcc(b"blue")), "blue");
    }
}
