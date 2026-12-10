//! CPU, memory, load and disk readings (NORE-308/310/311/312/314): Mach host statistics,
//! sysctl, `statfs`, NSURL volume keys, and per-core frequency through IOReport (private,
//! `dlopen`ed, ADR-008). Plain data out; the modules do the math.

use std::ffi::{c_char, c_void, CStr, CString};
use std::sync::Mutex;

use crate::cf::{self, CFTypeRef, Owned};

// libc deprecates its Mach bindings in favor of the mach2 crate; these two are all we need.
extern "C" {
    fn mach_host_self() -> libc::mach_port_t;
    static mach_task_self_: libc::mach_port_t;
}

/// Per-CPU tick counters: `[user, system, idle, nice]`.
pub fn cpu_ticks() -> Vec<[u64; 4]> {
    let mut count: libc::natural_t = 0;
    let mut info: libc::processor_info_array_t = std::ptr::null_mut();
    let mut info_count: libc::mach_msg_type_number_t = 0;
    // SAFETY: host_processor_info fills an array we deallocate below; reads stay inside
    // `info_count` integers.
    unsafe {
        let r = libc::host_processor_info(
            mach_host_self(),
            libc::PROCESSOR_CPU_LOAD_INFO,
            &mut count,
            &mut info,
            &mut info_count,
        );
        if r != 0 || info.is_null() {
            return vec![];
        }
        let slice = std::slice::from_raw_parts(info, info_count as usize);
        let out = slice
            .chunks_exact(libc::CPU_STATE_MAX as usize)
            .take(count as usize)
            .map(|c| {
                [
                    c[0] as u32 as u64,
                    c[1] as u32 as u64,
                    c[2] as u32 as u64,
                    c[3] as u32 as u64,
                ]
            })
            .collect();
        libc::vm_deallocate(
            mach_task_self_,
            info as libc::vm_address_t,
            (info_count as usize * std::mem::size_of::<libc::integer_t>()) as libc::vm_size_t,
        );
        out
    }
}

