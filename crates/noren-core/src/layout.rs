//! Layout: GTK box semantics on taffy (NORE-156..163) plus the notch split (NORE-81/82/86).
//!
//! The bar's node tree is the CSS tree from `noren-css` ([`StyleTree`]). Inside each of the
//! three sections (`.modules-left/center/right`), taffy lays out boxes as flex rows or columns
//! (GTK `GtkBox`) and leaves (labels, images) as measured items. The main box's three slots
//! follow `GtkBox` exactly, which flexbox can't express:
//!
//! - **`fixed-center: true`** (default): `set_center_widget`. The center section is centered
//!   on the whole bar and only pushed aside when a side section would overlap it.
//! - **`fixed-center: false`**: `pack_start(center, expand = true)`. The center section takes
//!   the leftover space and is centered in it (filled with `expand-center`).
//! - **`expand-left/right`**: the side section grows into the free space.
//! - **Notch split** (ADR-008): left and right go in segments either side of the gap, kept
//!   `notch-margin` clear of it and capped at `max-segment`. `modules-center` follows
//!   `notch-center`. Modules that don't fit are hidden, lowest `priority` and innermost first.
//!
//! Everything is in points, in window-local coordinates (origin at the window's top-left).

use std::collections::HashMap;

use noren_css::{ComputedStyle, NodeId, StyleTree};
use taffy::prelude::{auto, length, FlexDirection, Size, Style, TaffyMaxContent, TaffyTree};
use taffy::{AlignItems, LengthPercentage, LengthPercentageAuto};

use crate::geometry::{NotchCenter, Rect};

/// Layout properties a node has beyond its CSS: what kind of widget it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NodeProps {
    pub kind: NodeKind,
    /// GTK `expand`: grow into free space along the parent box's axis.
    pub expand: bool,
    /// Hidden widgets take no space and no spacing (GTK `hide()`).
    pub visible: bool,
    /// ➕ Overflow priority of a module wrapper (higher stays longer; NORE-86).
    pub priority: i32,
    /// Label `rotate` (0, 90, 180, 270): 90/270 swap the measured size (NORE-162).
    pub rotate: u16,
    /// A revealer mid-transition (NORE-191): at most this many points along its own axis,
    /// clipping its children.
    pub reveal: Option<f32>,
    /// Centered on the parent's cross axis instead of stretched (a scale's `contents`).
    pub center: bool,
    /// A widget inside a module (a tray icon) that the overflow pass drops, innermost first,
    /// before it hides any whole module.
    pub droppable: bool,
}

impl Default for NodeProps {
    fn default() -> Self {
        NodeProps {
            kind: NodeKind::Box {
                vertical: false,
                spacing: 0.0,
            },
            expand: false,
            visible: true,
            priority: 0,
            rotate: 0,
            reveal: None,
            center: false,
            droppable: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NodeKind {
    /// A `GtkBox`: children in a row (or column), `spacing` points apart.
    Box { vertical: bool, spacing: f32 },
    /// Text or an image, sized by [`Measure`].
    Leaf,
}

/// Measures leaves. `noren-render` implements this with CoreText (labels, including
/// `min-length`/`max-length` in characters, NORE-160) and image sizes; tests use fixed sizes.
pub trait Measure {
    /// The leaf's content-box size (without padding or border), unrotated.
    fn measure(&mut self, node: NodeId, style: &ComputedStyle) -> (f32, f32);
}

/// The bar's structure: which nodes are the window, the main box and the three sections.
#[derive(Clone, Debug, PartialEq)]
pub struct BarSpec {
    pub window: NodeId,
    pub main: NodeId,
    pub left: NodeId,
    /// `None` with `no-center: true`.
    pub center: Option<NodeId>,
    pub right: NodeId,
    pub vertical: bool,
    pub fixed_center: bool,
    pub expand_left: bool,
    pub expand_center: bool,
    pub expand_right: bool,
    pub split: Option<Split>,
}

/// The notch gap for a split layout, from [`crate::geometry::Placement::notch_gap`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Split {
    /// Window-local x range of the gap.
    pub gap: (f32, f32),
    pub margin: f32,
    pub max_segment: Option<f32>,
    pub center: NotchCenter,
}

/// A computed layout.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BarLayout {
    /// Border box of each laid-out node, window-local. `None` for hidden nodes.
    pub rects: Vec<Option<Rect>>,
    /// Module nodes hidden because they didn't fit beside the notch (NORE-86).
    pub overflowed: Vec<NodeId>,
    /// `modules-center` hidden by `notch-center: hide`.
    pub center_hidden: bool,
    /// The notch gap across the main box, where the `.notch-gap` node is drawn.
    pub gap: Option<Rect>,
    /// Measured leaf sizes, for the text-update fast path (NORE-163).
    pub leaf_sizes: HashMap<NodeId, (f32, f32)>,
    /// Nodes whose children are clipped to their bounds (revealers mid-transition).
    pub clips: Vec<NodeId>,
}

impl BarLayout {
    pub fn rect(&self, node: NodeId) -> Option<Rect> {
        self.rects.get(node).copied().flatten()
    }

