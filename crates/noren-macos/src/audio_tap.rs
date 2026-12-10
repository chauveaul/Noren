//! System audio capture for `cava` (NORE-363) through a CoreAudio process tap (macOS 14.2+,
//! adapter/noren-tap.m). It needs the "System Audio Recording" permission, which macOS only
//! lets an app declaring `NSAudioCaptureUsageDescription` ask for, so capture runs only inside
//! `Noren.app` ([`permitted`]); elsewhere [`start`] reports why it can't.
//!
//! Samples are mixed to mono and kept in a ring of the last [`RING`] frames.

use std::collections::VecDeque;
#[cfg(noren_tap)]
use std::ffi::c_void;
use std::sync::{Arc, Mutex};

/// Frames kept for the analyzer.
pub const RING: usize = 16384;

type Ring = Arc<Mutex<VecDeque<f32>>>;

#[cfg(noren_tap)]
extern "C" {
    fn noren_tap_start(
        cb: extern "C" fn(*const f32, u32, u32, *mut c_void),
        ctx: *mut c_void,
        rate: *mut f64,
        channels: *mut u32,
    ) -> i32;
    fn noren_tap_stop();
}

#[cfg(noren_tap)]
extern "C" fn on_samples(samples: *const f32, frames: u32, channels: u32, ctx: *mut c_void) {
    if samples.is_null() || ctx.is_null() || channels == 0 {
        return;
    }
    // SAFETY: ctx is the Ring leaked by `start` (kept alive by the Tap until `stop`);
    // `samples` holds frames × channels floats for this callback.
    let (ring, data) = unsafe {
        (
            &*(ctx as *const Mutex<VecDeque<f32>>),
            std::slice::from_raw_parts(samples, (frames * channels) as usize),
        )
    };
    let Ok(mut r) = ring.lock() else { return };
    for f in data.chunks(channels as usize) {
        r.push_back(f.iter().sum::<f32>() / channels as f32);
    }
    while r.len() > RING {
        r.pop_front();
    }
}

/// Whether this process may capture system audio: its bundle declares it.
pub fn permitted() -> bool {
    let key = objc2_foundation::NSString::from_str("NSAudioCaptureUsageDescription");
    objc2_foundation::NSBundle::mainBundle()
        .objectForInfoDictionaryKey(&key)
        .is_some()
}

/// A running capture; stops on drop.
pub struct Tap {
    pub sample_rate: f64,
    ring: Ring,
}

impl Tap {
    /// Takes the frames captured since the last call (oldest first).
    pub fn take(&self) -> Vec<f32> {
        self.ring
            .lock()
            .map(|mut r| r.drain(..).collect())
            .unwrap_or_default()
    }
}

impl Drop for Tap {
    fn drop(&mut self) {
        #[cfg(noren_tap)]
        // SAFETY: stops the tap so the callback no longer sees the ring.
        unsafe {
            noren_tap_stop()
        };
    }
}

/// Starts capturing (only one tap at a time).
pub fn start() -> Result<Tap, String> {
    if !permitted() {
        return Err("system audio capture needs Noren.app (NSAudioCaptureUsageDescription)".into());
    }
    #[cfg(noren_tap)]
    {
        let ring: Ring = Arc::new(Mutex::new(VecDeque::with_capacity(RING)));
        let ctx = Arc::as_ptr(&ring) as *mut c_void;
        let (mut rate, mut channels) = (0.0f64, 0u32);
        // SAFETY: the callback only reads `ctx` while the tap runs; the Tap holds the Arc and
        // stops the tap before the ring can be freed.
        let err = unsafe { noren_tap_start(on_samples, ctx, &mut rate, &mut channels) };
        if err != 0 {
            return Err(format!("couldn't start the audio tap (OSStatus {err})"));
        }
        Ok(Tap {
            sample_rate: if rate > 0.0 { rate } else { 48_000.0 },
            ring,
        })
    }
    #[cfg(not(noren_tap))]
    Err("noren was built without the audio tap".into())
}

#[cfg(test)]
mod tests {
    #[test]
    fn bare_binaries_dont_capture() {
        assert!(!super::permitted());
        assert!(super::start().is_err());
    }
}
