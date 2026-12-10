//! Config → CSS node tree → layout snapshots (NORE-471). A diff means a config now builds a
//! different tree (ids, classes, nesting waybar themes select on) or lays out differently.
//! Review with `cargo insta review`.

use std::fmt::Write;

use noren_core::bar::BarModel;
use noren_core::geometry::{bar_frame, Display, Rect};
use noren_core::layout::{layout, natural_size, Measure};
use noren_css::{ColorScheme, ComputedStyle, NodeId, Styler, Stylesheet};
use serde_json::{json, Value};

/// Every leaf measures 48×16 pt: stable and font-independent.
struct Fixed;
impl Measure for Fixed {
    fn measure(&mut self, _: NodeId, _: &ComputedStyle) -> (f32, f32) {
        (48.0, 16.0)
    }
}

fn macbook() -> Display {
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

const CSS: &str = "* { font-size: 13px; } .module { padding: 0 6px; } \
                   #workspaces button { padding: 0 4px; }";

/// The host's relayout, minus text: natural size, placement on the display (notch split,
/// menu bar), restyle, layout at the placed frame.
fn snapshot(config: &Value) -> String {
    let display = macbook();
    let mut model = BarModel::new(config, &display);
    let styler = Styler::new(Stylesheet::parse(CSS, None), ColorScheme::Dark);
    let mut styles = vec![];
    styler.restyle(&mut model.tree, &mut styles);
    let n = natural_size(&model.tree, &styles, &model.props, &model.spec, &mut Fixed);
    let placement = bar_frame(&model.geometry, &display, false, (n.0 as f64, n.1 as f64));
    if model.apply_placement(&placement) {
        styler.restyle(&mut model.tree, &mut styles);
    }
    let size = (placement.frame.w as f32, placement.frame.h as f32);
    let l = layout(
        &model.tree,
        &styles,
        &model.props,
        &model.spec,
        size,
        &mut Fixed,
    );
    let mut out = String::new();
    for w in &model.warnings {
        writeln!(out, "warning: {w}").unwrap();
    }
    let mut stack = vec![(model.spec.window, 0usize)];
    while let Some((n, depth)) = stack.pop() {
        let rect = l
            .rect(n)
            .map(|r| format!("  {}×{} @ ({}, {})", r.w, r.h, r.x, r.y))
            .unwrap_or_else(|| "  (hidden)".into());
        writeln!(
            out,
            "{}{}{rect}",
            "  ".repeat(depth),
            model.tree.describe(n)
        )
        .unwrap();
        for c in model.tree.children(n).iter().rev() {
            stack.push((*c, depth + 1));
        }
    }
    out
}

#[test]
fn waybar_default_config() {
    let v = noren_config::load::parse_str(noren_config::DEFAULT_CONFIG, "default".as_ref())
        .expect("default config");
    let bar = match &v {
        Value::Array(a) => a[0].clone(),
        v => v.clone(),
    };
    insta::assert_snapshot!(snapshot(&bar));
}

#[test]
fn groups_drawers_and_instances() {
    let cfg = json!({
        "height": 32, "spacing": 4,
        "modules-left": ["niri/workspaces", "custom/a#one", "custom/a#two"],
        "modules-center": ["group/hw"],
        "modules-right": ["group/power", "clock"],
        "group/hw": {"orientation": "inherit", "modules": ["cpu", "memory", "group/inner"]},
        "group/inner": {"orientation": "vertical", "modules": ["temperature", "disk"]},
        "group/power": {"drawer": {"transition-duration": 300}, "modules": ["battery", "custom/lock"]}
    });
    insta::assert_snapshot!(snapshot(&cfg));
}

#[test]
fn vertical_bar() {
    let cfg = json!({
        "position": "left", "width": 40,
        "modules-left": ["clock"], "modules-center": ["tray"], "modules-right": ["battery"]
    });
    insta::assert_snapshot!(snapshot(&cfg));
}

#[test]
fn notch_split() {
    let cfg = json!({
        "menubar": "overlay", "height": 38,
        "modules-left": ["niri/workspaces", "niri/window"],
        "modules-center": ["clock"],
        "modules-right": ["network", "battery"]
    });
    insta::assert_snapshot!(snapshot(&cfg));
}
