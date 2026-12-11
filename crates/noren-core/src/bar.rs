//! The bar model: one bar config on one display becomes a CSS node tree, layout properties and
//! a [`BarSpec`], with waybar's names (docs/css-nodes.md).
//!
//! ```text
//! window#waybar.<position>.<connector>.<Display-Name>[.<name>].notched|.no-notch
//! └ box.horizontal                                   main box
//!   ├ box.modules-left > widget > label#<module>.module[.<instance>]
//!   ├ box.notch-gap                                  ➕ only in a split layout
//!   ├ box.modules-center …
//!   └ box.modules-right …
//! ```
//!
//! Modules arrive in M2; until then every module is a label leaf showing its name, so the
//! shell, styling and layout can be exercised with real configs.

use serde_json::Value;

use noren_css::{NodeId, StyleTree};

use crate::geometry::{BarGeometry, Display, Placement};
use crate::layout::{BarSpec, NodeKind, NodeProps, Split};
use crate::output::css_class_name;

/// Which main-box section a module sits in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Left,
    Center,
    Right,
}

/// One module instance in the tree.
#[derive(Clone, Debug, PartialEq)]
pub struct ModuleSlot {
    /// The config name, e.g. `battery#bat2`, `custom/media`, `group/hw`.
    pub name: String,
    /// The module type without instance, e.g. `battery`, `custom/media`.
    pub kind: String,
    pub section: Section,
    /// The `widget` (GtkEventBox) wrapper: what the overflow policy hides.
    pub wrapper: NodeId,
    /// The node the module draws into: `label#battery.module.bat2` or a group's `box#hw`.
    pub node: NodeId,
    /// The enclosing group's slot index, if the module is inside a `group/…`.
    pub group: Option<usize>,
}

/// Module types drawn as a box of child widgets rather than one label.
pub fn is_box_module(kind: &str) -> bool {
    matches!(
        kind,
        "niri/workspaces"
            | "hyprland/workspaces"
            | "sway/workspaces"
            | "river/tags"
            | "dwl/tags"
            | "wlr/workspaces"
            | "ext/workspaces"
            | "aerospace/workspaces"
            | "yabai/workspaces"
            | "macos/spaces"
            | "workspaces"
            | "wlr/taskbar"
            | "tray"
            | "image"
            | "privacy"
            | "keyboard-state"
            | "cpu_graph"
    ) || kind.starts_with("custom-graph/")
        || is_icon_label(kind)
}

/// Modules whose `on-click…` values name the module's own actions (`activate`, `close`), not
/// shell commands: the host leaves them to the module.
pub fn clicks_are_actions(kind: &str) -> bool {
    matches!(kind, "wlr/taskbar")
}

/// Modules drawn like waybar's `AIconLabel`: `box#<name>.module > [image, label]`, the image
/// `icon-spacing` (default 8) from the label.
pub fn is_icon_label(kind: &str) -> bool {
    matches!(
        kind,
        "niri/window"
            | "hyprland/window"
            | "sway/window"
            | "aerospace/window"
            | "yabai/window"
            | "macos/window"
            | "window"
            | "upower"
            | "user"
    )
}

/// A slider module's nodes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Slider {
    /// The module's slot in [`BarModel::modules`].
    pub slot: usize,
    pub trough: NodeId,
    pub highlight: NodeId,
    pub knob: NodeId,
    pub vertical: bool,
}

impl Slider {
    /// The highlight's length for `value` (0..=1) in a trough whose content box is `trough`
    /// long with a `knob` long knob.
    pub fn highlight_len(value: f64, trough: f32, knob: f32) -> f32 {
        ((trough - knob).max(0.0) * value.clamp(0.0, 1.0) as f32).round()
    }

    /// The value at `pos` along a trough starting at `start` with content length `len`
    /// (knob centered on the pointer).
    pub fn value_at(pos: f32, start: f32, len: f32, knob: f32) -> f64 {
        let span = (len - knob).max(1.0);
        (((pos - start - knob / 2.0) / span) as f64).clamp(0.0, 1.0)
    }
}

