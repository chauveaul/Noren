//! `cava` (NORE-364/365), after waybar's cava module (raw frontend): a bar spectrum of what the
//! Mac is playing, captured with a CoreAudio process tap (`noren_macos::audio_tap`, inside
//! `Noren.app` only) and analyzed here like libcava.
//!
//! - `bars` (12), `framerate` (30), `lower_cutoff_freq` (50), `higher_cutoff_freq` (10000),
//!   `sensitivity` (100) with `autosens` (1), `noise_reduction` (0.77), `monstercat`, `waves`,
//!   `stereo` (true: mirrored halves, from the mono mix), `reverse`, `bar_delimiter`,
//!   `format-icons` (default `▁▂▃▄▅▆▇█`).
//! - Silence: after `sleep_timer` (5) s without sound the module gets `.silent` and shows
//!   `format_silent`, or hides with `hide_on_silence`. `.updated` marks a drawn frame.
//! - The `mode` action pauses and resumes. `input_delay` defaults to 0 here (there's no audio
//!   server to wait for). `method`, `source`, `sample_rate`, `sample_bits`, `cava_config`,
//!   `data_format`, `raw_target` and the GLSL frontend don't apply.

use std::time::{Duration, Instant};

use serde_json::Value;

use crate::runtime::{BoxFuture, Command, Content, Ctx, Module};

/// FFT size: about 85 ms at 48 kHz, enough resolution for 50 Hz.
const N: usize = 4096;

/// An in-place radix-2 FFT over (re, im) pairs; `buf.len()` must be a power of two.
pub fn fft(re: &mut [f64], im: &mut [f64]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = -2.0 * std::f64::consts::PI / len as f64;
        let (wr, wi) = (ang.cos(), ang.sin());
        for start in (0..n).step_by(len) {
            let (mut cr, mut ci) = (1.0, 0.0);
            for k in 0..len / 2 {
                let (a, b) = (start + k, start + k + len / 2);
                let (tr, ti) = (re[b] * cr - im[b] * ci, re[b] * ci + im[b] * cr);
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
                let ncr = cr * wr - ci * wi;
                ci = cr * wi + ci * wr;
                cr = ncr;
            }
        }
        len <<= 1;
    }
}

pub struct Config {
    pub bars: usize,
    pub framerate: f64,
    pub low: f64,
    pub high: f64,
    pub sensitivity: f64,
    pub autosens: bool,
    pub noise_reduction: f64,
    pub monstercat: bool,
    pub waves: bool,
    pub stereo: bool,
    pub reverse: bool,
    pub delimiter: Option<char>,
    pub icons: Vec<String>,
    pub sleep: Duration,
    pub hide_on_silence: bool,
    pub format_silent: Option<String>,
    pub input_delay: Duration,
}

impl Config {
    /// Frequency bands to compute: half the bars in stereo (each side mirrors them).
    pub fn bands(&self) -> usize {
        if self.stereo {
            (self.bars / 2).max(1)
        } else {
            self.bars
        }
    }

    pub fn from_config(c: &Value) -> Self {
        let n = |k: &str, d: f64| c.get(k).and_then(Value::as_f64).unwrap_or(d);
        let b = |k: &str, d: bool| {
            c.get(k)
                .and_then(|v| v.as_bool().or(v.as_i64().map(|i| i != 0)))
                .unwrap_or(d)
        };
        Config {
            bars: n("bars", 12.0).clamp(1.0, 512.0) as usize,
            framerate: n("framerate", 30.0).clamp(1.0, 144.0),
            low: n("lower_cutoff_freq", 50.0).max(1.0),
            high: n("higher_cutoff_freq", 10_000.0),
            sensitivity: n("sensitivity", 100.0).max(0.0),
            autosens: b("autosens", true),
            noise_reduction: n("noise_reduction", 0.77).clamp(0.0, 0.99),
            monstercat: b("monstercat", false),
            waves: b("waves", false),
            stereo: b("stereo", true),
            reverse: b("reverse", false),
            delimiter: c
                .get("bar_delimiter")
                .and_then(Value::as_u64)
                .filter(|d| *d != 0)
                .and_then(|d| char::from_u32(d as u32)),
            icons: c
                .get("format-icons")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(str::to_owned))
                        .collect()
                })
                .filter(|v: &Vec<String>| !v.is_empty())
                .unwrap_or_else(|| "▁▂▃▄▅▆▇█".chars().map(|c| c.to_string()).collect()),
            sleep: Duration::from_secs_f64(n("sleep_timer", 5.0).max(0.0)),
            hide_on_silence: b("hide_on_silence", false),
            format_silent: c
                .get("format_silent")
                .and_then(Value::as_str)
                .map(str::to_owned),
            input_delay: Duration::from_secs_f64(n("input_delay", 0.0).max(0.0)),
        }
    }
}

/// libcava's analysis state.
pub struct Analyzer {
    rate: f64,
    sens: f64,
    /// libcava's start-up phase: sensitivity climbs fast until the first overshoot.
    sens_init: bool,
    mem: Vec<f64>,
    window: Vec<f64>,
}