    /// NORE-163: after a leaf's content changed, does the bar need a relayout, or only a
    /// redraw of that leaf? Relayout is needed when its measured size changed.
    pub fn needs_relayout(&self, node: NodeId, new_size: (f32, f32)) -> bool {
        self.leaf_sizes
            .get(&node)
            .is_none_or(|&(w, h)| (w - new_size.0).abs() > 0.01 || (h - new_size.1).abs() > 0.01)
    }
}

struct Inputs<'a> {
    tree: &'a StyleTree,
    styles: &'a [Option<ComputedStyle>],
    props: &'a [NodeProps],
    /// Extra nodes hidden by the overflow pass.
    hidden: &'a [NodeId],
}

impl Inputs<'_> {
    fn style(&self, n: NodeId) -> &ComputedStyle {
        self.styles
            .get(n)
            .and_then(Option::as_ref)
            .expect("layout needs a computed style for every node; run Styler::restyle first")
    }
    fn props(&self, n: NodeId) -> NodeProps {
        self.props.get(n).copied().unwrap_or_default()
    }
    fn visible(&self, n: NodeId) -> bool {
        self.props(n).visible && !self.hidden.contains(&n)
    }
}

/// Margin, border+padding of a node: (margin, frame) as insets on each side.
fn boxes(s: &ComputedStyle) -> (Sides, Sides) {
    let m = Sides {
        top: s.margin.top,
        right: s.margin.right,
        bottom: s.margin.bottom,
        left: s.margin.left,
    };
    let f = Sides {
        top: s.border_width.top + s.padding.top,
        right: s.border_width.right + s.padding.right,
        bottom: s.border_width.bottom + s.padding.bottom,
        left: s.border_width.left + s.padding.left,
    };
    (m, f)
}

#[derive(Clone, Copy, Debug, Default)]
struct Sides {
    top: f32,
    right: f32,
    bottom: f32,
    left: f32,
}

impl Sides {
    fn main(&self, vertical: bool) -> f32 {
        if vertical {
            self.top + self.bottom
        } else {
            self.left + self.right
        }
    }
    fn cross(&self, vertical: bool) -> f32 {
        self.main(!vertical)
    }
    fn start(&self, vertical: bool) -> f32 {
        if vertical {
            self.top
        } else {
            self.left
        }
    }
    fn cross_start(&self, vertical: bool) -> f32 {
        self.start(!vertical)
    }
}

/// A taffy tree for one section subtree.
struct SectionTree {
    taffy: TaffyTree<NodeId>,
    root: taffy::NodeId,
    map: Vec<(taffy::NodeId, NodeId)>,
}

/// A GTK content-box minimum as a border-box one: no minimum stays none.
fn content_min(min: f32, chrome: f32) -> f32 {
    if min > 0.0 {
        min + chrome
    } else {
        0.0
    }
}

fn taffy_style(i: &Inputs, n: NodeId) -> Style {
    let s = i.style(n);
    let p = i.props(n);
    let lp = |v: f32| LengthPercentage::length(v);
    let lpa = |v: f32| LengthPercentageAuto::length(v);
    let mut st = Style {
        margin: taffy::Rect {
            left: lpa(s.margin.left),
            right: lpa(s.margin.right),
            top: lpa(s.margin.top),
            bottom: lpa(s.margin.bottom),
        },
        padding: taffy::Rect {
            left: lp(s.padding.left),
            right: lp(s.padding.right),
            top: lp(s.padding.top),
            bottom: lp(s.padding.bottom),
        },
        border: taffy::Rect {
            left: lp(s.border_width.left),
            right: lp(s.border_width.right),
            top: lp(s.border_width.top),
            bottom: lp(s.border_width.bottom),
        },
        // GTK's min-width/min-height size the content box, padding and border come on top
        // (Adwaita's `button { min-width: 16px; padding: 4px 9px }` is 34px wide); taffy's
        // minimums are border-box.
        min_size: Size {
            width: lpa(content_min(
                s.min_width,
                s.padding.left + s.padding.right + s.border_width.left + s.border_width.right,
            )),
            height: lpa(content_min(
                s.min_height,
                s.padding.top + s.padding.bottom + s.border_width.top + s.border_width.bottom,
            )),
        },
        flex_grow: if p.expand { 1.0 } else { 0.0 },
        // GTK never squeezes a child below its minimum, which for labels is the full text.
        flex_shrink: 0.0,
        // GTK's default fill alignment on the cross axis.
        align_items: AlignItems::STRETCH,
        ..Style::default()
    };
    if let (Some(max), NodeKind::Box { vertical, .. }) = (p.reveal, p.kind) {
        // Hidden overflow drops the automatic minimum size, so the box can shrink below its
        // content; the renderer clips what sticks out.
        st.overflow = taffy::Point {
            x: taffy::Overflow::Hidden,
            y: taffy::Overflow::Hidden,
        };
        if vertical {
            st.max_size.height = length(max.max(0.0));
        } else {
            st.max_size.width = length(max.max(0.0));
        }
    }
    if p.center {
        st.align_self = Some(AlignItems::CENTER);
    }
    if let NodeKind::Box { vertical, spacing } = p.kind {
        st.flex_direction = if vertical {
            FlexDirection::Column
        } else {
            FlexDirection::Row
        };
        st.gap = if vertical {
            Size {
                width: lp(0.0),
                height: lp(spacing),
            }
        } else {
            Size {
                width: lp(spacing),
                height: lp(0.0),
            }
        };
    }
    st
}