/// A group's drawer: the revealer holding every module but the first.
#[derive(Debug, Clone, PartialEq)]
pub struct Drawer {
    /// The group's slot in [`BarModel::modules`].
    pub group: usize,
    /// The first module's slot: it stays visible, and with `click-to-reveal` clicking it
    /// toggles the drawer.
    pub leader: usize,
    /// The `revealer.drawer` node (laid out as a box around one inner `box`).
    pub revealer: NodeId,
    pub click_to_reveal: bool,
    pub duration_ms: u32,
    /// `start-expanded`, or `reveal-by-default` with `click-to-reveal`.
    pub start_open: bool,
    /// `reveal-delay`: hover this long before opening.
    pub reveal_delay_ms: u32,
    /// `hide-leader-when-expanded`.
    pub hide_leader: bool,
    /// `empty-if-drawer-empty`: the group is `.empty` when the drawer has nothing visible.
    pub empty_if_drawer_empty: bool,
}

/// A bar's model: its node tree and how to lay it out.
#[derive(Debug)]
pub struct BarModel {
    pub tree: StyleTree,
    pub props: Vec<NodeProps>,
    pub spec: BarSpec,
    pub modules: Vec<ModuleSlot>,
    /// Groups with a `drawer`.
    pub drawers: Vec<Drawer>,
    /// `…/slider` modules.
    pub sliders: Vec<Slider>,
    pub geometry: BarGeometry,
    /// The `.notch-gap` node, present while the layout splits.
    pub notch_gap: Option<NodeId>,
    pub warnings: Vec<String>,
}

/// waybar's CSS name for a module type (`label#…` / `box#…`): `custom/x` → `custom-x`,
/// `sway/workspaces` → `workspaces`, `group/x` → `x`, plain names unchanged.
pub fn css_id(kind: &str) -> String {
    match kind.split_once('/') {
        Some(("custom", n)) => format!("custom-{n}"),
        Some(("custom-graph", n)) => format!("custom-graph-{n}"),
        Some((_, n)) => n.to_string(),
        None => kind.to_string(),
    }
}

const MAX_GROUP_DEPTH: usize = 8;

struct Builder<'a> {
    config: &'a Value,
    tree: StyleTree,
    props: Vec<NodeProps>,
    modules: Vec<ModuleSlot>,
    drawers: Vec<Drawer>,
    sliders: Vec<Slider>,
    warnings: Vec<String>,
    vertical: bool,
}