/// An integer sysctl by name.
pub fn sysctl_u64(name: &str) -> Option<u64> {
    let c = CString::new(name).ok()?;
    let mut buf = [0u8; 8];
    let mut len = buf.len();
    // SAFETY: the buffer is 8 bytes and `len` says so; sysctl writes at most that.
    let r = unsafe {
        libc::sysctlbyname(
            c.as_ptr(),
            buf.as_mut_ptr().cast(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    (r == 0).then(|| match len {
        4 => u32::from_ne_bytes([buf[0], buf[1], buf[2], buf[3]]) as u64,
        _ => u64::from_ne_bytes(buf),
    })
}

/// Logical CPUs per performance level: `(performance, efficiency)`. On Apple Silicon the
/// efficiency cores come first in the CPU list.
pub fn core_levels() -> Option<(usize, usize)> {
    let p = sysctl_u64("hw.perflevel0.logicalcpu")? as usize;
    let e = sysctl_u64("hw.perflevel1.logicalcpu").unwrap_or(0) as usize;
    Some((p, e))
}

/// Memory in bytes, Activity Monitor's way.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Memory {
    pub total: u64,
    /// App memory + wired + compressed.
    pub used: u64,
    pub swap_total: u64,
    pub swap_used: u64,
    /// `kern.memorystatus_vm_pressure_level`: 1 normal, 2 warning, 4 critical.
    pub pressure: u32,
}

pub fn memory() -> Option<Memory> {
    let total = sysctl_u64("hw.memsize")?;
    let page = sysctl_u64("hw.pagesize").unwrap_or(16384);
    // SAFETY: an all-zero vm_statistics64 is valid; host_statistics64 fills at most `count`
    // integers of it.
    let vm = unsafe {
        let mut vm: libc::vm_statistics64 = std::mem::zeroed();
        let mut count = libc::HOST_VM_INFO64_COUNT;
        let r = libc::host_statistics64(
            mach_host_self(),
            libc::HOST_VM_INFO64,
            (&mut vm as *mut libc::vm_statistics64).cast(),
            &mut count,
        );
        if r != 0 {
            return None;
        }
        vm
    };
    let app = (vm.internal_page_count as u64).saturating_sub(vm.purgeable_count as u64);
    let used = (app + vm.wire_count as u64 + vm.compressor_page_count as u64) * page;
    let (swap_total, swap_used) = swap().unwrap_or((0, 0));
    Some(Memory {
        total,
        used: used.min(total),
        swap_total,
        swap_used,
        pressure: sysctl_u64("kern.memorystatus_vm_pressure_level").unwrap_or(1) as u32,
    })
}

fn swap() -> Option<(u64, u64)> {
    // SAFETY: an all-zero xsw_usage is valid and `len` is its size.
    unsafe {
        let mut x: libc::xsw_usage = std::mem::zeroed();
        let mut len = std::mem::size_of::<libc::xsw_usage>();
        let r = libc::sysctlbyname(
            c"vm.swapusage".as_ptr(),
            (&mut x as *mut libc::xsw_usage).cast(),
            &mut len,
            std::ptr::null_mut(),
            0,
        );
        (r == 0).then_some((x.xsu_total, x.xsu_used))
    }
}

/// 1, 5 and 15 minute load averages.
pub fn load() -> [f64; 3] {
    let mut l = [0f64; 3];
    // SAFETY: room for three doubles.
    let n = unsafe { libc::getloadavg(l.as_mut_ptr(), 3) };
    if n < 3 {
        [0.0; 3]
    } else {
        l
    }
}

/// `statfs` numbers in bytes.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Disk {
    pub total: u64,
    /// Free for unprivileged users (`f_bavail`).
    pub avail: u64,
    /// Free blocks, root included (`f_bfree`).
    pub free: u64,
    /// With purgeable space (`volumeAvailableCapacityForImportantUsage`), if asked for.
    pub avail_important: Option<u64>,
}

pub fn disk(path: &str, purgeable: bool) -> Option<Disk> {
    let c = CString::new(path).ok()?;
    // SAFETY: an all-zero statfs is valid; statfs fills it.
    let st = unsafe {
        let mut st: libc::statfs = std::mem::zeroed();
        if libc::statfs(c.as_ptr(), &mut st) != 0 || st.f_blocks == 0 {
            return None;
        }
        st
    };
    let bs = st.f_bsize as u64;
    Some(Disk {
        total: st.f_blocks * bs,
        avail: st.f_bavail * bs,
        free: st.f_bfree * bs,
        avail_important: purgeable.then(|| important_capacity(path)).flatten(),
    })
}

fn important_capacity(path: &str) -> Option<u64> {
    use objc2_foundation::{
        NSNumber, NSString, NSURLVolumeAvailableCapacityForImportantUsageKey, NSURL,
    };
    let url = NSURL::fileURLWithPath(&NSString::from_str(path));
    // SAFETY: a Foundation constant key.
    let key = unsafe { NSURLVolumeAvailableCapacityForImportantUsageKey };
    let mut value: Option<objc2::rc::Retained<objc2::runtime::AnyObject>> = None;
    // SAFETY: the key's value is an NSNumber.
    unsafe { url.getResourceValue_forKey_error(&mut value, key) }.ok()?;
    let n = value?.downcast::<NSNumber>().ok()?;
    Some(n.longLongValue().max(0) as u64)
}

// ---------- IOReport frequencies (NORE-310) ----------

type CopyChannels = unsafe extern "C" fn(CFTypeRef, CFTypeRef, u64, u64, u64) -> CFTypeRef;
type CreateSub =
    unsafe extern "C" fn(*const c_void, CFTypeRef, *mut CFTypeRef, u64, CFTypeRef) -> *const c_void;
type CreateSamples = unsafe extern "C" fn(*const c_void, CFTypeRef, CFTypeRef) -> CFTypeRef;
type CreateDelta = unsafe extern "C" fn(CFTypeRef, CFTypeRef, CFTypeRef) -> CFTypeRef;
type GetStr = unsafe extern "C" fn(CFTypeRef) -> CFTypeRef;
type StateCount = unsafe extern "C" fn(CFTypeRef) -> i32;
type StateName = unsafe extern "C" fn(CFTypeRef, i32) -> CFTypeRef;
type StateRes = unsafe extern "C" fn(CFTypeRef, i32) -> i64;

struct IoReport {
    create_samples: CreateSamples,
    create_delta: CreateDelta,
    subgroup_of: GetStr,
    channel_of: GetStr,
    state_count: StateCount,
    state_name: StateName,
    state_res: StateRes,
    sub: *const c_void,
    channels: CFTypeRef,
    last: Option<Owned>,
    /// MHz per DVFS state: E cluster, P cluster.
    tables: (Vec<u32>, Vec<u32>),
}

// SAFETY: the subscription and channel dictionary are only used under the mutex.
unsafe impl Send for IoReport {}

static IOREPORT: Mutex<Option<Option<IoReport>>> = Mutex::new(None);

fn dlsym<T: Copy>(h: *mut c_void, name: &CStr) -> Option<T> {
    // SAFETY: looking up a symbol in a handle we opened.
    let p = unsafe { libc::dlsym(h, name.as_ptr()) };
    // SAFETY: callers name the matching function-pointer type.
    (!p.is_null()).then(|| unsafe { std::mem::transmute_copy::<*mut c_void, T>(&p) })
}

#[link(name = "IOKit", kind = "framework")]
extern "C" {
    fn IOServiceMatching(name: *const c_char) -> CFTypeRef;
    fn IOServiceGetMatchingServices(port: u32, matching: CFTypeRef, it: *mut u32) -> i32;
    fn IOIteratorNext(it: u32) -> u32;
    fn IORegistryEntryGetName(entry: u32, name: *mut c_char) -> i32;
    fn IORegistryEntryCreateCFProperty(
        entry: u32,
        key: CFTypeRef,
        alloc: CFTypeRef,
        opts: u32,
    ) -> CFTypeRef;
    fn IOObjectRelease(o: u32) -> i32;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFDataGetLength(d: CFTypeRef) -> isize;
    fn CFDataGetBytePtr(d: CFTypeRef) -> *const u8;
    fn CFDictionaryGetValue(d: CFTypeRef, key: CFTypeRef) -> CFTypeRef;
}

/// DVFS tables (MHz) from the `pmgr` node: `voltage-states1-sram` (E), `voltage-states5-sram`
/// (P). Frequencies are Hz on M1–M3 and kHz on M4 and later.
fn dvfs_tables() -> (Vec<u32>, Vec<u32>) {
    let mut e = vec![];
    let mut p = vec![];
    // SAFETY: a standard registry walk; every object we get is released.
    unsafe {
        let mut it = 0u32;
        let m = IOServiceMatching(c"AppleARMIODevice".as_ptr());
        if m.is_null() || IOServiceGetMatchingServices(0, m, &mut it) != 0 {
            return (e, p);
        }
        loop {
            let entry = IOIteratorNext(it);
            if entry == 0 {
                break;
            }
            let mut name = [0 as c_char; 128];
            IORegistryEntryGetName(entry, name.as_mut_ptr());
            if CStr::from_ptr(name.as_ptr()).to_bytes() == b"pmgr" {
                for (key, out) in [
                    ("voltage-states1-sram", &mut e),
                    ("voltage-states5-sram", &mut p),
                ] {
                    let k = cf::string(key);
                    let v = Owned(IORegistryEntryCreateCFProperty(
                        entry,
                        k.0,
                        std::ptr::null(),
                        0,
                    ));
                    if v.0.is_null() {
                        continue;
                    }
                    let len = CFDataGetLength(v.0).max(0) as usize;
                    let bytes = std::slice::from_raw_parts(CFDataGetBytePtr(v.0), len);
                    *out = bytes
                        .chunks_exact(8)
                        .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                        .filter(|f| *f > 0)
                        .map(|f| {
                            if f > 10_000_000 {
                                f / 1_000_000
                            } else {
                                f / 1000
                            }
                        })
                        .collect();
                }
            }
            IOObjectRelease(entry);
        }
        IOObjectRelease(it);
    }
    (e, p)
}

fn ioreport_open() -> Option<IoReport> {
    // SAFETY: dlopen of a system library; the handle is kept for the process lifetime.
    let lib = unsafe { libc::dlopen(c"/usr/lib/libIOReport.dylib".as_ptr(), libc::RTLD_LAZY) };
    if lib.is_null() {
        return None;
    }
    let copy_channels: CopyChannels = dlsym(lib, c"IOReportCopyChannelsInGroup")?;
    let create_sub: CreateSub = dlsym(lib, c"IOReportCreateSubscription")?;
    let tables = dvfs_tables();
    if tables.0.is_empty() && tables.1.is_empty() {
        return None;
    }
    // SAFETY: private API stable since M1 (macmon, asitop); argument types match.
    unsafe {
        let group = cf::string("CPU Stats");
        let sub_group = cf::string("CPU Core Performance States");
        let channels = copy_channels(group.0, sub_group.0, 0, 0, 0);
        if channels.is_null() {
            return None;
        }
        let mut subbed: CFTypeRef = std::ptr::null();
        let sub = create_sub(std::ptr::null(), channels, &mut subbed, 0, std::ptr::null());
        if sub.is_null() || subbed.is_null() {
            return None;
        }
        Some(IoReport {
            create_samples: dlsym(lib, c"IOReportCreateSamples")?,
            create_delta: dlsym(lib, c"IOReportCreateSamplesDelta")?,
            subgroup_of: dlsym(lib, c"IOReportChannelGetSubGroup")?,
            channel_of: dlsym(lib, c"IOReportChannelGetChannelName")?,
            state_count: dlsym(lib, c"IOReportStateGetCount")?,
            state_name: dlsym(lib, c"IOReportStateGetNameForIndex")?,
            state_res: dlsym(lib, c"IOReportStateGetResidency")?,
            sub,
            channels: subbed,
            last: None,
            tables,
        })
    }
}

/// Average active frequency (MHz) per core since the last call, keyed `ECPU0`, `PCPU3`, …,
/// E cores first. Empty on the first call, on Intel, or if IOReport is unavailable.
pub fn core_frequencies() -> Vec<(String, f64)> {
    let mut guard = IOREPORT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(io) = guard.get_or_insert_with(ioreport_open).as_mut() else {
        return vec![];
    };
    // SAFETY: the sample and delta dictionaries are owned and released; channel items are
    // borrowed from the delta while it lives.
    unsafe {
        let now = Owned((io.create_samples)(io.sub, io.channels, std::ptr::null()));
        if now.0.is_null() {
            return vec![];
        }
        let Some(prev) = io.last.replace(now) else {
            return vec![];
        };
        let cur = io.last.as_ref().map_or(std::ptr::null(), |o| o.0);
        let delta = Owned((io.create_delta)(prev.0, cur, std::ptr::null()));
        if delta.0.is_null() {
            return vec![];
        }
        let key = cf::string("IOReportChannels");
        let chans = CFDictionaryGetValue(delta.0, key.0);
        let mut out = vec![];
        for item in cf::array_items(chans) {
            let sg = cf::to_string((io.subgroup_of)(item));
            let ch = cf::to_string((io.channel_of)(item));
            if sg != "CPU Core Performance States" {
                continue;
            }
            let table = if ch.starts_with("ECPU") {
                &io.tables.0
            } else if ch.starts_with("PCPU") {
                &io.tables.1
            } else {
                continue;
            };
            let (mut weighted, mut active, mut idx) = (0f64, 0i64, 0usize);
            for i in 0..(io.state_count)(item) {
                let name = cf::to_string((io.state_name)(item, i));
                if matches!(name.as_str(), "IDLE" | "OFF" | "DOWN") {
                    continue;
                }
                let r = (io.state_res)(item, i);
                if let Some(mhz) = table.get(idx) {
                    weighted += *mhz as f64 * r as f64;
                }
                active += r;
                idx += 1;
            }
            // An idle core reports its lowest state, like cpufreq's scaling_cur_freq.
            let mhz = if active > 0 {
                weighted / active as f64
            } else {
                table.first().copied().unwrap_or(0) as f64
            };
            out.push((ch, mhz));
        }
        // E cores first, then P, each in order.
        out.sort_by(|a, b| {
            let rank = |s: &str| {
                (
                    !s.starts_with('E'),
                    s.trim_start_matches(|c: char| !c.is_ascii_digit())
                        .parse::<u32>()
                        .unwrap_or(0),
                )
            };
            rank(&a.0).cmp(&rank(&b.0))
        });
        out
    }
}

/// When the system booted (`kern.boottime`), as seconds since the Unix epoch.
pub fn boot_time() -> Option<i64> {
    let mut tv = libc::timeval {
        tv_sec: 0,
        tv_usec: 0,
    };
    let mut size = std::mem::size_of::<libc::timeval>();
    let name = c"kern.boottime";
    // SAFETY: sysctlbyname with a correctly sized out-buffer.
    let r = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            &mut tv as *mut _ as *mut c_void,
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    (r == 0 && tv.tv_sec > 0).then_some(tv.tv_sec)
}

/// The login name of the user running noren.
pub fn login_name() -> String {
    // SAFETY: getpwuid returns a pointer into static storage (or null); copied right away.
    unsafe {
        let pw = libc::getpwuid(libc::getuid());
        if pw.is_null() || (*pw).pw_name.is_null() {
            return std::env::var("USER").unwrap_or_default();
        }
        std::ffi::CStr::from_ptr((*pw).pw_name)
            .to_string_lossy()
            .into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readings_are_sane() {
        let ticks = cpu_ticks();
        assert!(!ticks.is_empty());
        let m = memory().unwrap();
        assert!(m.total > 0 && m.used <= m.total);
        assert!(load()[0] >= 0.0);
        let d = disk("/", true).unwrap();
        assert!(d.total >= d.avail);
        assert!(disk("/definitely/not/here", false).is_none());
        // Frequencies need two samples.
        let _ = core_frequencies();
        std::thread::sleep(std::time::Duration::from_millis(50));
        for (name, mhz) in core_frequencies() {
            assert!(name.contains("CPU") && mhz >= 0.0, "{name} {mhz}");
        }
    }
}
