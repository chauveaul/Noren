//! Validation diagnostics snapshots (NORE-471): the messages `noren validate` prints for a
//! config full of mistakes. Review with `cargo insta review`.

use serde_json::json;

#[test]
fn diagnostics_for_common_mistakes() {
    let cfg = json!([{
        "name": "main",
        "position": "middle",
        "height": "30",
        "modules-left": ["sway/workspaces", "batery", "custom/x", "group/g"],
        "modules-right": ["clock", "group/missing"],
        "group/g": {"modules": ["cpu"], "orientation": "diagonal"},
        "clock": {"interval": "1", "format": 5, "tooltip-format": "{:%H}"},
        "battery": {"states": {"warning": "low"}},
        "custom/x": {"exec": 1, "return-type": "xml"}
    }, {
        "output": ["eDP-1"], "layer": "middle", "modules-center": "clock"
    }]);
    // The module types this pretend build has.
    let compiled = |k: &str| {
        let base = k.split('#').next().unwrap_or(k);
        let base = base.split('/').next().unwrap_or(base);
        matches!(base, "clock" | "cpu" | "battery" | "custom" | "group")
    };
    let out: Vec<String> = noren_config::validate(&cfg, &compiled)
        .iter()
        .map(ToString::to_string)
        .collect();
    insta::assert_snapshot!(out.join("\n"));
}
