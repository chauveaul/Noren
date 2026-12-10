//! Performance budgets (NORE-446/447): a 20-module bar restyled and laid out many times.
//! Ignored by default (debug builds are 10–30× slower); CI and `scripts/perf.sh` run it as
//! `cargo test --release -p noren-core --test perf -- --ignored --nocapture`, failing when a
//! budget in docs/performance.md is exceeded.

use std::time::Instant;

use noren_core::bar::BarModel;
use noren_core::geometry::{Display, Rect};
use noren_core::layout::{layout, Measure};
use noren_css::{ColorScheme, ComputedStyle, NodeId, Styler, Stylesheet};
use serde_json::json;

struct Fixed;
impl Measure for Fixed {
    fn measure(&mut self, _: NodeId, _: &ComputedStyle) -> (f32, f32) {
        (60.0, 16.0)
    }
}

fn macbook() -> Display {
    Display {
        id: 1,
        uuid: "A".into(),
        name: "Built-in Retina Display".into(),
        connector: "eDP-1".into(),
        frame: Rect::new(0.0, 0.0, 1800.0, 1169.0),
        visible_frame: Rect::new(0.0, 38.0, 1800.0, 1071.0),
        scale: 2.0,
        builtin: true,
        notch: Some(Rect::new(790.0, 0.0, 220.0, 38.0)),
    }
}

const CSS: &str = r#"
* { font-family: "JetBrainsMono Nerd Font"; font-size: 13px; }
window#waybar { background: transparent; }
#workspaces, #window, .modules-right { background: #1e1e2e; border-radius: 12px; margin: 8px 0 0 0; padding: 0 10px; }
#workspaces button { padding: 0 6px; color: #cdd6f4; }
#workspaces button.active { background: #cdd6f4; color: #1e1e2e; border-radius: 8px; }
#clock, #battery, #network, #pulseaudio, #cpu, #memory { padding: 0 8px; }
#battery.warning { color: #f9e2af; }
"#;

#[test]
#[ignore = "run with --release: cargo test --release -p noren-core --test perf -- --ignored"]
fn budgets() {
    let cfg = json!({
        "height": 46, "spacing": 8,
        "modules-left": ["niri/workspaces", "niri/window"],
        "modules-center": ["clock"],
        "modules-right": ["tray", "pulseaudio", "network", "battery", "cpu", "memory",
            "temperature", "backlight", "bluetooth", "custom/a", "custom/b", "custom/c",
            "custom/d", "custom/e", "group/time", "idle_inhibitor", "keyboard-state"]
    });
    let mut model = BarModel::new(&cfg, &macbook());
    let styler = Styler::new(Stylesheet::parse(CSS, None), ColorScheme::Dark);
    let mut styles = vec![];
    let n = 2000;

    let t = Instant::now();
    for _ in 0..n {
        model.tree.mark_all_dirty();
        styler.restyle(&mut model.tree, &mut styles);
    }
    let restyle_us = t.elapsed().as_secs_f64() * 1e6 / n as f64;

    let t = Instant::now();
    for _ in 0..n {
        let l = layout(
            &model.tree,
            &styles,
            &model.props,
            &model.spec,
            (1800.0, 46.0),
            &mut Fixed,
        );
        std::hint::black_box(l);
    }
    let layout_us = t.elapsed().as_secs_f64() * 1e6 / n as f64;

    println!(
        "full restyle: {restyle_us:.1} µs, layout: {layout_us:.1} µs ({} nodes)",
        model.tree.preorder().len()
    );
    if cfg!(debug_assertions) {
        return; // budgets are for release builds
    }
    // docs/performance.md: a whole update (restyle + layout) well under 1 ms.
    assert!(
        restyle_us < 500.0,
        "full restyle {restyle_us:.1} µs over the 500 µs budget"
    );
    assert!(
        layout_us < 500.0,
        "layout {layout_us:.1} µs over the 500 µs budget"
    );
}