fn build_section(i: &Inputs, section: NodeId) -> SectionTree {
    fn add(
        i: &Inputs,
        t: &mut TaffyTree<NodeId>,
        map: &mut Vec<(taffy::NodeId, NodeId)>,
        n: NodeId,
    ) -> taffy::NodeId {
        let style = taffy_style(i, n);
        let id = match i.props(n).kind {
            NodeKind::Leaf => t.new_leaf_with_context(style, n).expect("taffy leaf"),
            NodeKind::Box { .. } => {
                let kids: Vec<taffy::NodeId> = i
                    .tree
                    .children(n)
                    .iter()
                    .copied()
                    .filter(|&c| i.visible(c))
                    .map(|c| add(i, t, map, c))
                    .collect();
                t.new_with_children(style, &kids).expect("taffy box")
            }
        };
        map.push((id, n));
        id
    }
    let mut taffy = TaffyTree::new();
    let mut map = vec![];
    let root = add(i, &mut taffy, &mut map, section);
    SectionTree { taffy, root, map }
}

/// Run taffy on a section. `size` is the section's border box (main, cross) or `None` for its
/// natural (max-content) size. Returns the border-box size taffy settled on.
fn compute(
    i: &Inputs,
    t: &mut SectionTree,
    size: Option<(f32, f32)>,
    vertical: bool,
    measure: &mut dyn Measure,
    leaf_sizes: &mut HashMap<NodeId, (f32, f32)>,
) -> (f32, f32) {
    let root_style = {
        let mut s = t.taffy.style(t.root).expect("root").clone();
        // The section's margin is handled by the caller (the main box places sections).
        s.margin = taffy::Rect::zero();
        s.size = match size {
            Some((m, c)) if vertical => Size {
                width: length(c),
                height: length(m),
            },
            Some((m, c)) => Size {
                width: length(m),
                height: length(c),
            },
            None => Size {
                width: auto(),
                height: auto(),
            },
        };
        s
    };
    t.taffy.set_style(t.root, root_style).expect("style");
    t.taffy
        .compute_layout_with_measure(t.root, Size::MAX_CONTENT, |inputs, _id, ctx, style| {
            taffy::compute_leaf_layout(
                inputs,
                style,
                |_, _| 0.0,
                |known, _available| {
                    let Some(&mut n) = ctx else { return Size::ZERO };
                    let (mut w, mut h) = *leaf_sizes
                        .entry(n)
                        .or_insert_with(|| measure.measure(n, i.style(n)));
                    if matches!(i.props(n).rotate % 360, 90 | 270) {
                        std::mem::swap(&mut w, &mut h);
                    }
                    Size {
                        width: known.width.unwrap_or(w),
                        height: known.height.unwrap_or(h),
                    }
                },
            )
        })
        .expect("taffy layout");
    let l = t.taffy.layout(t.root).expect("layout");
    if vertical {
        (l.size.height, l.size.width)
    } else {
        (l.size.width, l.size.height)
    }
}

/// Write the border boxes of a laid-out section, offset to window coordinates.
fn collect(t: &SectionTree, origin: (f32, f32), rects: &mut [Option<Rect>]) {
    let ours: HashMap<taffy::NodeId, NodeId> = t.map.iter().copied().collect();
    fn walk(
        t: &SectionTree,
        ours: &HashMap<taffy::NodeId, NodeId>,
        id: taffy::NodeId,
        at: (f32, f32),
        rects: &mut [Option<Rect>],
    ) {
        let l = t.taffy.layout(id).expect("layout");
        let (x, y) = (at.0 + l.location.x, at.1 + l.location.y);
        if let Some(&n) = ours.get(&id) {
            if n < rects.len() {
                rects[n] = Some(Rect::new(
                    x as f64,
                    y as f64,
                    l.size.width as f64,
                    l.size.height as f64,
                ));
            }
        }
        for c in t.taffy.children(id).expect("children") {
            walk(t, ours, c, (x, y), rects);
        }
    }
    // The root's own location is (0, 0); `origin` is where the caller put it.
    let l = t.taffy.layout(t.root).expect("layout");
    walk(
        t,
        &ours,
        t.root,
        (origin.0 - l.location.x, origin.1 - l.location.y),
        rects,
    );
}

/// A section's natural size including its margins: (main, cross).
fn natural(
    i: &Inputs,
    n: NodeId,
    vertical: bool,
    measure: &mut dyn Measure,
    leaf_sizes: &mut HashMap<NodeId, (f32, f32)>,
) -> (f32, f32) {
    let mut t = build_section(i, n);
    let (m, c) = compute(i, &mut t, None, vertical, measure, leaf_sizes);
    let (margin, _) = boxes(i.style(n));
    (m + margin.main(vertical), c + margin.cross(vertical))
}