impl Builder<'_> {
    fn props_mut(&mut self, n: NodeId) -> &mut NodeProps {
        if self.props.len() <= n {
            self.props.resize(n + 1, NodeProps::default());
        }
        &mut self.props[n]
    }

    fn boxed(&mut self, parent: NodeId, vertical: bool, spacing: f32) -> NodeId {
        let b = self.tree.append(parent, "box");
        self.tree
            .set_classes(b, &[if vertical { "vertical" } else { "horizontal" }]);
        self.props_mut(b).kind = NodeKind::Box { vertical, spacing };
        b
    }

    fn add_modules(
        &mut self,
        parent: NodeId,
        list: &Value,
        section: Section,
        parent_vertical: bool,
        group: Option<usize>,
        depth: usize,
    ) {
        let Some(list) = list.as_array() else {
            if !list.is_null() {
                self.warnings
                    .push(format!("module list must be an array, not {list}"));
            }
            return;
        };
        for name in list {
            let Some(name) = name.as_str() else {
                self.warnings
                    .push(format!("module names must be strings, not {name}"));
                continue;
            };
            self.add_module(parent, name, section, parent_vertical, group, depth);
        }
    }

    /// A group with a `drawer` (NORE-390): the first module stays, the rest sit in a
    /// `revealer.drawer` box (after the leader with `transition-left-to-right`, the default,
    /// before it otherwise), each with `children-class` (default `drawer-child`).
    #[allow(clippy::too_many_arguments)]
    fn add_drawer(
        &mut self,
        b: NodeId,
        group: usize,
        drawer: &Value,
        list: &[Value],
        section: Section,
        vertical: bool,
        depth: usize,
    ) {
        let flag = |k: &str| drawer.get(k).and_then(Value::as_bool).unwrap_or(false);
        let ltr = drawer
            .get("transition-left-to-right")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let child_class = drawer
            .get("children-class")
            .and_then(Value::as_str)
            .unwrap_or("drawer-child")
            .to_string();
        let leader = Value::Array(vec![list[0].clone()]);
        let rest = Value::Array(list[1..].to_vec());
        if ltr {
            self.add_modules(b, &leader, section, vertical, Some(group), depth + 1);
        }
        // GTK: `revealer.drawer > box`, the revealer packed into the group's box.
        let revealer = self.tree.append(b, "revealer");
        self.tree.set_classes(revealer, &["drawer"]);
        self.props_mut(revealer).kind = NodeKind::Box {
            vertical,
            spacing: 0.0,
        };
        let inner = self.boxed(revealer, vertical, 0.0);
        if !ltr {
            self.add_modules(b, &leader, section, vertical, Some(group), depth + 1);
        }
        let leader_slot = self
            .modules
            .iter()
            .rposition(|m| m.group == Some(group))
            .unwrap_or(group);
        let first_child = self.modules.len();
        self.add_modules(inner, &rest, section, vertical, Some(group), depth + 1);
        for m in &self.modules[first_child..] {
            if m.group == Some(group) {
                self.tree.add_class(m.node, &child_class);
            }
        }
        self.props_mut(revealer).visible = false;
        self.drawers.push(Drawer {
            group,
            leader: leader_slot,
            revealer,
            click_to_reveal: drawer
                .get("click-to-reveal")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            duration_ms: drawer
                .get("transition-duration")
                .and_then(Value::as_u64)
                .unwrap_or(500) as u32,
            start_open: flag("start-expanded")
                || (flag("click-to-reveal") && flag("reveal-by-default")),
            reveal_delay_ms: drawer
                .get("reveal-delay")
                .and_then(Value::as_u64)
                .unwrap_or(0) as u32,
            hide_leader: flag("hide-leader-when-expanded"),
            empty_if_drawer_empty: flag("empty-if-drawer-empty"),
        });
    }

    /// A `…/slider` module (NORE-187): GTK's `scale#<id>.module > contents > trough >
    /// [highlight, slider]`. The highlight's length follows the value; the slider (knob)
    /// follows the highlight.
    #[allow(clippy::too_many_arguments)]
    fn add_slider(
        &mut self,
        wrapper: NodeId,
        name: &str,
        kind: &str,
        instance: Option<&str>,
        section: Section,
        group: Option<usize>,
        module_config: &Value,
    ) {
        let vertical = module_config.get("orientation").and_then(Value::as_str) == Some("vertical");
        let scale = self.tree.append(wrapper, "scale");
        // waybar names these `pulseaudio-slider`, `backlight-slider`.
        self.tree.set_id(scale, Some(&kind.replace('/', "-")));
        let mut classes = vec!["module", if vertical { "vertical" } else { "horizontal" }];
        classes.extend(instance);
        self.tree.set_classes(scale, &classes);
        self.props_mut(scale).kind = NodeKind::Box {
            vertical,
            spacing: 0.0,
        };
        let contents = self.tree.append(scale, "contents");
        let p = self.props_mut(contents);
        p.kind = NodeKind::Box {
            vertical,
            spacing: 0.0,
        };
        p.center = true;
        p.expand = true;
        let trough = self.tree.append(contents, "trough");
        self.props_mut(trough).kind = NodeKind::Box {
            vertical,
            spacing: 0.0,
        };
        let highlight = self.tree.append(trough, "highlight");
        let p = self.props_mut(highlight);
        p.kind = NodeKind::Box {
            vertical,
            spacing: 0.0,
        };
        p.reveal = Some(0.0);
        p.expand = true;
        let knob = self.tree.append(trough, "slider");
        self.props_mut(knob).kind = NodeKind::Box {
            vertical,
            spacing: 0.0,
        };
        self.modules.push(ModuleSlot {
            name: name.into(),
            kind: kind.into(),
            section,
            wrapper,
            node: scale,
            group,
        });
        self.sliders.push(Slider {
            slot: self.modules.len() - 1,
            trough,
            highlight,
            knob,
            vertical,
        });
    }

    fn add_module(
        &mut self,
        parent: NodeId,
        name: &str,
        section: Section,
        parent_vertical: bool,
        group: Option<usize>,
        depth: usize,
    ) {
        let r = crate::ModuleRef::parse(name);
        let (kind, instance) = (r.kind, r.instance);
        let module_config = self.config.get(name).cloned().unwrap_or(Value::Null);
        let wrapper = self.tree.append(parent, "widget");
        let p = self.props_mut(wrapper);
        p.expand = module_config
            .get("expand")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        p.priority = module_config
            .get("priority")
            .and_then(Value::as_i64)
            .unwrap_or(0) as i32;
        let index = self.modules.len();

        if let (true, Some(group_name)) = (r.is_group(), r.user_name()) {
            if depth >= MAX_GROUP_DEPTH {
                self.warnings.push(format!(
                    "{name}: groups nested deeper than {MAX_GROUP_DEPTH}; ignoring"
                ));
                self.tree.remove(wrapper);
                return;
            }
            // waybar: groups default to the orientation orthogonal to their parent.
            let vertical = match module_config
                .get("orientation")
                .and_then(Value::as_str)
                .unwrap_or("orthogonal")
            {
                "inherit" => parent_vertical,
                "vertical" => true,
                "horizontal" => false,
                "orthogonal" => !parent_vertical,
                other => {
                    self.warnings
                        .push(format!("{name}: unknown orientation {other:?}"));
                    !parent_vertical
                }
            };
            let b = self.boxed(wrapper, vertical, 0.0);
            self.tree.set_id(b, Some(group_name));
            let mut classes = vec!["empty"];
            classes.extend(instance);
            self.tree.set_classes(
                b,
                &[
                    &[if vertical { "vertical" } else { "horizontal" }][..],
                    &classes,
                ]
                .concat(),
            );
            self.modules.push(ModuleSlot {
                name: name.into(),
                kind: kind.into(),
                section,
                wrapper,
                node: b,
                group,
            });
            let children = module_config.get("modules").cloned().unwrap_or(Value::Null);
            if children.as_array().is_some_and(|a| !a.is_empty()) {
                self.tree.remove_class(b, "empty");
            }
            if let (Some(drawer), Some(list)) = (
                module_config.get("drawer").filter(|d| d.is_object()),
                children.as_array().filter(|a| !a.is_empty()),
            ) {
                self.add_drawer(b, index, drawer, list, section, vertical, depth);
                return;
            }
            self.add_modules(b, &children, section, vertical, Some(index), depth + 1);
            return;
        }

        if kind.ends_with("/slider") {
            self.add_slider(
                wrapper,
                name,
                kind,
                instance,
                section,
                group,
                &module_config,
            );
            return;
        }

        if is_box_module(kind) {
            // GTK: the module is a box of buttons or images (`box#workspaces.module`,
            // `box#tray.module`); the module runtime fills it.
            let vertical = parent_vertical;
            let (key, default) = if is_icon_label(kind) {
                ("icon-spacing", 8.0)
            } else {
                ("spacing", 0.0)
            };
            let spacing = module_config
                .get(key)
                .and_then(Value::as_f64)
                .unwrap_or(default) as f32;
            let b = self.boxed(wrapper, vertical, spacing);
            self.tree.set_id(b, Some(&css_id(kind)));
            let mut classes = vec![if vertical { "vertical" } else { "horizontal" }, "module"];
            classes.extend(instance);
            self.tree.set_classes(b, &classes);
            self.modules.push(ModuleSlot {
                name: name.into(),
                kind: kind.into(),
                section,
                wrapper,
                node: b,
                group,
            });
            return;
        }

        let label = self.tree.append(wrapper, "label");
        self.tree.set_id(label, Some(&css_id(kind)));
        let mut classes = vec!["module"];
        classes.extend(instance);
        self.tree.set_classes(label, &classes);
        let p = self.props_mut(label);
        p.kind = NodeKind::Leaf;
        p.rotate = module_config
            .get("rotate")
            .and_then(Value::as_u64)
            .map(|r| (r % 360) as u16)
            .unwrap_or(0);
        self.modules.push(ModuleSlot {
            name: name.into(),
            kind: kind.into(),
            section,
            wrapper,
            node: label,
            group,
        });
    }
}

