//! Module tooltips (NORE-244): a click-through panel with its own CSS tree, `tooltip` >
//! `box` > `label`, as GTK builds it, so `tooltip { … }` and `tooltip label { … }` rules apply.
//!
//! - **Delays** (NORE-247): shown after 500 ms of hover (GTK's hover timeout); while another
//!   tooltip was open in the last half second ("browse mode") after 60 ms.
//! - **Position** (NORE-246): centered under the module on a top bar, over it on a bottom bar,
//!   kept inside the display.
//! - **Live updates** (NORE-248): an open tooltip follows its module's output and closes when
//!   the module drops its tooltip.
//! - **Toggles** (NORE-249): `tooltip: false` on a module (no tooltip content), and clicks
//!   close it like GTK.
//! - Multi-line text comes from the label renderer (NORE-179).

use std::cell::RefCell;
use std::collections::HashMap;
use std::time::{Duration, Instant};

use noren_core::geometry::Rect;
use noren_core::layout::BarLayout;
use noren_css::{ComputedStyle, NodeId, StyleTree};

/// GTK's tooltip nodes, `tooltip.background > box > label`: the tree and its three nodes.
pub fn style_tree() -> (StyleTree, [NodeId; 3]) {
    let mut tree = StyleTree::new();
    let root = tree.add_root("tooltip");
    tree.set_classes(root, &["background"]);
    let b = tree.append(root, "box");
    let l = tree.append(b, "label");
    (tree, [root, b, l])
}
use noren_macos::panel::BarWindow;
use noren_modules::runtime::TooltipContent;
use noren_render::{Label, Measurer, Renderer};

use crate::bars::{with_app, App};

const HOVER_DELAY: Duration = Duration::from_millis(500);
const BROWSE_DELAY: Duration = Duration::from_millis(60);
const BROWSE_WINDOW: Duration = Duration::from_millis(500);
/// Gap between the module and the tooltip.
const GAP: f64 = 4.0;
/// The widest a tooltip gets before lines ellipsize, in points.
const MAX_WIDTH: f64 = 800.0;

#[derive(Default)]
struct State {
    /// (bar, module node) under the pointer.
    target: Option<(usize, NodeId)>,
    /// Bumped on every target change; a pending show for an old generation does nothing.
    generation: u64,
    shown: Option<Shown>,
    last_hidden: Option<Instant>,
}

struct Shown {
    target: (usize, NodeId),
    content: TooltipContent,
    window: BarWindow,
    renderer: Renderer,
    tree: StyleTree,
    nodes: [NodeId; 3],
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

/// The pointer moved over bar `bar`: track the hovered module and schedule a show.
pub fn pointer_moved(app: &mut App, bar: usize) {
    let target = app.hovered_module(bar).map(|n| (bar, n));
    let schedule = STATE.with(|s| {
        let mut s = s.borrow_mut();
        if s.target == target {
            return None;
        }
        s.target = target;
        s.generation += 1;
        if let Some(shown) = s.shown.take() {
            shown.window.hide();
            s.last_hidden = Some(Instant::now());
        }
        let browsing = s.last_hidden.is_some_and(|t| t.elapsed() < BROWSE_WINDOW);
        target.map(|_| {
            (
                s.generation,
                if browsing { BROWSE_DELAY } else { HOVER_DELAY },
            )
        })
    });
    if let Some((generation, delay)) = schedule {
        std::thread::spawn(move || {
            std::thread::sleep(delay);
            noren_macos::on_main(move |_| {
                with_app(|app| show_if_current(app, generation));
            });
        });
    }
}

fn show_if_current(app: &mut App, generation: u64) {
    let target = STATE.with(|s| {
        let s = s.borrow();
        (s.generation == generation).then_some(s.target).flatten()
    });
    if let Some(t) = target {
        show(app, t);
    }
}

/// Closes the tooltip (a click, the bar going away).
pub fn hide(_app: &mut App) {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.generation += 1;
        if let Some(shown) = s.shown.take() {
            shown.window.hide();
            s.last_hidden = Some(Instant::now());
        }
    });
}

/// Module output changed: update the open tooltip's text, or close it.
pub fn refresh(app: &mut App) {
    let target = STATE.with(|s| {
        s.borrow()
            .shown
            .as_ref()
            .map(|x| (x.target, x.content.clone()))
    });
    let Some((t, old)) = target else { return };
    match app.tooltip_at(t.0, t.1) {
        Some(c) if c == old => {}
        Some(_) => show(app, t),
        None => hide(app),
    }
}

