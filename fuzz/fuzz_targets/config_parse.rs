//! Config fuzz target (NORE-474): JSONC parsing, validation and building a bar's node tree
//! never panic, whatever the file says.
#![no_main]

use libfuzzer_sys::fuzz_target;
use noren_core::bar::BarModel;
use noren_core::geometry::{Display, Rect};

fuzz_target!(|data: &[u8]| {
    let Ok(s) = std::str::from_utf8(data) else { return };
    let Ok((v, _)) = noren_config::jsonc::parse(s) else { return };
    let _ = noren_config::validate(&v, &|k| !k.starts_with("sway/"));
    let display = Display {
        id: 1,
        uuid: "A".into(),
        name: "Built-in Retina Display".into(),
        connector: "eDP-1".into(),
        frame: Rect::new(0.0, 0.0, 1512.0, 982.0),
        visible_frame: Rect::new(0.0, 38.0, 1512.0, 944.0),
        scale: 2.0,
        builtin: true,
        notch: Some(Rect::new(661.0, 0.0, 190.0, 38.0)),
    };
    let bars: Vec<&serde_json::Value> = match &v {
        serde_json::Value::Array(a) => a.iter().collect(),
        v => vec![v],
    };
    for bar in bars.into_iter().take(4) {
        let _ = BarModel::new(bar, &display);
    }
});