impl BarModel {
    /// Build the model for one bar config on one display.
    pub fn new(config: &Value, display: &Display) -> BarModel {
        let mut warnings = vec![];
        let geometry = BarGeometry::from_config(config, &mut warnings);
        let vertical = geometry.position.is_vertical();
        let mut b = Builder {
            config,
            tree: StyleTree::new(),
            props: vec![],
            modules: vec![],
            drawers: vec![],
            sliders: vec![],
            warnings,
            vertical,
        };

        let window = b.tree.add_root("window");
        b.tree.set_id(window, Some("waybar"));
        // The connector may be a compositor's name with spaces (makiwm uses the display name).
        let mut classes = vec![
            geometry.position.css_class().to_string(),
            css_class_name(&display.connector),
            css_class_name(&display.name),
        ];
        classes.dedup();
        if let Some(name) = config.get("name").and_then(Value::as_str) {
            classes.push(name.to_string());
        }
        classes.push(if display.notch.is_some() {
            "notched".into()
        } else {
            "no-notch".into()
        });
        let classes: Vec<&str> = classes
            .iter()
            .map(String::as_str)
            .filter(|c| !c.is_empty())
            .collect();
        b.tree.set_classes(window, &classes);

        let spacing = config.get("spacing").and_then(Value::as_f64).unwrap_or(0.0) as f32;
        let main = b.boxed(window, vertical, 0.0);
        let section = |b: &mut Builder, class: &str| {
            let s = b.boxed(main, b.vertical, spacing);
            b.tree.set_classes(s, &[class]);
            s
        };
        let left = section(&mut b, "modules-left");
        let no_center = config
            .get("no-center")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let center = (!no_center).then(|| section(&mut b, "modules-center"));
        let right = section(&mut b, "modules-right");
        let flag = |k: &str| config.get(k).and_then(Value::as_bool);

        b.add_modules(
            left,
            config.get("modules-left").unwrap_or(&Value::Null),
            Section::Left,
            vertical,
            None,
            0,
        );
        if let Some(c) = center {
            b.add_modules(
                c,
                config.get("modules-center").unwrap_or(&Value::Null),
                Section::Center,
                vertical,
                None,
                0,
            );
        }
        b.add_modules(
            right,
            config.get("modules-right").unwrap_or(&Value::Null),
            Section::Right,
            vertical,
            None,
            0,
        );

        let spec = BarSpec {
            window,
            main,
            left,
            center,
            right,
            vertical,
            fixed_center: flag("fixed-center").unwrap_or(true),
            expand_left: flag("expand-left").unwrap_or(false),
            expand_center: flag("expand-center").unwrap_or(false),
            expand_right: flag("expand-right").unwrap_or(false),
            split: None,
        };
        let mut props = b.props;
        props.resize(b.tree.len(), NodeProps::default());
        BarModel {
            tree: b.tree,
            props,
            spec,
            modules: b.modules,
            drawers: b.drawers,
            sliders: b.sliders,
            geometry,
            notch_gap: None,
            warnings: b.warnings,
        }
    }

