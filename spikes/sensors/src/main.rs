//! M0 spike (NORE-46): data sources that recent macOS versions lock down.
//!
//! ```text
//! spike-sensors temps        # IOHIDEventSystemClient temperature sensors (NORE-49)
//! spike-sensors freq [ms]    # IOReport CPU/GPU performance-state residency → MHz (NORE-50)
//! spike-sensors brightness   # DisplayServices get (and set to the same value) (NORE-51)
//! spike-sensors privacy      # mic/camera in use, and which processes use the mic (NORE-52)
//! spike-sensors wifi         # CoreWLAN SSID and command-line fallbacks (NORE-48)
//! spike-sensors nowplaying   # MediaRemote called directly from our own process (NORE-47)
//! ```
//!
//! Private frameworks are `dlopen`ed at runtime, as the real modules will do (CONTRIBUTING.md).
//! Throwaway code.

use std::collections::BTreeMap;
use std::ffi::{c_void, CStr, CString};
use std::process::Command;
use std::ptr;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use core_foundation::array::{CFArray, CFArrayRef};
use core_foundation::base::{CFType, TCFType};
use core_foundation::data::CFData;
use core_foundation::dictionary::{CFDictionary, CFDictionaryRef, CFMutableDictionaryRef};
use core_foundation::number::CFNumber;
use core_foundation::string::{CFString, CFStringRef};
use core_foundation_sys::base::{kCFAllocatorDefault, CFAllocatorRef, CFRelease, CFTypeRef};

fn dl(path: &str) -> Result<*mut c_void> {
    let c = CString::new(path)?;
    // SAFETY: plain dlopen of a system framework.
    let h = unsafe { libc::dlopen(c.as_ptr(), libc::RTLD_LAZY) };
    if h.is_null() {
        // SAFETY: dlerror returns a C string or null.
        let e = unsafe { libc::dlerror() };
        bail!(
            "dlopen {path}: {}",
            if e.is_null() {
                "?".into()
            } else {
                unsafe { CStr::from_ptr(e) }.to_string_lossy().into_owned()
            }
        );
    }
    Ok(h)
}

fn sym<T: Copy>(h: *mut c_void, name: &str) -> Result<T> {
    let c = CString::new(name)?;
    // SAFETY: looking up a symbol in a handle we opened.
    let p = unsafe { libc::dlsym(h, c.as_ptr()) };
    if p.is_null() {
        bail!("missing symbol {name}");
    }
    // SAFETY: caller supplies the matching function-pointer type.
    Ok(unsafe { std::mem::transmute_copy::<*mut c_void, T>(&p) })
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("temps") => temps(),
        Some("freq") => freq(args.get(1).map(|s| s.parse()).transpose()?.unwrap_or(500)),
        Some("brightness") => brightness(),
        Some("privacy") => privacy(),
        Some("wifi") => wifi(),
        Some("nowplaying") => nowplaying(),
        _ => bail!("usage: spike-sensors temps|freq|brightness|privacy|wifi|nowplaying"),
    }
}

// ---------------- temperatures (NORE-49) ----------------