impl Analyzer {
    pub fn new(cfg: &Config, rate: f64) -> Self {
        Analyzer {
            rate,
            sens: cfg.sensitivity / 100.0,
            sens_init: true,
            mem: vec![0.0; cfg.bands()],
            window: (0..N)
                .map(|i| 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / (N - 1) as f64).cos())
                .collect(),
        }
    }

    /// Bar heights in 0…1 for the latest samples (mono, oldest first).
    pub fn frame(&mut self, cfg: &Config, samples: &[f32]) -> Vec<f64> {
        let mut re = vec![0.0; N];
        let mut im = vec![0.0; N];
        let take = samples.len().min(N);
        for (i, s) in samples[samples.len() - take..].iter().enumerate() {
            let k = N - take + i;
            re[k] = *s as f64 * self.window[k];
        }
        fft(&mut re, &mut im);
        let bin_hz = self.rate / N as f64;
        let high = cfg.high.min(self.rate / 2.0).max(cfg.low + 1.0);
        let ratio = high / cfg.low;
        let bands = cfg.bands();
        let mut bars: Vec<f64> = (0..bands)
            .map(|b| {
                let f0 = cfg.low * ratio.powf(b as f64 / bands as f64);
                let f1 = cfg.low * ratio.powf((b + 1) as f64 / bands as f64);
                let (lo, hi) = (
                    (f0 / bin_hz) as usize,
                    ((f1 / bin_hz) as usize).max(f0 as usize / bin_hz as usize + 1),
                );
                let lo = lo.clamp(1, N / 2 - 1);
                let hi = hi.clamp(lo + 1, N / 2);
                let sum: f64 = (lo..hi)
                    .map(|k| (re[k] * re[k] + im[k] * im[k]).sqrt())
                    .sum();
                // libcava's equalizer: higher bands get more weight.
                let eq = ((f0 + f1) / 2.0).powf(0.85) / N as f64;
                sum / (hi - lo) as f64 * eq
            })
            .collect();
        let peak = bars.iter().copied().fold(0.0, f64::max);
        for v in &mut bars {
            *v *= self.sens;
        }
        // Smoothing: libcava's integral filter, with a gravity-like fall.
        for (v, m) in bars.iter_mut().zip(self.mem.iter_mut()) {
            *v = if *v < *m {
                (*m * cfg.noise_reduction).max(*v)
            } else {
                *m * cfg.noise_reduction * 0.3 + *v * (1.0 - cfg.noise_reduction * 0.3)
            };
            *m = *v;
        }
        if cfg.autosens {
            if bars.iter().any(|v| *v > 1.0) {
                self.sens *= 0.98;
                self.sens_init = false;
            } else if peak > 1e-6 {
                self.sens *= if self.sens_init { 1.1 } else { 1.002 };
            }
        }
        if cfg.monstercat || cfg.waves {
            let src = bars.clone();
            for (z, &h) in src.iter().enumerate() {
                for (m, v) in bars.iter_mut().enumerate() {
                    let d = m.abs_diff(z) as f64;
                    let spread = if cfg.waves {
                        h - d * d * 0.01
                    } else {
                        h / 1.5f64.powf(d)
                    };
                    *v = v.max(spread);
                }
            }
        }
        bars.iter().map(|v| v.clamp(0.0, 1.0)).collect()
    }
}

/// Band heights → text: one icon per bar; with `stereo` the bands are mirrored (low
/// frequencies in the middle, as cava lays out its two channels), then `reverse`d, delimited.
pub fn text(cfg: &Config, bands: &[f64]) -> String {
    let mut levels: Vec<f64> = bands.to_vec();
    if cfg.stereo {
        levels = bands.iter().rev().chain(bands.iter()).copied().collect();
    }
    if cfg.reverse {
        levels.reverse();
    }
    let top = cfg.icons.len().saturating_sub(1) as f64;
    let mut out = String::new();
    for (i, v) in levels.iter().enumerate() {
        if i > 0 {
            if let Some(d) = cfg.delimiter {
                out.push(d);
            }
        }
        out += &cfg.icons[(v * top).round() as usize];
    }
    out
}

pub fn create(config: &Value) -> Box<dyn Module> {
    Box::new(Cava(Config::from_config(config)))
}

struct Cava(Config);

