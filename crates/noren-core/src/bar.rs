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

/// A bar's model: its node tree and how to lay it out.
#[derive(Debug)]
pub struct BarModel {
    pub tree: StyleTree,
    pub props: Vec<NodeProps>,
    pub spec: BarSpec,
    pub modules: Vec<ModuleSlot>,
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

    fn add_module(
        &mut self,
        parent: NodeId,
        name: &str,
        section: Section,
        parent_vertical: bool,
        group: Option<usize>,
        depth: usize,
    ) {
        let (kind, instance) = match name.split_once('#') {
            Some((k, i)) => (k, Some(i)),
            None => (name, None),
        };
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

        if let Some(group_name) = kind.strip_prefix("group/") {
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
            self.add_modules(b, &children, section, vertical, Some(index), depth + 1);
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
            warnings,
            vertical,
        };

        let window = b.tree.add_root("window");
        b.tree.set_id(window, Some("waybar"));
        let mut classes = vec![
            geometry.position.css_class().to_string(),
            display.connector.clone(),
            css_class_name(&display.name),
        ];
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
                "label#workspaces.module",
                "label#custom-media.module",
                "label#clock.module",
                "box#hw.vertical",
                "label#cpu.module",
                "label#memory.module",
                "label#battery.module.bat2",
                "label#tray.module"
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
}