fn temps() -> Result<()> {
    let iokit = dl("/System/Library/Frameworks/IOKit.framework/IOKit")?;
    type Create = unsafe extern "C" fn(CFAllocatorRef) -> *const c_void;
    type SetMatching = unsafe extern "C" fn(*const c_void, CFDictionaryRef) -> i32;
    type CopyServices = unsafe extern "C" fn(*const c_void) -> CFArrayRef;
    type CopyProperty = unsafe extern "C" fn(*const c_void, CFStringRef) -> CFTypeRef;
    type CopyEvent = unsafe extern "C" fn(*const c_void, i64, i32, i64) -> *const c_void;
    type GetFloat = unsafe extern "C" fn(*const c_void, i32) -> f64;
    let create: Create = sym(iokit, "IOHIDEventSystemClientCreate")?;
    let set_matching: SetMatching = sym(iokit, "IOHIDEventSystemClientSetMatching")?;
    let copy_services: CopyServices = sym(iokit, "IOHIDEventSystemClientCopyServices")?;
    let copy_prop: CopyProperty = sym(iokit, "IOHIDServiceClientCopyProperty")?;
    let copy_event: CopyEvent = sym(iokit, "IOHIDServiceClientCopyEvent")?;
    let get_float: GetFloat = sym(iokit, "IOHIDEventGetFloatValue")?;

    const TEMPERATURE: i64 = 15; // kIOHIDEventTypeTemperature
    let t0 = Instant::now();
    // SAFETY: private but stable API (used by stats, macmon, …); argument types match.
    unsafe {
        let client = create(kCFAllocatorDefault);
        let matching = CFDictionary::from_CFType_pairs(&[
            (
                CFString::new("PrimaryUsagePage").as_CFType(),
                CFNumber::from(0xff00i32).as_CFType(),
            ),
            (
                CFString::new("PrimaryUsage").as_CFType(),
                CFNumber::from(5i32).as_CFType(),
            ),
        ]);
        set_matching(client, matching.as_concrete_TypeRef());
        let services = copy_services(client);
        if services.is_null() {
            bail!("no HID services");
        }
        let services: CFArray<CFType> = CFArray::wrap_under_create_rule(services);
        let mut readings: BTreeMap<String, Vec<f64>> = BTreeMap::new();
        for s in services.iter() {
            let sc = s.as_CFTypeRef();
            let name = copy_prop(sc, CFString::new("Product").as_concrete_TypeRef());
            let name = if name.is_null() {
                "?".to_string()
            } else {
                CFType::wrap_under_create_rule(name)
                    .downcast::<CFString>()
                    .map(|s| s.to_string())
                    .unwrap_or_default()
            };
            let ev = copy_event(sc, TEMPERATURE, 0, 0);
            if ev.is_null() {
                continue;
            }
            let v = get_float(ev, (TEMPERATURE << 16) as i32);
            CFRelease(ev);
            readings.entry(name).or_default().push(v);
        }
        CFRelease(client);
        println!(
            "{} sensor names, {} readings in {:.1} ms (no sudo, no entitlement)",
            readings.len(),
            readings.values().map(Vec::len).sum::<usize>(),
            t0.elapsed().as_secs_f64() * 1e3
        );
        for (name, vs) in &readings {
            let avg = vs.iter().sum::<f64>() / vs.len() as f64;
            println!(
                "  {name:<28} n={:<2} avg {avg:6.1} °C  max {:6.1} °C",
                vs.len(),
                vs.iter().cloned().fold(f64::MIN, f64::max)
            );
        }
        // What a `temperature` module would show by default: hottest CPU die sensor.
        let cpu: Vec<f64> = readings
            .iter()
            .filter(|(k, _)| k.starts_with("PMU tdie"))
            .flat_map(|(_, v)| v.clone())
            .collect();
        if !cpu.is_empty() {
            println!(
                "cpu (PMU tdie*): avg {:.1} °C, max {:.1} °C",
                cpu.iter().sum::<f64>() / cpu.len() as f64,
                cpu.iter().cloned().fold(f64::MIN, f64::max)
            );
        }
    }
    Ok(())
}

// ---------------- CPU/GPU frequency via IOReport (NORE-50) ----------------

#[link(name = "IOKit", kind = "framework")]
extern "C" {
    fn IOServiceMatching(name: *const libc::c_char) -> CFMutableDictionaryRef;
    fn IOServiceGetMatchingServices(port: u32, matching: CFDictionaryRef, it: *mut u32) -> i32;
    fn IOIteratorNext(it: u32) -> u32;
    fn IORegistryEntryGetName(entry: u32, name: *mut libc::c_char) -> i32;
    fn IORegistryEntryCreateCFProperty(
        entry: u32,
        key: CFStringRef,
        alloc: CFAllocatorRef,
        opts: u32,
    ) -> CFTypeRef;
    fn IOObjectRelease(o: u32) -> i32;
}