    /// Apply a placement: turn the split on or off (NORE-81) and keep the `.notch-gap` node in
    /// step (NORE-85). Returns true if the tree changed (restyle needed).
    pub fn apply_placement(&mut self, placement: &Placement) -> bool {
        let split = placement.notch_gap.map(|(a, b)| Split {
            gap: (a as f32, b as f32),
            margin: self.geometry.notch_margin as f32,
            max_segment: self.geometry.max_segment.map(|m| m as f32),
            center: self.geometry.notch_center,
        });
        let changed = split.is_some() != self.notch_gap.is_some();
        match (split.is_some(), self.notch_gap) {
            (true, None) => {
                let gap = self.tree.append(self.spec.main, "box");
                self.tree.set_classes(gap, &["notch-gap"]);
                if self.props.len() <= gap {
                    self.props.resize(gap + 1, NodeProps::default());
                }
                // Positioned by the renderer over the gap; it takes no space in the flow.
                self.props[gap].visible = false;
                self.notch_gap = Some(gap);
            }
            (false, Some(gap)) => {
                self.tree.remove(gap);
                self.notch_gap = None;
            }
            _ => {}
        }
        self.spec.split = split;
        changed
    }

    /// The module whose node is `node`, if any.
    pub fn module_at(&self, node: NodeId) -> Option<&ModuleSlot> {
        self.modules
            .iter()
            .find(|m| m.node == node || m.wrapper == node)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::{bar_frame, Rect};
    use serde_json::json;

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

    #[test]
    fn css_ids() {
        assert_eq!(css_id("custom/media"), "custom-media");
        assert_eq!(css_id("sway/workspaces"), "workspaces");
        assert_eq!(css_id("hyprland/window"), "window");
        assert_eq!(css_id("battery"), "battery");
        assert_eq!(css_id("group/hw"), "hw");
    }

    #[test]
    fn tree_matches_waybar() {
        let cfg = json!({
            "name": "main", "spacing": 4,
            "modules-left": ["sway/workspaces", "custom/media"],
            "modules-center": ["clock"],
            "modules-right": ["group/hw", "battery#bat2", "tray"],
            "group/hw": {"modules": ["cpu", "memory"]},
            "custom/media": {"expand": true, "priority": 3},
            "clock": {"rotate": 90}
        });
        let m = BarModel::new(&cfg, &macbook());
        assert!(m.warnings.is_empty(), "{:?}", m.warnings);
        let t = &m.tree;
        assert_eq!(
            t.describe(m.spec.window),
            "window#waybar.top.eDP-1.Built-in-Retina-Display.main.notched"
        );
        assert_eq!(t.describe(m.spec.main), "box.horizontal");
        assert_eq!(t.describe(m.spec.left), "box.modules-left");
        let names: Vec<String> = m.modules.iter().map(|s| t.describe(s.node)).collect();
        assert_eq!(
            names,
            [
                "box#workspaces.horizontal.module",
                "label#custom-media.module",
                "label#clock.module",
                "box#hw.vertical",
                "label#cpu.module",
                "label#memory.module",
                "label#battery.module.bat2",
                "box#tray.horizontal.module"
            ]
        );
        assert_eq!(t.describe(t.parent(m.modules[0].node).unwrap()), "widget");
        assert_eq!(m.modules[4].group, Some(3), "cpu is inside group/hw");
        assert_eq!(m.props[m.modules[1].wrapper].priority, 3);
        assert!(m.props[m.modules[1].wrapper].expand);
        assert_eq!(m.props[m.modules[2].node].rotate, 90);
        assert_eq!(
            m.props[m.spec.left].kind,
            NodeKind::Box {
                vertical: false,
                spacing: 4.0
            }
        );
    }

    #[test]
    fn notch_gap_follows_placement() {
        let cfg = json!({"menubar": "overlay", "modules-left": ["clock"]});
        let mut m = BarModel::new(&cfg, &macbook());
        let p = bar_frame(&m.geometry, &macbook(), false, (100.0, 20.0));
        assert!(m.apply_placement(&p));
        let gap = m.notch_gap.unwrap();
        assert_eq!(m.tree.describe(gap), "box.notch-gap");
        assert_eq!(m.spec.split.unwrap().gap, (790.0, 1010.0));
        assert!(!m.apply_placement(&p), "no change the second time");
        let below = bar_frame(
            &BarGeometry {
                menubar: crate::geometry::Menubar::Below,
                ..m.geometry.clone()
            },
            &macbook(),
            false,
            (100.0, 20.0),
        );
        assert!(m.apply_placement(&below));
        assert!(m.notch_gap.is_none() && !m.tree.is_alive(gap));
    }

    #[test]
    fn no_center_and_bad_input() {
        let cfg = json!({"no-center": true, "modules-left": ["a", 3], "modules-right": "nope", "position": "left"});
        let m = BarModel::new(&cfg, &macbook());
        assert_eq!(m.spec.center, None);
        assert!(m.spec.vertical);
        assert_eq!(m.tree.describe(m.spec.main), "box.vertical");
        assert_eq!(m.warnings.len(), 2, "{:?}", m.warnings);
        let deep = json!({"modules-left": ["group/a"], "group/a": {"modules": ["group/a"]}});
        let m = BarModel::new(&deep, &macbook());
        assert_eq!(
            m.warnings.len(),
            1,
            "recursion is bounded: {:?}",
            m.warnings
        );
    }

    #[test]
    fn drawers() {
        let config = json!({
            "modules-right": ["group/hw"],
            "group/hw": {"orientation": "inherit", "modules": ["cpu", "memory", "disk"],
                "drawer": {"children-class": "kid", "transition-duration": 300}},
        });
        let m = BarModel::new(&config, &macbook());
        assert_eq!(m.drawers.len(), 1);
        let d = &m.drawers[0];
        assert_eq!(m.modules[d.group].name, "group/hw");
        assert_eq!(m.modules[d.leader].name, "cpu");
        assert_eq!(d.duration_ms, 300);
        assert!(!d.start_open && !d.hide_leader);
        assert!(!m.props[d.revealer].visible);
        assert_eq!(m.tree.describe(d.revealer), "revealer.drawer");
        let mem = m.modules.iter().find(|x| x.name == "memory").unwrap();
        assert!(m.tree.has_class(mem.node, "kid"));
        let inner = m.tree.parent(mem.wrapper).unwrap();
        assert_eq!(m.tree.parent(inner), Some(d.revealer));
        let cpu = &m.modules[d.leader];
        assert!(!m.tree.has_class(cpu.node, "kid"));
        // Right to left: the revealer comes first.
        let config = json!({
            "modules-left": ["group/g"],
            "group/g": {"modules": ["a", "b"], "drawer": {"transition-left-to-right": false}},
        });
        let m = BarModel::new(&config, &macbook());
        let d = &m.drawers[0];
        let group_box = m.modules[d.group].node;
        assert_eq!(m.tree.children(group_box)[0], d.revealer);
        assert!(m.tree.has_class(
            m.modules.iter().find(|x| x.name == "b").unwrap().node,
            "drawer-child"
        ));
    }

    #[test]
    fn sliders() {
        let config = json!({"modules-right": ["pulseaudio/slider"]});
        let m = BarModel::new(&config, &macbook());
        let sl = m.sliders[0];
        let slot = &m.modules[sl.slot];
        assert_eq!(
            m.tree.describe(slot.node),
            "scale#pulseaudio-slider.module.horizontal"
        );
        assert_eq!(m.tree.describe(sl.trough), "trough");
        assert_eq!(m.tree.children(sl.trough), &[sl.highlight, sl.knob]);
        assert_eq!(Slider::highlight_len(0.5, 110.0, 10.0), 50.0);
        assert_eq!(Slider::highlight_len(2.0, 110.0, 10.0), 100.0);
        assert_eq!(Slider::value_at(55.0, 0.0, 110.0, 10.0), 0.5);
        assert_eq!(Slider::value_at(-5.0, 0.0, 110.0, 10.0), 0.0);
    }

    #[test]
    fn box_modules() {
        let config = json!({"modules-left": ["niri/workspaces"], "modules-right": ["tray"], "tray": {"spacing": 10}});
        let m = BarModel::new(&config, &macbook());
        let ws = &m.modules[0];
        assert_eq!(m.tree.describe(ws.node), "box#workspaces.horizontal.module");
        assert_eq!(
            m.tree.describe(m.modules[1].node),
            "box#tray.horizontal.module"
        );
        assert!(m.tree.children(ws.node).is_empty());
    }
}