impl Module for Cava {
    fn run(self: Box<Self>, mut ctx: Ctx) -> BoxFuture {
        Box::pin(async move {
            let cfg = self.0;
            tokio::time::sleep(cfg.input_delay).await;
            let started = tokio::task::spawn_blocking(noren_macos::audio_tap::start)
                .await
                .unwrap_or_else(|e| Err(e.to_string()));
            let tap = match started {
                Ok(t) => t,
                Err(e) => {
                    tracing::warn!("cava: {e}");
                    ctx.publish(Content::hidden());
                    while ctx.commands.recv().await.is_some() {}
                    return;
                }
            };
            let mut analyzer = Analyzer::new(&cfg, tap.sample_rate);
            let mut buf: Vec<f32> = Vec::with_capacity(N * 2);
            let mut tick = tokio::time::interval(Duration::from_secs_f64(1.0 / cfg.framerate));
            let mut last_sound = Instant::now();
            let mut paused = false;
            let mut was_silent = false;
            loop {
                tokio::select! {
                    _ = tick.tick() => {}
                    c = ctx.commands.recv() => match c {
                        None => return,
                        Some(Command::Action(a)) if a == "mode" => { paused = !paused; continue }
                        Some(_) => continue,
                    },
                }
                if paused {
                    continue;
                }
                if crate::schedule::pause_point().await {
                    // Locked or asleep meanwhile: drop what piled up.
                    let _ = tap.take();
                    buf.clear();
                }
                let got = tap.take();
                buf.extend(got);
                if buf.len() > N {
                    buf.drain(..buf.len() - N);
                }
                if buf.iter().any(|s| s.abs() > 1e-4) {
                    last_sound = Instant::now();
                }
                let silent = last_sound.elapsed() >= cfg.sleep;
                if silent {
                    if !was_silent {
                        ctx.publish(match (&cfg.format_silent, cfg.hide_on_silence) {
                            (_, true) => Content::hidden(),
                            (Some(f), false) => Content {
                                visible: !f.is_empty(),
                                text: f.clone(),
                                markup: true,
                                classes: vec!["silent".into()],
                                ..Default::default()
                            },
                            (None, false) => Content {
                                visible: true,
                                text: text(&cfg, &vec![0.0; cfg.bands()]),
                                markup: false,
                                classes: vec!["silent".into()],
                                ..Default::default()
                            },
                        });
                        was_silent = true;
                    }
                    continue;
                }
                was_silent = false;
                let bars = analyzer.frame(&cfg, &buf);
                ctx.publish(Content {
                    visible: true,
                    text: text(&cfg, &bars),
                    markup: false,
                    classes: vec!["updated".into()],
                    ..Default::default()
                });
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn fft_finds_a_tone() {
        let rate = 48_000.0;
        let f = 1_000.0;
        let mut re: Vec<f64> = (0..N)
            .map(|i| (2.0 * std::f64::consts::PI * f * i as f64 / rate).sin())
            .collect();
        let mut im = vec![0.0; N];
        fft(&mut re, &mut im);
        let mag: Vec<f64> = (0..N / 2).map(|k| re[k].hypot(im[k])).collect();
        let peak = mag
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .unwrap()
            .0;
        assert_eq!(peak, (f * N as f64 / rate).round() as usize);
    }

    #[test]
    fn a_tone_lights_its_band() {
        let cfg = Config::from_config(
            &json!({"bars": 8, "stereo": false, "autosens": 0, "sensitivity": 400, "noise_reduction": 0}),
        );
        let mut a = Analyzer::new(&cfg, 48_000.0);
        let samples: Vec<f32> = (0..N)
            .map(|i| (2.0 * std::f32::consts::PI * 2_000.0 * i as f32 / 48_000.0).sin() * 0.5)
            .collect();
        let bars = a.frame(&cfg, &samples);
        let loudest = bars
            .iter()
            .enumerate()
            .max_by(|x, y| x.1.total_cmp(y.1))
            .unwrap()
            .0;
        // 2 kHz on a log scale from 50 Hz to 10 kHz: bar 5 of 8 (0-based).
        assert_eq!(loudest, 5, "{bars:?}");
        // A quiet tone still reaches full height once autosens has ramped up.
        let auto = Config::from_config(&json!({"bars": 16}));
        let mut a2 = Analyzer::new(&auto, 48_000.0);
        let quiet: Vec<f32> = samples.iter().map(|s| s * 0.05).collect();
        let last = (0..40).map(|_| a2.frame(&auto, &quiet)).last().unwrap();
        assert!(last.iter().any(|v| *v > 0.9), "{last:?}");
        assert!(text(&auto, &last).contains('█'));
        let silence = a.frame(&cfg, &vec![0.0; N]);
        assert!(silence.iter().all(|v| *v < bars[5]));
    }

    #[test]
    fn renders_bars() {
        let cfg = Config::from_config(
            &json!({"stereo": false, "format-icons": ["a", "b", "c"], "bar_delimiter": 59}),
        );
        assert_eq!(text(&cfg, &[0.0, 0.5, 1.0]), "a;b;c");
        let rev = Config::from_config(
            &json!({"stereo": false, "reverse": true, "format-icons": ["a", "b", "c"]}),
        );
        assert_eq!(text(&rev, &[0.0, 0.5, 1.0]), "cba");
        let st = Config::from_config(&json!({"bars": 4, "format-icons": ["a", "b", "c"]}));
        // Stereo: two bands per side, the low end mirrored into the middle.
        assert_eq!(st.bands(), 2);
        assert_eq!(text(&st, &[1.0, 0.5]), "bccb");
    }
}