/// DVFS frequency tables (MHz) from the `pmgr` node: voltage-states1-sram (E cluster),
/// voltage-states5-sram (P cluster), voltage-states9 (GPU).
fn dvfs_tables() -> BTreeMap<String, Vec<u32>> {
    let mut out = BTreeMap::new();
    // SAFETY: standard IOKit registry walk.
    unsafe {
        let mut it = 0u32;
        let m = IOServiceMatching(c"AppleARMIODevice".as_ptr());
        if IOServiceGetMatchingServices(0, m as _, &mut it) != 0 {
            return out;
        }
        loop {
            let e = IOIteratorNext(it);
            if e == 0 {
                break;
            }
            let mut name = [0 as libc::c_char; 128];
            IORegistryEntryGetName(e, name.as_mut_ptr());
            if CStr::from_ptr(name.as_ptr()).to_bytes() == b"pmgr" {
                for key in [
                    "voltage-states1-sram",
                    "voltage-states5-sram",
                    "voltage-states9",
                ] {
                    let v = IORegistryEntryCreateCFProperty(
                        e,
                        CFString::new(key).as_concrete_TypeRef(),
                        kCFAllocatorDefault,
                        0,
                    );
                    if v.is_null() {
                        continue;
                    }
                    if let Some(d) = CFType::wrap_under_create_rule(v).downcast::<CFData>() {
                        // Pairs of little-endian u32: (frequency, voltage).
                        let freqs: Vec<u32> = d
                            .bytes()
                            .chunks_exact(8)
                            .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                            .filter(|f| *f > 0)
                            .map(|f| {
                                if f > 10_000_000 {
                                    f / 1_000_000
                                } else {
                                    f / 1000
                                }
                            }) // Hz (M1–M3) or kHz (M4+)
                            .collect();
                        out.insert(key.to_string(), freqs);
                    }
                }
            }
            IOObjectRelease(e);
        }
        IOObjectRelease(it);
    }
    out
}