/// Window + main box chrome: (start offset, total) along both axes.
fn chrome(i: &Inputs, spec: &BarSpec) -> (Sides, Sides) {
    let (_, wf) = boxes(i.style(spec.window));
    let (mm, mf) = boxes(i.style(spec.main));
    let outer = Sides {
        top: wf.top + mm.top,
        right: wf.right + mm.right,
        bottom: wf.bottom + mm.bottom,
        left: wf.left + mm.left,
    };
    (outer, mf)
}

/// The bar's minimum size (width, height): what the window needs to show all its content.
/// Feed it to [`crate::geometry::bar_frame`] as `content`.
pub fn natural_size(
    tree: &StyleTree,
    styles: &[Option<ComputedStyle>],
    props: &[NodeProps],
    spec: &BarSpec,
    measure: &mut dyn Measure,
) -> (f32, f32) {
    let i = Inputs {
        tree,
        styles,
        props,
        hidden: &[],
    };
    let v = spec.vertical;
    let mut sizes = HashMap::new();
    let sections: Vec<NodeId> = [Some(spec.left), spec.center, Some(spec.right)]
        .into_iter()
        .flatten()
        .filter(|&n| i.visible(n))
        .collect();
    let (mut main, mut cross) = (0.0f32, 0.0f32);
    for s in sections {
        let (m, c) = natural(&i, s, v, measure, &mut sizes);
        main += m;
        cross = cross.max(c);
    }
    let (outer, inner) = chrome(&i, spec);
    let main = main + outer.main(v) + inner.main(v);
    let cross = cross.max(i.style(spec.main).min_height) + outer.cross(v) + inner.cross(v);
    if v {
        (cross, main)
    } else {
        (main, cross)
    }
}

/// Where each section goes along the main axis: (start, length) in main-box content coords.
#[derive(Debug, PartialEq)]
struct Slots {
    left: (f32, f32),
    center: Option<(f32, f32)>,
    right: (f32, f32),
}

/// GTK's main-box allocation without a notch.
fn allocate(len: f32, nl: f32, nc: Option<f32>, nr: f32, spec: &BarSpec) -> Slots {
    match nc {
        Some(nc) if spec.fixed_center => {
            // gtk_box_size_allocate_with_center
            let mut pos = (len - nc) / 2.0;
            if pos < nl {
                pos = nl;
            } else if len - pos - nc < nr {
                pos = (len - nc - nr).max(nl);
            }
            let left_w = if spec.expand_left { pos } else { nl };
            let right_w = if spec.expand_right {
                (len - pos - nc).max(nr)
            } else {
                nr
            };
            Slots {
                left: (0.0, left_w),
                center: Some((pos, nc)),
                right: (len - right_w, right_w),
            }
        }
        Some(nc) => {
            // pack_start(left, expand_left) · pack_start(center, expand = true, fill = expand_center) · pack_end(right)
            let n = 1 + spec.expand_left as u32 + spec.expand_right as u32;
            let share = ((len - nl - nc - nr) / n as f32).max(0.0);
            let left_w = nl + if spec.expand_left { share } else { 0.0 };
            let right_w = nr + if spec.expand_right { share } else { 0.0 };
            let slot = (left_w, nc + share);
            let center = if spec.expand_center {
                slot
            } else {
                (slot.0 + (slot.1 - nc) / 2.0, nc)
            };
            Slots {
                left: (0.0, left_w),
                center: Some(center),
                right: (len - right_w, right_w),
            }
        }
        None => {
            let extra = (len - nl - nr).max(0.0);
            let n = spec.expand_left as u32 + spec.expand_right as u32;
            let share = if n > 0 { extra / n as f32 } else { 0.0 };
            let left_w = nl + if spec.expand_left { share } else { 0.0 };
            let right_w = nr + if spec.expand_right { share } else { 0.0 };
            Slots {
                left: (0.0, left_w),
                center: None,
                right: (len - right_w, right_w),
            }
        }
    }
}

