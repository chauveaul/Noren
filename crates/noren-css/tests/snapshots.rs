//! Computed-style snapshots (NORE-155): waybar's default stylesheet against the node tree its
//! default config produces. A diff here means the cascade changed what a stock waybar theme
//! looks like. Review with `cargo insta review`.

use std::fmt::Write;
use std::path::Path;

use noren_css::{state, ColorScheme, NodeId, StyleTree, Styler, Stylesheet};

/// The CSS node tree for waybar's default config (see docs/css-nodes.md).
fn default_bar() -> StyleTree {
    let mut t = StyleTree::new();
    let window = t.add_root("window");
    t.set_id(window, Some("waybar"));
    t.set_classes(window, &["top"]);
    let main = t.append(window, "box");
    t.set_classes(main, &["horizontal"]);
    let module = |t: &mut StyleTree, side: NodeId, id: &str, classes: &[&str]| {
        let w = t.append(side, "widget");
        let l = t.append(w, "label");
        t.set_id(l, Some(id));
        let mut c = vec!["module"];
        c.extend_from_slice(classes);
        t.set_classes(l, &c);
        l
    };
    let left = t.append(main, "box");
    t.set_classes(left, &["modules-left"]);
    let w = t.append(left, "widget");
    let ws = t.append(w, "box");
    t.set_id(ws, Some("workspaces"));
    for (i, cls) in [&["focused"][..], &[][..], &["urgent"][..]]
        .into_iter()
        .enumerate()
    {
        let b = t.append(ws, "button");
        t.set_classes(b, cls);
        if i == 1 {
            t.set_state(b, state::HOVER, true);
        }
        t.append(b, "label");
    }
    module(&mut t, left, "mode", &[]);
    module(&mut t, left, "scratchpad", &["empty"]);
    module(&mut t, left, "custom-media", &["custom-spotify"]);
    let center = t.append(main, "box");
    t.set_classes(center, &["modules-center"]);
    module(&mut t, center, "window", &[]);
    let right = t.append(main, "box");
    t.set_classes(right, &["modules-right"]);
    module(&mut t, right, "mpd", &["paused"]);
    module(&mut t, right, "idle_inhibitor", &["deactivated"]);
    module(&mut t, right, "pulseaudio", &["muted"]);
    module(&mut t, right, "network", &["disconnected"]);
    module(&mut t, right, "power-profiles-daemon", &["balanced"]);
    module(&mut t, right, "cpu", &[]);
    module(&mut t, right, "memory", &[]);
    module(&mut t, right, "temperature", &["critical"]);
    module(&mut t, right, "backlight", &[]);
    module(&mut t, right, "language", &[]);
    module(&mut t, right, "battery", &["critical"]);
    module(&mut t, right, "battery", &["bat2", "charging"]);
    module(&mut t, right, "clock", &[]);
    let w = t.append(right, "widget");
    let tray = t.append(w, "box");
    t.set_id(tray, Some("tray"));
    let item = t.append(tray, "widget");
    t.set_classes(item, &["needs-attention"]);
    t.append(item, "image");
    t
}

fn snapshot(sheet: &Stylesheet, scheme: ColorScheme) -> String {
    let styler = Styler::new(sheet.clone(), scheme);
    let mut tree = default_bar();
    let mut styles = vec![];
    styler.restyle(&mut tree, &mut styles);
    let mut out = String::new();
    for node in tree.preorder() {
        let depth = std::iter::successors(tree.parent(node), |&p| tree.parent(p)).count();
        writeln!(out, "{}{}", "  ".repeat(depth), tree.describe(node)).unwrap();
        for (name, value) in styles[node].as_ref().unwrap().non_initial() {
            writeln!(out, "{}  · {name}: {value}", "  ".repeat(depth)).unwrap();
        }
    }
    out
}

#[test]
fn waybar_default_style() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/waybar-default.css");
    let sheet = Stylesheet::load(&path).unwrap();
    let diags: Vec<String> = sheet
        .diagnostics
        .iter()
        .map(|d| format!("{}:{} {:?} {}", d.line, d.column, d.severity, d.message))
        .collect();
    insta::assert_snapshot!("waybar_default_diagnostics", diags.join("\n"));
    insta::assert_snapshot!("waybar_default_dark", snapshot(&sheet, ColorScheme::Dark));
}