fn freq(window_ms: u64) -> Result<()> {
    let lib = dl("/usr/lib/libIOReport.dylib")?;
    type CopyChannels =
        unsafe extern "C" fn(CFStringRef, CFStringRef, u64, u64, u64) -> CFMutableDictionaryRef;
    type MergeChannels =
        unsafe extern "C" fn(CFMutableDictionaryRef, CFMutableDictionaryRef, CFTypeRef);
    type CreateSub = unsafe extern "C" fn(
        *const c_void,
        CFMutableDictionaryRef,
        *mut CFMutableDictionaryRef,
        u64,
        CFTypeRef,
    ) -> *const c_void;
    type CreateSamples =
        unsafe extern "C" fn(*const c_void, CFMutableDictionaryRef, CFTypeRef) -> CFDictionaryRef;
    type CreateDelta =
        unsafe extern "C" fn(CFDictionaryRef, CFDictionaryRef, CFTypeRef) -> CFDictionaryRef;
    type GetStr = unsafe extern "C" fn(CFDictionaryRef) -> CFStringRef;
    type StateCount = unsafe extern "C" fn(CFDictionaryRef) -> i32;
    type StateName = unsafe extern "C" fn(CFDictionaryRef, i32) -> CFStringRef;
    type StateRes = unsafe extern "C" fn(CFDictionaryRef, i32) -> i64;
    let copy_channels: CopyChannels = sym(lib, "IOReportCopyChannelsInGroup")?;
    let merge: MergeChannels = sym(lib, "IOReportMergeChannels")?;
    let create_sub: CreateSub = sym(lib, "IOReportCreateSubscription")?;
    let create_samples: CreateSamples = sym(lib, "IOReportCreateSamples")?;
    let create_delta: CreateDelta = sym(lib, "IOReportCreateSamplesDelta")?;
    let subgroup_of: GetStr = sym(lib, "IOReportChannelGetSubGroup")?;
    let channel_of: GetStr = sym(lib, "IOReportChannelGetChannelName")?;
    let state_count: StateCount = sym(lib, "IOReportStateGetCount")?;
    let state_name: StateName = sym(lib, "IOReportStateGetNameForIndex")?;
    let state_res: StateRes = sym(lib, "IOReportStateGetResidency")?;

    let tables = dvfs_tables();
    for (k, v) in &tables {
        println!("dvfs {k}: {} states, {:?} MHz", v.len(), v);
    }

    // SAFETY: private API, stable since M1 (used by macmon, asitop, socpowerbud); types match.
    unsafe {
        let s = |x: &str| CFString::new(x);
        let cpu = copy_channels(
            s("CPU Stats").as_concrete_TypeRef(),
            s("CPU Core Performance States").as_concrete_TypeRef(),
            0,
            0,
            0,
        );
        let gpu = copy_channels(
            s("GPU Stats").as_concrete_TypeRef(),
            s("GPU Performance States").as_concrete_TypeRef(),
            0,
            0,
            0,
        );
        if cpu.is_null() || gpu.is_null() {
            bail!("IOReport channel groups not found");
        }
        merge(cpu, gpu, ptr::null());
        let mut subbed: CFMutableDictionaryRef = ptr::null_mut();
        let sub = create_sub(ptr::null(), cpu, &mut subbed, 0, ptr::null());
        if sub.is_null() {
            bail!("IOReportCreateSubscription failed");
        }
        let t0 = Instant::now();
        let a = create_samples(sub, subbed, ptr::null());
        std::thread::sleep(Duration::from_millis(window_ms));
        let b = create_samples(sub, subbed, ptr::null());
        let delta = create_delta(a, b, ptr::null());
        let delta: CFDictionary<CFString, CFType> = CFDictionary::wrap_under_create_rule(delta);
        let chans = delta
            .find(CFString::new("IOReportChannels"))
            .context("no channels")?;
        let chans: CFArray<CFType> =
            CFArray::wrap_under_get_rule(chans.as_CFTypeRef() as CFArrayRef);

        // cluster -> (sum of residency per active state index, total residency incl. idle)
        let mut clusters: BTreeMap<String, (Vec<i64>, i64)> = BTreeMap::new();
        for c in chans.iter() {
            let item = c.as_CFTypeRef() as CFDictionaryRef;
            let sg = CFString::wrap_under_get_rule(subgroup_of(item)).to_string();
            let ch = CFString::wrap_under_get_rule(channel_of(item)).to_string();
            let cluster = match (sg.as_str(), ch.as_str()) {
                ("CPU Core Performance States", c) if c.starts_with("ECPU") => "E-cluster",
                ("CPU Core Performance States", c) if c.starts_with("PCPU") => "P-cluster",
                ("GPU Performance States", "GPUPH") => "GPU",
                _ => continue,
            };
            let entry = clusters.entry(cluster.to_string()).or_insert((vec![], 0));
            let n = state_count(item);
            let mut active_idx = 0usize;
            for i in 0..n {
                let name = CFString::wrap_under_get_rule(state_name(item, i)).to_string();
                let r = state_res(item, i);
                entry.1 += r;
                if matches!(name.as_str(), "IDLE" | "OFF" | "DOWN") {
                    continue;
                }
                if entry.0.len() <= active_idx {
                    entry.0.resize(active_idx + 1, 0);
                }
                entry.0[active_idx] += r;
                active_idx += 1;
            }
        }
        println!(
            "sampled {window_ms} ms in {:.1} ms total (no sudo)",
            t0.elapsed().as_secs_f64() * 1e3
        );
        for (cluster, (per_state, total)) in &clusters {
            let active: i64 = per_state.iter().sum();
            let table = match cluster.as_str() {
                "E-cluster" => tables.get("voltage-states1-sram"),
                "P-cluster" => tables.get("voltage-states5-sram"),
                _ => tables.get("voltage-states9"),
            };
            let mhz = table.filter(|t| t.len() >= per_state.len()).map(|t| {
                per_state
                    .iter()
                    .enumerate()
                    .map(|(i, r)| t[i] as f64 * *r as f64)
                    .sum::<f64>()
                    / active.max(1) as f64
            });
            println!(
                "  {cluster:<10} active {:5.1}%  states {}  avg freq when active: {}",
                100.0 * active as f64 / (*total).max(1) as f64,
                per_state.len(),
                mhz.map(|m| format!("{m:.0} MHz"))
                    .unwrap_or("table mismatch".into())
            );
        }
        CFRelease(a as _);
        CFRelease(b as _);
    }
    Ok(())
}

// ---------------- brightness (NORE-51) ----------------

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGMainDisplayID() -> u32;
    fn CGDisplayIsBuiltin(d: u32) -> u32;
}