/// Lay the bar out in a window of `size` (from [`crate::geometry::bar_frame`]).
pub fn layout(
    tree: &StyleTree,
    styles: &[Option<ComputedStyle>],
    props: &[NodeProps],
    spec: &BarSpec,
    size: (f32, f32),
    measure: &mut dyn Measure,
) -> BarLayout {
    let v = spec.vertical;
    let mut out = BarLayout {
        rects: vec![None; tree.len()],
        clips: props
            .iter()
            .enumerate()
            .filter(|(_, p)| p.reveal.is_some())
            .map(|(n, _)| n)
            .collect(),
        ..BarLayout::default()
    };
    let mut hidden: Vec<NodeId> = vec![];
    let i0 = Inputs {
        tree,
        styles,
        props,
        hidden: &[],
    };
    let (outer, inner) = chrome(&i0, spec);
    let (main_len, cross_len) = if v {
        (size.1, size.0)
    } else {
        (size.0, size.1)
    };
    // Main box border box, and its content box where sections go.
    let main_box = (
        outer.start(v),
        outer.cross_start(v),
        main_len - outer.main(v),
        cross_len - outer.cross(v),
    );
    let content = (
        main_box.0 + inner.start(v),
        main_box.1 + inner.cross_start(v),
        main_box.2 - inner.main(v),
        main_box.3 - inner.cross(v),
    );

    let split = spec.split.filter(|_| !v);
    let center = spec.center.filter(|&c| i0.visible(c));
    if let (Some(sp), Some(_)) = (split, center) {
        if sp.center == NotchCenter::Hide {
            out.center_hidden = true;
        }
    }
    let center = center.filter(|_| !out.center_hidden);

    // Natural sizes, then (for a split) hide modules that don't fit, re-measuring as we go.
    let mut sizes = HashMap::new();
    let slots = loop {
        let i = Inputs {
            tree,
            styles,
            props,
            hidden: &hidden,
        };
        let nat =
            |n: NodeId, sizes: &mut HashMap<NodeId, (f32, f32)>, measure: &mut dyn Measure| {
                if i.visible(n) {
                    natural(&i, n, v, measure, sizes).0
                } else {
                    0.0
                }
            };
        let nl = nat(spec.left, &mut sizes, measure);
        let nr = nat(spec.right, &mut sizes, measure);
        let nc = center.map(|c| nat(c, &mut sizes, measure));
        let Some(sp) = split else {
            break allocate(content.2, nl, nc, nr, spec);
        };
        // Segments in content coordinates, kept notch-margin clear of the gap.
        let g0 = sp.gap.0 - content.0;
        let g1 = sp.gap.1 - content.0;
        let mut seg_l = (0.0f32, (g0 - sp.margin).clamp(0.0, content.2));
        let mut seg_r = ((g1 + sp.margin).clamp(0.0, content.2), content.2);
        if let Some(max) = sp.max_segment {
            seg_l.1 = seg_l.1.min(max);
            seg_r.0 = seg_r.0.max(content.2 - max);
        }
        let (wl, wr) = (seg_l.1 - seg_l.0, seg_r.1 - seg_r.0);
        let (cl, cr) = match (sp.center, nc) {
            (NotchCenter::Left, Some(c)) => (c, 0.0),
            (NotchCenter::Right, Some(c)) => (0.0, c),
            _ => (0.0, 0.0),
        };
        // Overflow: hide one module from the side that doesn't fit, then measure again.
        let over_l = nl + cl > wl + 0.5;
        let over_r = nr + cr > wr + 0.5;
        if over_l || over_r {
            let i = Inputs {
                tree,
                styles,
                props,
                hidden: &hidden,
            };
            let mut sections = vec![];
            if over_l {
                // Innermost first: center (if it sits here) then left's last module.
                if sp.center == NotchCenter::Left {
                    sections.extend(center.map(|c| (c, true)));
                }
                sections.push((spec.left, true));
            }
            if over_r {
                if sp.center == NotchCenter::Right {
                    sections.extend(center.map(|c| (c, false)));
                }
                sections.push((spec.right, false));
            }
            // With nothing left to hide, the segment clips.
            if let Some(n) = pick_victim(&i, &sections) {
                hidden.push(n);
                continue;
            }
        }
        let left = if spec.expand_left {
            (seg_l.0, wl.max(nl))
        } else {
            (seg_l.0, nl)
        };
        let right = if spec.expand_right {
            (seg_r.1 - wr.max(nr), wr.max(nr))
        } else {
            (seg_r.1 - nr, nr)
        };
        let center = nc.map(|c| match sp.center {
            NotchCenter::Left => (seg_l.1 - c, c),
            _ => (seg_r.0, c),
        });
        break Slots {
            left,
            center,
            right,
        };
    };
    out.overflowed = hidden.clone();
    if let Some(sp) = split {
        out.gap = Some(Rect::new(
            sp.gap.0 as f64,
            main_box.1 as f64,
            (sp.gap.1 - sp.gap.0) as f64,
            main_box.3 as f64,
        ));
    }

    // Final pass: lay each section out in its slot and collect rects.
    let i = Inputs {
        tree,
        styles,
        props,
        hidden: &hidden,
    };
    let to_xy = |main: f32, cross: f32| if v { (cross, main) } else { (main, cross) };
    let wsz = to_xy(main_len, cross_len);
    out.rects[spec.window] = Some(Rect::new(0.0, 0.0, wsz.0 as f64, wsz.1 as f64));
    let (mx, my) = to_xy(main_box.0, main_box.1);
    let (mw, mh) = to_xy(main_box.2, main_box.3);
    out.rects[spec.main] = Some(Rect::new(mx as f64, my as f64, mw as f64, mh as f64));
    let placed = [
        (spec.left, Some(slots.left)),
        (spec.right, Some(slots.right)),
    ]
    .into_iter()
    .chain(center.map(|c| (c, slots.center)))
    .filter(|(n, _)| i.visible(*n));
    for (section, slot) in placed {
        let Some((start, len)) = slot else { continue };
        let (margin, _) = boxes(i.style(section));
        let mut t = build_section(&i, section);
        let main_size = (len - margin.main(v)).max(0.0);
        let cross_size = (content.3 - margin.cross(v)).max(0.0);
        compute(
            &i,
            &mut t,
            Some((main_size, cross_size)),
            v,
            measure,
            &mut sizes,
        );
        let origin = to_xy(
            content.0 + start + margin.start(v),
            content.1 + margin.cross_start(v),
        );
        collect(&t, origin, &mut out.rects);
    }
    out.leaf_sizes = sizes;
    out
}

