//! The config fuzz target's body (fuzz/fuzz_targets/config_parse.rs) on stable, over
//! deterministic mutations of real configs: truncations, byte flips and spliced values. Runs in
//! every CI build; the nightly job fuzzes for real (NORE-474).

use noren_core::bar::BarModel;
use noren_core::geometry::{Display, Rect};
use serde_json::Value;

fn display() -> Display {
    Display {
        id: 1,
        uuid: "A".into(),
        name: "Built-in Retina Display".into(),
        connector: "eDP-1".into(),
        frame: Rect::new(0.0, 0.0, 1512.0, 982.0),
        visible_frame: Rect::new(0.0, 38.0, 1512.0, 944.0),
        scale: 2.0,
        builtin: true,
        notch: Some(Rect::new(661.0, 0.0, 190.0, 38.0)),
    }
}

fn exercise(src: &str) {
    let Ok((v, _)) = noren_config::jsonc::parse(src) else {
        return;
    };
    let _ = noren_config::validate(&v, &|k| !k.starts_with("sway/"));
    let bars: Vec<&Value> = match &v {
        Value::Array(a) => a.iter().collect(),
        v => vec![v],
    };
    for bar in bars.into_iter().take(4) {
        let _ = BarModel::new(bar, &display());
    }
}

/// xorshift: deterministic, no dependency.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

const SEEDS: &[&str] = &[
    noren_config::DEFAULT_CONFIG,
    r#"{"position": "left", "width": 40, "modules-left": ["group/g"], "group/g": {"modules": ["group/g", "clock"], "drawer": {}}}"#,
    r#"[{"output": "!eDP-1", "modules-center": ["clock#a", "custom/x"], "custom/x": {"exec": "echo", "return-type": "json"}}, {"menubar": "overlay", "height": 38, "modules-right": ["tray", "battery"]}]"#,
];

/// Values spliced in place of a random byte range: the shapes that break parsers.
const SPLICES: &[&str] = &[
    "null",
    "[]",
    "{}",
    "-1",
    "1e309",
    "\"\"",
    "\"group/",
    "[[[[[[[[",
    "\"\\u0000\"",
    "true",
    "\"modules-left\": [\"group/a\"], \"group/a\": {\"modules\": [\"group/a\"]}",
];

#[test]
fn mutated_configs_never_panic() {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let mut runs = 0;
    for seed in SEEDS {
        let bytes = seed.as_bytes();
        // Every truncation point of the small seeds, a sample of the big one's.
        let step = (bytes.len() / 300).max(1);
        for cut in (0..bytes.len()).step_by(step) {
            if let Ok(s) = std::str::from_utf8(&bytes[..cut]) {
                exercise(s);
                runs += 1;
            }
        }
        for _ in 0..400 {
            let mut b = bytes.to_vec();
            match rng.below(3) {
                0 => {
                    let i = rng.below(b.len());
                    const ALPHABET: &[u8] = b"{}[],:\"0aZ#/\\ ";
                    b[i] = ALPHABET[rng.below(ALPHABET.len())];
                }
                1 => {
                    let i = rng.below(b.len());
                    let j = (i + rng.below(40)).min(b.len());
                    let splice = SPLICES[rng.below(SPLICES.len())].as_bytes();
                    b.splice(i..j, splice.iter().copied());
                }
                _ => {
                    let i = rng.below(b.len());
                    let j = (i + rng.below(200)).min(b.len());
                    b.drain(i..j);
                }
            }
            if let Ok(s) = std::str::from_utf8(&b) {
                exercise(s);
                runs += 1;
            }
        }
    }
    assert!(runs > 1000, "{runs}");
}