fn brightness() -> Result<()> {
    let ds = dl("/System/Library/PrivateFrameworks/DisplayServices.framework/DisplayServices")?;
    type Get = unsafe extern "C" fn(u32, *mut f32) -> i32;
    type Set = unsafe extern "C" fn(u32, f32) -> i32;
    type Can = unsafe extern "C" fn(u32) -> bool;
    let get: Get = sym(ds, "DisplayServicesGetBrightness")?;
    let set: Set = sym(ds, "DisplayServicesSetBrightness")?;
    let can: Can = sym(ds, "DisplayServicesCanChangeBrightness")?;
    // SAFETY: private API with these signatures (used by MonitorControl, brightness CLI).
    unsafe {
        let d = CGMainDisplayID();
        let mut b = 0f32;
        let t0 = Instant::now();
        let e = get(d, &mut b);
        let us = t0.elapsed().as_micros();
        println!(
            "display {d} builtin={} can_change={} get -> err {e}, brightness {b:.3} ({us} µs)",
            CGDisplayIsBuiltin(d),
            can(d)
        );
        // Write the same value back: proves the setter works without visibly changing anything.
        let e = set(d, b);
        let mut after = 0f32;
        get(d, &mut after);
        println!("set(same value) -> err {e}, brightness now {after:.3}");
    }
    let cd = dl("/System/Library/Frameworks/CoreDisplay.framework/CoreDisplay")?;
    type CdGet = unsafe extern "C" fn(u32) -> f64;
    if let Ok(f) = sym::<CdGet>(cd, "CoreDisplay_Display_GetUserBrightness") {
        // SAFETY: same display id, returns 0..1.
        println!("CoreDisplay_Display_GetUserBrightness -> {:.3}", unsafe {
            f(CGMainDisplayID())
        });
    }
    // External displays: DDC over IOAVService (Apple Silicon). Only the service lookup is tested
    // here, because no external display is attached.
    let iokit = dl("/System/Library/Frameworks/IOKit.framework/IOKit")?;
    for s in [
        "IOAVServiceCreateWithService",
        "IOAVServiceWriteI2C",
        "IOAVServiceReadI2C",
    ] {
        println!(
            "{s}: {}",
            if sym::<*const c_void>(iokit, s).is_ok() {
                "present"
            } else {
                "missing"
            }
        );
    }
    let mut it = 0u32;
    // SAFETY: registry walk.
    let n = unsafe {
        IOServiceGetMatchingServices(
            0,
            IOServiceMatching(c"DCPAVServiceProxy".as_ptr()) as _,
            &mut it,
        );
        let mut n = 0;
        loop {
            let e = IOIteratorNext(it);
            if e == 0 {
                break;
            }
            let loc = IORegistryEntryCreateCFProperty(
                e,
                CFString::new("Location").as_concrete_TypeRef(),
                kCFAllocatorDefault,
                0,
            );
            let loc = if loc.is_null() {
                "?".into()
            } else {
                CFType::wrap_under_create_rule(loc)
                    .downcast::<CFString>()
                    .map(|s| s.to_string())
                    .unwrap_or_default()
            };
            println!("DCPAVServiceProxy #{n}: Location={loc}");
            IOObjectRelease(e);
            n += 1;
        }
        IOObjectRelease(it);
        n
    };
    println!("{n} AV service proxies (an External one is the DDC target)");
    Ok(())
}

// ---------------- mic / camera in use (NORE-52) ----------------

#[repr(C)]
struct PropAddr {
    selector: u32,
    scope: u32,
    element: u32,
}

const fn fourcc(s: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*s)
}

#[link(name = "CoreAudio", kind = "framework")]
extern "C" {
    fn AudioObjectGetPropertyDataSize(
        obj: u32,
        addr: *const PropAddr,
        qsize: u32,
        q: *const c_void,
        size: *mut u32,
    ) -> i32;
    fn AudioObjectGetPropertyData(
        obj: u32,
        addr: *const PropAddr,
        qsize: u32,
        q: *const c_void,
        size: *mut u32,
        data: *mut c_void,
    ) -> i32;
}
#[link(name = "CoreMediaIO", kind = "framework")]
extern "C" {
    fn CMIOObjectGetPropertyDataSize(
        obj: u32,
        addr: *const PropAddr,
        qsize: u32,
        q: *const c_void,
        size: *mut u32,
    ) -> i32;
    fn CMIOObjectGetPropertyData(
        obj: u32,
        addr: *const PropAddr,
        qsize: u32,
        q: *const c_void,
        size: u32,
        used: *mut u32,
        data: *mut c_void,
    ) -> i32;
}

fn audio_u32s(obj: u32, sel: &[u8; 4], scope: &[u8; 4]) -> Vec<u32> {
    let a = PropAddr {
        selector: fourcc(sel),
        scope: fourcc(scope),
        element: 0,
    };
    let mut size = 0u32;
    // SAFETY: standard CoreAudio property reads into a buffer of the reported size.
    unsafe {
        if AudioObjectGetPropertyDataSize(obj, &a, 0, ptr::null(), &mut size) != 0 || size == 0 {
            return vec![];
        }
        let mut v = vec![0u32; size as usize / 4];
        if AudioObjectGetPropertyData(obj, &a, 0, ptr::null(), &mut size, v.as_mut_ptr() as _) != 0
        {
            return vec![];
        }
        v.truncate(size as usize / 4);
        v
    }
}