fn show(app: &mut App, target: (usize, NodeId)) {
    let Some(content) = app.tooltip_at(target.0, target.1) else {
        hide(app);
        return;
    };
    let Some((module, bar_frame, display, scale)) = app.node_frame(target.0, target.1) else {
        return;
    };
    let mtm = app.mtm();
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        let shown = s.shown.take();
        let mut shown = match shown {
            Some(x) => x,
            None => {
                let (tree, [root, b, l]) = style_tree();
                let primary_h = noren_macos::display::primary_height(mtm);
                let window = BarWindow::new(
                    mtm,
                    Rect {
                        x: 0.0,
                        y: 0.0,
                        w: 1.0,
                        h: 1.0,
                    },
                    primary_h,
                    26,
                );
                window.set_click_through(true);
                let renderer = Renderer::new(window.root_layer(), scale);
                Shown {
                    target,
                    content: content.clone(),
                    window,
                    renderer,
                    tree,
                    nodes: [root, b, l],
                }
            }
        };
        shown.target = target;
        shown.content = content.clone();
        let [root, bx, label] = shown.nodes;
        let mut styles: Vec<Option<ComputedStyle>> = vec![];
        app.with_styler(|styler, text| {
            styler.restyle(&mut shown.tree, &mut styles);
            let mut labels = HashMap::new();
            labels.insert(
                label,
                Label {
                    text: content.text.clone(),
                    markup: content.markup,
                    min_length: None,
                    max_length: None,
                    align: None,
                    rotate: 0,
                    ..Default::default()
                },
            );
            let st = |n: NodeId| styles.get(n).cloned().flatten().unwrap_or_default();
            let (rs, bs, ls) = (st(root), st(bx), st(label));
            let mut m = Measurer {
                engine: text,
                labels: &labels,
            };
            let (tw, th) = noren_core::layout::Measure::measure(&mut m, label, &ls);
            let chrome = |c: &ComputedStyle| {
                (
                    (c.padding.horizontal() + c.border_width.horizontal() + c.margin.horizontal())
                        as f64,
                    (c.padding.vertical() + c.border_width.vertical() + c.margin.vertical()) as f64,
                )
            };
            let ((rw, rh), (bw, bh), (lw, lh)) = (chrome(&rs), chrome(&bs), chrome(&ls));
            let w = (tw as f64 + rw + bw + lw).min(MAX_WIDTH).ceil();
            let h = (th as f64 + rh + bh + lh).ceil();
            // Border boxes, each inset by its parent's padding and border and its own margin.
            let inset = |r: Rect, parent: &ComputedStyle, own: &ComputedStyle| {
                let l = (parent.padding.left + parent.border_width.left + own.margin.left) as f64;
                let t = (parent.padding.top + parent.border_width.top + own.margin.top) as f64;
                let rr =
                    (parent.padding.right + parent.border_width.right + own.margin.right) as f64;
                let bb =
                    (parent.padding.bottom + parent.border_width.bottom + own.margin.bottom) as f64;
                Rect {
                    x: r.x + l,
                    y: r.y + t,
                    w: (r.w - l - rr).max(0.0),
                    h: (r.h - t - bb).max(0.0),
                }
            };
            let r_root = Rect {
                x: 0.0,
                y: 0.0,
                w,
                h,
            };
            let r_box = inset(r_root, &rs, &bs);
            let r_label = inset(r_box, &bs, &ls);
            let mut rects = vec![None; shown.tree.len()];
            rects[root] = Some(r_root);
            rects[bx] = Some(r_box);
            rects[label] = Some(r_label);
            let layout = BarLayout {
                rects,
                ..Default::default()
            };

            // Under the module on a top bar, over it on a bottom bar, inside the display.
            let mx = bar_frame.x + module.x + module.w / 2.0;
            let below = bar_frame.y + bar_frame.h / 2.0 < display.y + display.h / 2.0;
            let y = if below {
                bar_frame.y + module.y + module.h + GAP
            } else {
                bar_frame.y + module.y - h - GAP
            };
            let x = (mx - w / 2.0).clamp(display.x, (display.x + display.w - w).max(display.x));
            let primary_h = noren_macos::display::primary_height(mtm);
            shown.window.set_frame(Rect { x, y, w, h }, primary_h);
            shown.renderer.set_scale(scale);
            shown
                .renderer
                .render(&shown.tree, &styles, &layout, &labels, text);
        });
        shown.window.show();
        s.shown = Some(shown);
    });
}