/// The module to hide next from these sections: lowest priority first, then innermost
/// (closest to the notch). `inner_is_end`: the section's notch side is its end.
fn pick_victim(i: &Inputs, sections: &[(NodeId, bool)]) -> Option<NodeId> {
    // Droppable widgets go first, innermost first.
    for &(section, inner_is_end) in sections {
        let mut found = vec![];
        let mut stack: Vec<NodeId> = i.tree.children(section).iter().rev().copied().collect();
        while let Some(n) = stack.pop() {
            if !i.visible(n) {
                continue;
            }
            if i.props(n).droppable {
                found.push(n);
            } else {
                stack.extend(i.tree.children(n).iter().rev().copied());
            }
        }
        let pick = if inner_is_end {
            found.last()
        } else {
            found.first()
        };
        if let Some(&n) = pick {
            return Some(n);
        }
    }
    let mut best: Option<(i32, usize, NodeId)> = None;
    let mut rank = 0usize;
    for &(section, inner_is_end) in sections {
        let mut kids: Vec<NodeId> = i
            .tree
            .children(section)
            .iter()
            .copied()
            .filter(|&c| i.visible(c))
            .collect();
        if inner_is_end {
            kids.reverse();
        }
        for k in kids {
            let p = i.props(k).priority;
            // Lower priority wins; ties go to the earlier (more inner) candidate.
            if best.is_none_or(|(bp, br, _)| p < bp || (p == bp && rank < br)) {
                best = Some((p, rank, k));
            }
            rank += 1;
        }
    }
    best.map(|(_, _, n)| n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use noren_css::{ColorScheme, Styler, Stylesheet};

    /// Every leaf is 10 pt per character of its node name's id, 16 pt tall.
    struct Fixed(HashMap<NodeId, f32>);
    impl Measure for Fixed {
        fn measure(&mut self, node: NodeId, _: &ComputedStyle) -> (f32, f32) {
            (*self.0.get(&node).unwrap_or(&0.0), 16.0)
        }
    }

    struct Bar {
        tree: StyleTree,
        styles: Vec<Option<ComputedStyle>>,
        props: Vec<NodeProps>,
        spec: BarSpec,
        widths: HashMap<NodeId, f32>,
        modules: HashMap<&'static str, NodeId>,
    }

    /// window > box > [left, center, right] > widget > label#<name>, with label widths.
    fn bar(
        css: &str,
        left: &[(&'static str, f32)],
        center: &[(&'static str, f32)],
        right: &[(&'static str, f32)],
    ) -> Bar {
        let mut t = StyleTree::new();
        let w = t.add_root("window");
        t.set_id(w, Some("waybar"));
        let main = t.append(w, "box");
        let mut widths = HashMap::new();
        let mut modules = HashMap::new();
        let mut props = vec![NodeProps::default(); 64];
        let mut section = |t: &mut StyleTree, class: &str, mods: &[(&'static str, f32)]| {
            let s = t.append(main, "box");
            t.set_classes(s, &[class]);
            for &(name, width) in mods {
                let wd = t.append(s, "widget");
                let l = t.append(wd, "label");
                t.set_id(l, Some(name));
                t.set_classes(l, &["module"]);
                props[l].kind = NodeKind::Leaf;
                widths.insert(l, width);
                modules.insert(name, wd);
            }
            s
        };
        let l = section(&mut t, "modules-left", left);
        let c = section(&mut t, "modules-center", center);
        let r = section(&mut t, "modules-right", right);
        let styler = Styler::new(Stylesheet::parse(css, None), ColorScheme::Dark);
        let mut styles = vec![];
        styler.restyle(&mut t, &mut styles);
        let spec = BarSpec {
            window: w,
            main,
            left: l,
            center: Some(c),
            right: r,
            vertical: false,
            fixed_center: true,
            expand_left: false,
            expand_center: false,
            expand_right: false,
            split: None,
        };
        Bar {
            tree: t,
            styles,
            props,
            spec,
            widths,
            modules,
        }
    }

    impl Bar {
        fn run(&self, size: (f32, f32)) -> BarLayout {
            layout(
                &self.tree,
                &self.styles,
                &self.props,
                &self.spec,
                size,
                &mut Fixed(self.widths.clone()),
            )
        }
        fn natural(&self) -> (f32, f32) {
            natural_size(
                &self.tree,
                &self.styles,
                &self.props,
                &self.spec,
                &mut Fixed(self.widths.clone()),
            )
        }
        fn x(&self, l: &BarLayout, module: &str) -> (f64, f64) {
            let r = l
                .rect(self.modules[module])
                .unwrap_or_else(|| panic!("{module} not laid out"));
            (r.x, r.w)
        }
    }

    const CSS: &str = "window { border: none; } .modules-left, .modules-right { margin: 0 10px; } \
                       .module { padding: 0 5px; } .modules-left > widget + widget { margin-left: 4px; }";

    #[test]
    fn min_sizes_are_content_box_as_in_gtk() {
        // Adwaita's button: min-width 16 plus 9px padding each side is 34 wide, whatever the
        // label (NORE-426). A wider label wins.
        let b = bar(
            "window { border: none; } .module { padding: 0 9px; min-width: 16px; min-height: 24px; } \
             #clock { border: 1px solid; }",
            &[("one", 8.0), ("wide", 40.0)],
            &[("clock", 8.0)],
            &[],
        );
        let l = b.run((1000.0, 30.0));
        assert_eq!(b.x(&l, "one").1, 34.0);
        assert_eq!(b.x(&l, "wide").1, 58.0);
        assert_eq!(b.x(&l, "clock").1, 36.0, "the border adds too");
        assert_eq!(l.rect(b.modules["one"]).unwrap().h, 30.0);
        assert_eq!(
            b.natural().1,
            26.0,
            "min-height 24 plus the clock's 1px borders"
        );
    }

    #[test]
    fn natural_size_and_fixed_center() {
        let b = bar(
            CSS,
            &[("workspaces", 100.0)],
            &[("clock", 50.0)],
            &[("battery", 40.0), ("cpu", 30.0)],
        );
        // left 10+110+10, center 60, right 10+50+40+10 → 130 + 60 + 110; height 16.
        assert_eq!(b.natural(), (300.0, 16.0));
        let l = b.run((1000.0, 30.0));
        assert_eq!(b.x(&l, "workspaces"), (10.0, 110.0));
        assert_eq!(b.x(&l, "clock"), (470.0, 60.0), "centered on the bar");
        assert_eq!(b.x(&l, "cpu"), (950.0, 40.0));
        assert_eq!(b.x(&l, "battery"), (900.0, 50.0));
        assert_eq!(
            l.rect(b.modules["clock"]).unwrap().h,
            30.0,
            "fill the bar height"
        );
        // A long left side pushes the center over.
        let b = bar(CSS, &[("workspaces", 600.0)], &[("clock", 50.0)], &[]);
        let l = b.run((1000.0, 30.0));
        assert_eq!(b.x(&l, "clock"), (630.0, 60.0));
    }

    #[test]
    fn packed_center_and_expand() {
        let mut b = bar(
            CSS,
            &[("workspaces", 100.0)],
            &[("clock", 50.0)],
            &[("battery", 40.0)],
        );
        b.spec.fixed_center = false;
        // left 130, right 70, center slot = 1000-130-70 = 800 → clock centered in it.
        let l = b.run((1000.0, 30.0));
        assert_eq!(b.x(&l, "clock"), (130.0 + 370.0, 60.0));
        b.spec.expand_left = true;
        // extra 740 shared by left and center: 370 each.
        let l = b.run((1000.0, 30.0));
        assert_eq!(l.rect(b.spec.left).unwrap().w, 130.0 - 20.0 + 370.0);
        assert_eq!(
            b.x(&l, "clock"),
            (500.0 + (430.0 - 60.0) / 2.0, 60.0),
            "centered in its 60 + 370 slot"
        );
    }

    #[test]
    fn revealers_clamp_and_clip() {
        let mut b = bar("", &[("a", 30.0), ("b", 40.0)], &[], &[]);
        let wb = b.modules["b"];
        let full = b.run((500.0, 20.0)).rect(wb).unwrap().w;
        assert_eq!(full, 40.0);
        b.props[wb].reveal = Some(15.0);
        let l = b.run((500.0, 20.0));
        assert_eq!(l.rect(wb).unwrap().w, 15.0);
        assert_eq!(l.clips, vec![wb]);
        b.props[wb].reveal = Some(0.0);
        assert_eq!(b.run((500.0, 20.0)).rect(wb).unwrap().w, 0.0);
    }

    #[test]
    fn hidden_modules_take_no_space() {
        let mut b = bar(CSS, &[("a", 50.0), ("b", 50.0), ("c", 50.0)], &[], &[]);
        b.props[b.modules["b"]].visible = false;
        let l = b.run((1000.0, 30.0));
        assert_eq!(l.rect(b.modules["b"]), None);
        // a at 10, (60 wide) then c with its 4 px sibling margin (`b` is gone from the tree).
        assert_eq!(b.x(&l, "c"), (10.0 + 60.0 + 4.0, 60.0));
    }

    #[test]
    fn notch_split_and_center_policy() {
        let mut b = bar(
            CSS,
            &[("workspaces", 100.0)],
            &[("clock", 50.0)],
            &[("battery", 40.0)],
        );
        let split = Split {
            gap: (790.0, 1010.0),
            margin: 80.0,
            max_segment: None,
            center: NotchCenter::Right,
        };
        b.spec.split = Some(split);
        let l = b.run((1800.0, 38.0));
        assert_eq!(b.x(&l, "workspaces"), (10.0, 110.0));
        assert_eq!(
            b.x(&l, "clock"),
            (1090.0, 60.0),
            "inner start of the right segment"
        );
        assert_eq!(b.x(&l, "battery"), (1740.0, 50.0));
        b.spec.split = Some(Split {
            center: NotchCenter::Left,
            ..split
        });
        let l = b.run((1800.0, 38.0));
        assert_eq!(
            b.x(&l, "clock"),
            (710.0 - 60.0, 60.0),
            "inner end of the left segment"
        );
        b.spec.split = Some(Split {
            center: NotchCenter::Hide,
            ..split
        });
        let l = b.run((1800.0, 38.0));
        assert!(l.center_hidden);
        assert_eq!(l.rect(b.modules["clock"]), None);
    }

    #[test]
    fn notch_overflow_hides_lowest_priority_innermost() {
        let mut b = bar(
            CSS,
            &[("a", 200.0), ("b", 200.0), ("c", 200.0), ("d", 200.0)],
            &[],
            &[],
        );
        b.spec.center = None;
        b.spec.split = Some(Split {
            gap: (790.0, 1010.0),
            margin: 80.0,
            max_segment: Some(600.0),
            center: NotchCenter::Right,
        });
        // Segment is 600 wide: 10 + 210 + 214 = 434 fits two modules, a third would need 648.
        let l = b.run((1800.0, 38.0));
        assert_eq!(l.overflowed, vec![b.modules["d"], b.modules["c"]]);
        // With priorities, the low-priority outer module goes first.
        b.props[b.modules["a"]].priority = -1;
        b.props[b.modules["d"]].priority = 5;
        let l = b.run((1800.0, 38.0));
        assert_eq!(l.overflowed, vec![b.modules["a"], b.modules["c"]]);
        assert!(l.rect(b.modules["d"]).is_some());
    }

    #[test]
    fn notch_overflow_drops_widgets_before_modules() {
        let mut b = bar(CSS, &[], &[], &[("a", 200.0), ("b", 200.0), ("c", 0.0)]);
        b.spec.center = None;
        b.spec.split = Some(Split {
            gap: (790.0, 1010.0),
            margin: 80.0,
            max_segment: Some(600.0),
            center: NotchCenter::Right,
        });
        // Three 80 pt icons inside "c" (the tray), the last one kept (the chooser).
        let c = b.modules["c"];
        let icons: Vec<NodeId> = (0..3).map(|_| b.tree.append(c, "image")).collect();
        for (k, &n) in icons.iter().enumerate() {
            b.props[n].kind = NodeKind::Leaf;
            b.props[n].droppable = k < 2;
            b.widths.insert(n, 80.0);
        }
        let styler = Styler::new(Stylesheet::parse(CSS, None), ColorScheme::Dark);
        styler.restyle(&mut b.tree, &mut b.styles);
        let l = b.run((1800.0, 38.0));
        // Icons go first (innermost: leftmost on the right side), and no module is hidden.
        assert!(!l.overflowed.contains(&b.modules["a"]));
        assert!(!l.overflowed.contains(&c));
        assert_eq!(l.overflowed.first(), Some(&icons[0]));
        assert!(l.rect(icons[2]).is_some(), "the kept widget stays");
    }

    #[test]
    fn vertical_bar_and_rotation() {
        let mut b = bar(CSS, &[("workspaces", 100.0)], &[], &[("clock", 40.0)]);
        b.spec.vertical = true;
        for n in [
            b.spec.main,
            b.spec.left,
            b.spec.center.unwrap(),
            b.spec.right,
        ] {
            b.props[n].kind = NodeKind::Box {
                vertical: true,
                spacing: 0.0,
            };
        }
        let clock_label = b.tree.children(b.modules["clock"])[0];
        b.props[clock_label].rotate = 90;
        let l = b.run((60.0, 800.0));
        let ws = l.rect(b.modules["workspaces"]).unwrap();
        assert_eq!(
            (ws.y, ws.h),
            (0.0, 16.0),
            "left section at the top; vertical margins are 0"
        );
        let clock = l.rect(b.modules["clock"]).unwrap();
        // Rotated: 16 wide (+10 padding), 40 tall, at the bottom.
        assert_eq!((clock.h, clock.max_y()), (40.0, 800.0));
        assert_eq!(
            clock.w,
            60.0 - 20.0,
            "fills the bar width minus the section's side margins"
        );
    }

    #[test]
    fn relayout_fast_path() {
        let b = bar(CSS, &[("workspaces", 100.0)], &[], &[]);
        let l = b.run((1000.0, 30.0));
        let label = b.tree.children(b.modules["workspaces"])[0];
        assert!(!l.needs_relayout(label, (100.0, 16.0)));
        assert!(l.needs_relayout(label, (101.0, 16.0)));
    }
}