fn audio_string(obj: u32, sel: &[u8; 4]) -> String {
    let a = PropAddr {
        selector: fourcc(sel),
        scope: fourcc(b"glob"),
        element: 0,
    };
    let mut s: CFStringRef = ptr::null();
    let mut size = std::mem::size_of::<CFStringRef>() as u32;
    // SAFETY: CFString-valued property; we own the returned reference.
    unsafe {
        if AudioObjectGetPropertyData(obj, &a, 0, ptr::null(), &mut size, &mut s as *mut _ as _)
            != 0
            || s.is_null()
        {
            return String::new();
        }
        CFString::wrap_under_create_rule(s).to_string()
    }
}

fn privacy() -> Result<()> {
    const SYSTEM: u32 = 1; // kAudioObjectSystemObject / kCMIOObjectSystemObject
    let t0 = Instant::now();
    // Microphone: any device with input streams that is running somewhere.
    for dev in audio_u32s(SYSTEM, b"dev#", b"glob") {
        let inputs = audio_u32s(dev, b"stm#", b"inpt").len();
        if inputs == 0 {
            continue;
        }
        let running = audio_u32s(dev, b"gone", b"glob")
            .first()
            .copied()
            .unwrap_or(0);
        println!(
            "mic device {dev} '{}': inputs={inputs} running_somewhere={running}",
            audio_string(dev, b"lnam")
        );
    }
    // Which processes are recording (public since macOS 14.2: kAudioHardwarePropertyProcessObjectList).
    let procs = audio_u32s(SYSTEM, b"prs#", b"glob");
    let mut recording = vec![];
    for p in &procs {
        let input = audio_u32s(*p, b"piri", b"glob")
            .first()
            .copied()
            .unwrap_or(0);
        if input != 0 {
            let pid = audio_u32s(*p, b"ppid", b"glob")
                .first()
                .copied()
                .unwrap_or(0);
            recording.push((pid, audio_string(*p, b"pbid")));
        }
    }
    println!(
        "{} audio process objects, recording now: {:?}",
        procs.len(),
        recording
    );

    // Camera: CoreMediaIO devices running somewhere.
    // SAFETY: standard CoreMediaIO property reads.
    unsafe {
        let a = PropAddr {
            selector: fourcc(b"dev#"),
            scope: fourcc(b"glob"),
            element: 0,
        };
        let mut size = 0u32;
        CMIOObjectGetPropertyDataSize(SYSTEM, &a, 0, ptr::null(), &mut size);
        let mut devs = vec![0u32; size as usize / 4];
        let mut used = 0u32;
        CMIOObjectGetPropertyData(
            SYSTEM,
            &a,
            0,
            ptr::null(),
            size,
            &mut used,
            devs.as_mut_ptr() as _,
        );
        for d in devs {
            let r = PropAddr {
                selector: fourcc(b"gone"),
                scope: fourcc(b"glob"),
                element: 0,
            };
            let mut running = 0u32;
            CMIOObjectGetPropertyData(
                d,
                &r,
                0,
                ptr::null(),
                4,
                &mut used,
                &mut running as *mut _ as _,
            );
            let n = PropAddr {
                selector: fourcc(b"lnam"),
                scope: fourcc(b"glob"),
                element: 0,
            };
            let mut name: CFStringRef = ptr::null();
            CMIOObjectGetPropertyData(
                d,
                &n,
                0,
                ptr::null(),
                8,
                &mut used,
                &mut name as *mut _ as _,
            );
            let name = if name.is_null() {
                "?".into()
            } else {
                CFString::wrap_under_create_rule(name).to_string()
            };
            println!("camera device {d} '{name}': running_somewhere={running}");
        }
    }
    println!(
        "privacy scan took {:.1} ms",
        t0.elapsed().as_secs_f64() * 1e3
    );
    Ok(())
}

// ---------------- Wi-Fi SSID (NORE-48) ----------------

#[link(name = "CoreWLAN", kind = "framework")]
extern "C" {}

fn wifi() -> Result<()> {
    use objc2::msg_send;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject};
    use objc2_foundation::NSString;
    // SAFETY: public CoreWLAN API via messaging.
    unsafe {
        let cls = AnyClass::get(c"CWWiFiClient").context("CoreWLAN not loaded")?;
        let client: Retained<AnyObject> = msg_send![cls, sharedWiFiClient];
        let iface: Option<Retained<AnyObject>> = msg_send![&client, interface];
        let iface = iface.context("no Wi-Fi interface")?;
        let name: Option<Retained<NSString>> = msg_send![&iface, interfaceName];
        let ssid: Option<Retained<NSString>> = msg_send![&iface, ssid];
        let rssi: isize = msg_send![&iface, rssiValue];
        let noise: isize = msg_send![&iface, noiseMeasurement];
        let tx: f64 = msg_send![&iface, transmitRate];
        let power: bool = msg_send![&iface, powerOn];
        println!("CoreWLAN: iface={:?} power={power} ssid={:?} rssi={rssi} dBm noise={noise} tx={tx} Mbps",
            name.map(|n| n.to_string()), ssid.map(|s| s.to_string()));
    }
    for (label, cmd) in [
        (
            "ipconfig getsummary en0",
            vec!["ipconfig", "getsummary", "en0"],
        ),
        (
            "networksetup -getairportnetwork en0",
            vec!["networksetup", "-getairportnetwork", "en0"],
        ),
        (
            "system_profiler SPAirPortDataType",
            vec!["system_profiler", "SPAirPortDataType"],
        ),
    ] {
        let t0 = Instant::now();
        let out = Command::new(cmd[0]).args(&cmd[1..]).output()?;
        let text = String::from_utf8_lossy(&out.stdout);
        let line = text
            .lines()
            .find(|l| {
                l.contains("SSID")
                    || l.contains("Network")
                    || l.contains("Current Network Information")
            })
            .map(|l| l.trim().to_string());
        let next = if label.starts_with("system_profiler") {
            // The SSID is the line right after "Current Network Information:".
            text.lines()
                .skip_while(|l| !l.contains("Current Network Information"))
                .nth(1)
                .map(|l| l.trim().to_string())
        } else {
            None
        };
        println!(
            "{label}: {:.0} ms -> {:?} {:?}",
            t0.elapsed().as_secs_f64() * 1e3,
            line,
            next
        );
    }
    Ok(())
}

// ---------------- Now Playing (NORE-47) ----------------

extern "C" {
    fn dispatch_get_global_queue(id: isize, flags: usize) -> *mut c_void;
}

fn nowplaying() -> Result<()> {
    use block2::RcBlock;
    let mr = dl("/System/Library/PrivateFrameworks/MediaRemote.framework/MediaRemote")?;
    type GetInfo = unsafe extern "C" fn(*mut c_void, &block2::Block<dyn Fn(*const c_void)>);
    type GetPid = unsafe extern "C" fn(*mut c_void, &block2::Block<dyn Fn(i32)>);
    let get_info: GetInfo = sym(mr, "MRMediaRemoteGetNowPlayingInfo")?;
    let get_pid: GetPid = sym(mr, "MRMediaRemoteGetNowPlayingApplicationPID")?;
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    let tx2 = tx.clone();
    let info_block = RcBlock::new(move |d: *const c_void| {
        let d = d as CFDictionaryRef;
        let msg = if d.is_null() {
            "info: null (no access, or nothing playing)".to_string()
        } else {
            // SAFETY: valid dictionary for the duration of the callback.
            let d: CFDictionary<CFString, CFType> = unsafe { CFDictionary::wrap_under_get_rule(d) };
            let (keys, _) = d.get_keys_and_values();
            format!("info: {} keys", keys.len())
        };
        let _ = tx.send(msg);
    });
    let pid_block = RcBlock::new(move |pid: i32| {
        let _ = tx2.send(format!("pid: {pid}"));
    });
    // SAFETY: global queue + blocks with the documented (private) signatures.
    unsafe {
        let q = dispatch_get_global_queue(0, 0);
        get_info(q, &info_block);
        get_pid(q, &pid_block);
    }
    for _ in 0..2 {
        match rx.recv_timeout(Duration::from_secs(2)) {
            Ok(m) => println!("direct MediaRemote {m}"),
            Err(_) => println!("direct MediaRemote: no callback within 2 s"),
        }
    }
    Ok(())
}
