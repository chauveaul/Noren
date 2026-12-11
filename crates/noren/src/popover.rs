//! Module menus drawn with the user's CSS (NORE-252), for styles written for waybar's GTK
//! menus. When the style sheet has `menu` or `menuitem` rules, a module's `menu-file` opens
//! here instead of as a native NSMenu; otherwise the native menu stays (it comes with
//! VoiceOver and the system look).
//!
//! The nodes are GTK's: `window.popup > menu > menuitem > label` (plus `arrow.right` on items
//! with a submenu) and `menu > separator`, so `menuitem:hover` and friends apply. Each level
//! is its own panel at the popup menu window level; the first takes the keyboard without
//! activating noren: ↑/↓ move, → opens a submenu, ←/Esc close one, Return picks. A click
//! anywhere else closes everything, as with GTK.

use std::cell::RefCell;
use std::collections::HashMap;

use noren_config::menu::MenuItem;
use noren_core::geometry::Rect;
use noren_core::layout::{BarLayout, Measure};
use noren_core::menu::{self as model, Nav, Row};
use noren_css::{state, ComputedStyle, NodeId, StyleTree};
use noren_macos::clicks::{on_click_elsewhere, ClickMonitor};
use noren_macos::panel::{BarWindow, MenuKey, PointerEvent};
use noren_render::{Label, Measurer, Renderer};
use serde_json::Value;

use crate::bars::{with_app, App};

/// `NSPopUpMenuWindowLevel`: above the bar and its tooltips.
const LEVEL: isize = 101;
/// The submenu indicator drawn in `arrow` (GTK draws the `pan-end-symbolic` icon).
const ARROW: &str = "›";

struct RowNodes {
    item: NodeId,
    label: Option<NodeId>,
    arrow: Option<NodeId>,
}

struct Level {
    items: Vec<MenuItem>,
    window: BarWindow,
    renderer: Renderer,
    tree: StyleTree,
    root: NodeId,
    menu: NodeId,
    rows: Vec<RowNodes>,
    nav: Nav,
    /// Global frame, top-left origin.
    frame: Rect,
    /// Each row's border box in the panel.
    row_rects: Vec<Rect>,
    /// The row whose submenu is the next level.
    opened: Option<usize>,
}

struct Open {
    levels: Vec<Level>,
    actions: Value,
    rt: tokio::runtime::Handle,
    display: Rect,
    scale: f64,
    _clicks: ClickMonitor,
}

thread_local! {
    static OPEN: RefCell<Option<Open>> = const { RefCell::new(None) };
}

/// Whether the style sheet asks for GTK-styled menus.
pub fn wanted(app: &App) -> bool {
    app.user_sheet().mentions_element(&["menu", "menuitem"])
}

/// Opens `items` at the pointer on `display`. Picking an item runs its `actions` entry.
pub fn open(
    app: &mut App,
    items: Vec<MenuItem>,
    actions: Value,
    display: Rect,
    scale: f64,
    rt: tokio::runtime::Handle,
) {
    close();
    let mtm = app.mtm();
    let primary_h = noren_macos::display::primary_height(mtm);
    let pointer = noren_macos::input::pointer(mtm, primary_h);
    let mut level = build(app, items, scale, 0);
    let size = (level.frame.w, level.frame.h);
    level.frame = model::place_at(pointer, size, display);
    level.window.set_frame(level.frame, primary_h);
    level.window.show();
    level.window.take_keys(Box::new(|k| {
        with_app(|app| key(app, k));
    }));
    let clicks = on_click_elsewhere(mtm, is_menu_window, || {
        tracing::debug!("click outside the menu");
        close();
    });
    OPEN.with(|o| {
        *o.borrow_mut() = Some(Open {
            levels: vec![level],
            actions,
            rt,
            display,
            scale,
            _clicks: clicks,
        })
    });
}

/// Closes every level.
pub fn close() {
    tracing::debug!("menu closed");
    // Take it out first: dropping the windows must not happen while OPEN is borrowed.
    let open = OPEN.with(|o| o.borrow_mut().take());
    drop(open);
}

fn is_menu_window(number: isize) -> bool {
    OPEN.with(|o| {
        o.try_borrow().is_ok_and(|o| {
            o.as_ref()
                .is_some_and(|o| o.levels.iter().any(|l| l.window.window_number() == number))
        })
    })
}

/// A level's panel, style tree and layout. `index` is its depth, for the pointer handler.
fn build(app: &mut App, items: Vec<MenuItem>, scale: f64, index: usize) -> Level {
    let mtm = app.mtm();
    let mut tree = StyleTree::new();
    let root = tree.add_root("window");
    tree.set_classes(root, &["popup"]);
    let menu = tree.append(root, "menu");
    let mut rows = vec![];
    let mut nav_rows = vec![];
    for it in &items {
        match it {
            MenuItem::Separator => {
                rows.push(RowNodes {
                    item: tree.append(menu, "separator"),
                    label: None,
                    arrow: None,
                });
                nav_rows.push(Row::Separator);
            }
            MenuItem::Item {
                label, children, ..
            } => {
                let item = tree.append(menu, "menuitem");
                let l = tree.append(item, "label");
                let arrow = (!children.is_empty()).then(|| {
                    let a = tree.append(item, "arrow");
                    tree.add_class(a, "right");
                    a
                });
                rows.push(RowNodes {
                    item,
                    label: Some(l),
                    arrow,
                });
                nav_rows.push(Row::Item {
                    label: label.clone(),
                    submenu: !children.is_empty(),
                });
            }
        }
    }
    let primary_h = noren_macos::display::primary_height(mtm);
    let window = BarWindow::new(mtm, Rect::new(0.0, 0.0, 1.0, 1.0), primary_h, LEVEL);
    window.set_pointer_handler(Some(Box::new(move |e| {
        with_app(|app| pointer(app, index, e));
    })));
    let renderer = Renderer::new(window.root_layer(), scale);
    let mut level = Level {
        items,
        window,
        renderer,
        tree,
        root,
        menu,
        rows,
        nav: Nav::new(nav_rows),
        frame: Rect::new(0.0, 0.0, 1.0, 1.0),
        row_rects: vec![],
        opened: None,
    };
    draw(app, &mut level, scale);
    level
}

/// Restyles (after a hover change), lays out and renders a level; keeps its position.
fn draw(app: &mut App, lvl: &mut Level, scale: f64) {
    for (i, r) in lvl.rows.iter().enumerate() {
        let hot = lvl.nav.hover == Some(i) || lvl.opened == Some(i);
        lvl.tree.set_state(r.item, state::HOVER, hot);
    }
    let mut labels: HashMap<NodeId, Label> = HashMap::new();
    for (r, it) in lvl.rows.iter().zip(&lvl.items) {
        if let (Some(l), MenuItem::Item { label, .. }) = (r.label, it) {
            labels.insert(
                l,
                Label {
                    text: label.clone(),
                    ..Default::default()
                },
            );
        }
        if let Some(a) = r.arrow {
            labels.insert(
                a,
                Label {
                    text: ARROW.into(),
                    ..Default::default()
                },
            );
        }
    }
    let mut styles: Vec<Option<ComputedStyle>> = vec![];
    let mtm = app.mtm();
    app.with_styler(|styler, text| {
        styler.restyle(&mut lvl.tree, &mut styles);
        let st = |n: NodeId| styles.get(n).cloned().flatten().unwrap_or_default();
        let mut m = Measurer {
            engine: text,
            labels: &labels,
        };
        // Outer size (margin box) of each row, and the leaf sizes inside it.
        let mut sizes = vec![];
        let mut leaves = vec![];
        for r in &lvl.rows {
            let is = st(r.item);
            let (lw, lh) = match r.label {
                Some(l) => {
                    let ls = st(l);
                    let (w, h) = m.measure(l, &ls);
                    (w + outer_w(&ls), h + outer_h(&ls))
                }
                None => (0.0, 0.0),
            };
            let (aw, ah) = match r.arrow {
                Some(a) => {
                    let s = st(a);
                    let (w, h) = m.measure(a, &s);
                    (
                        w.max(s.min_width) + outer_w(&s),
                        h.max(s.min_height) + outer_h(&s),
                    )
                }
                None => (0.0, 0.0),
            };
            let content = ((lw + aw).max(is.min_width), lh.max(ah).max(is.min_height));
            let border_box = (content.0 + chrome_w(&is), content.1 + chrome_h(&is));
            sizes.push((
                (border_box.0 + is.margin.horizontal()) as f64,
                (border_box.1 + is.margin.vertical()) as f64,
            ));
            leaves.push(((lw, lh), (aw, ah)));
        }
        let (rs, ms) = (st(lvl.root), st(lvl.menu));
        let (content_w, content_h, extents) = model::stack(&sizes);
        let menu_w = content_w + (chrome_w(&ms)) as f64;
        let menu_h = content_h + (chrome_h(&ms)) as f64;
        let w = (menu_w + (ms.margin.horizontal() + chrome_w(&rs)) as f64).ceil();
        let h = (menu_h + (ms.margin.vertical() + chrome_h(&rs)) as f64).ceil();

        let mut rects = vec![None; lvl.tree.len()];
        let r_root = Rect::new(0.0, 0.0, w, h);
        let r_menu = inset(r_root, &rs, &ms);
        rects[lvl.root] = Some(r_root);
        rects[lvl.menu] = Some(r_menu);
        let cx = r_menu.x + (ms.padding.left + ms.border_width.left) as f64;
        let cy = r_menu.y + (ms.padding.top + ms.border_width.top) as f64;
        let mut row_rects = vec![];
        let mut nav_extents = vec![];
        for ((r, &(y, oh)), &((lw, _), (aw, ah))) in lvl.rows.iter().zip(&extents).zip(&leaves) {
            let is = st(r.item);
            let item = Rect::new(
                cx + is.margin.left as f64,
                cy + y + is.margin.top as f64,
                content_w - is.margin.horizontal() as f64,
                oh - is.margin.vertical() as f64,
            );
            rects[r.item] = Some(item);
            row_rects.push(item);
            // Hit-testing uses the whole row, margins included, in panel coordinates.
            nav_extents.push((cy + y, oh));
            let inner = Rect::new(
                item.x + (is.padding.left + is.border_width.left) as f64,
                item.y + (is.padding.top + is.border_width.top) as f64,
                (item.w - chrome_w(&is) as f64).max(0.0),
                (item.h - chrome_h(&is) as f64).max(0.0),
            );
            if let Some(l) = r.label {
                let ls = st(l);
                let lr = Rect::new(
                    inner.x + ls.margin.left as f64,
                    inner.y + ls.margin.top as f64,
                    (lw - ls.margin.horizontal()) as f64,
                    (inner.h - ls.margin.vertical() as f64).max(0.0),
                );
                rects[l] = Some(lr);
            }
            if let Some(a) = r.arrow {
                let s = st(a);
                let bw = (aw - s.margin.horizontal()) as f64;
                let bh = (ah - s.margin.vertical()) as f64;
                rects[a] = Some(Rect::new(
                    inner.x + inner.w - s.margin.right as f64 - bw,
                    inner.y + (inner.h - bh) / 2.0,
                    bw,
                    bh,
                ));
            }
        }
        lvl.nav.extents = nav_extents;
        lvl.row_rects = row_rects;
        lvl.frame.w = w;
        lvl.frame.h = h;
        let layout = BarLayout {
            rects,
            ..Default::default()
        };
        let primary_h = noren_macos::display::primary_height(mtm);
        lvl.window.set_frame(lvl.frame, primary_h);
        lvl.renderer.set_scale(scale);
        lvl.renderer
            .render(&lvl.tree, &styles, &layout, &labels, text);
    });
}

fn chrome_w(s: &ComputedStyle) -> f32 {
    s.padding.horizontal() + s.border_width.horizontal()
}

fn chrome_h(s: &ComputedStyle) -> f32 {
    s.padding.vertical() + s.border_width.vertical()
}

fn outer_w(s: &ComputedStyle) -> f32 {
    chrome_w(s) + s.margin.horizontal()
}

fn outer_h(s: &ComputedStyle) -> f32 {
    chrome_h(s) + s.margin.vertical()
}

/// A child's border box inside its parent's: inset by the parent's padding and border and the
/// child's margin.
fn inset(r: Rect, parent: &ComputedStyle, own: &ComputedStyle) -> Rect {
    let l = (parent.padding.left + parent.border_width.left + own.margin.left) as f64;
    let t = (parent.padding.top + parent.border_width.top + own.margin.top) as f64;
    let rr = (parent.padding.right + parent.border_width.right + own.margin.right) as f64;
    let b = (parent.padding.bottom + parent.border_width.bottom + own.margin.bottom) as f64;
    Rect::new(
        r.x + l,
        r.y + t,
        (r.w - l - rr).max(0.0),
        (r.h - t - b).max(0.0),
    )
}

/// Runs `f` on the open menu, if any, then redraws the levels it marked.
fn with_open(app: &mut App, f: impl FnOnce(&mut App, &mut Open) -> Vec<usize>) {
    let Some(mut open) = OPEN.with(|o| o.borrow_mut().take()) else {
        return;
    };
    let redraw = f(app, &mut open);
    let scale = open.scale;
    for i in redraw {
        if let Some(l) = open.levels.get_mut(i) {
            draw(app, l, scale);
        }
    }
    OPEN.with(|o| {
        // Something may have closed it meanwhile: then it stays closed.
        let mut slot = o.borrow_mut();
        if slot.is_none() {
            *slot = Some(open);
        }
    });
}

fn pointer(app: &mut App, index: usize, e: PointerEvent) {
    match e {
        PointerEvent::Moved { y, .. } => with_open(app, |app, open| {
            let Some(lvl) = open.levels.get_mut(index) else {
                return vec![];
            };
            let row = lvl.nav.row_at(y);
            if row == lvl.nav.hover && (row.is_none() || lvl.opened == row) {
                return vec![];
            }
            lvl.nav.hover = row;
            let submenu = lvl.nav.hover_opens_submenu();
            match row {
                Some(r) if submenu && lvl.opened != Some(r) => open_submenu(app, open, index, r),
                _ if !submenu => {
                    close_above(open, index);
                    vec![index]
                }
                _ => vec![index],
            }
        }),
        PointerEvent::Exited => with_open(app, |_, open| {
            let Some(lvl) = open.levels.get_mut(index) else {
                return vec![];
            };
            // Leaving towards an open submenu keeps its row lit.
            if lvl.opened.is_none() && lvl.nav.hover.is_some() {
                lvl.nav.hover = None;
                return vec![index];
            }
            vec![]
        }),
        // GTK activates on release, so a press-drag-release from the bar picks too.
        PointerEvent::Up { y, button: 0, .. } => with_open(app, |app, open| {
            let row = open.levels.get(index).and_then(|l| l.nav.row_at(y));
            match row {
                Some(r) => activate(app, open, index, r),
                None => vec![],
            }
        }),
        _ => {}
    }
}

fn key(app: &mut App, k: MenuKey) {
    tracing::debug!(?k, "menu key");
    with_open(app, |app, open| {
        let d = open.levels.len() - 1;
        let lvl = &mut open.levels[d];
        match k {
            MenuKey::Up | MenuKey::Down => {
                lvl.nav.step(k == MenuKey::Down);
                vec![d]
            }
            MenuKey::Right if lvl.nav.hover_opens_submenu() => {
                let r = lvl.nav.hover.expect("hover_opens_submenu checks it");
                let mut redraw = open_submenu(app, open, d, r);
                if let Some(sub) = open.levels.get_mut(d + 1) {
                    sub.nav.step(true);
                    redraw.push(d + 1);
                }
                redraw
            }
            MenuKey::Left | MenuKey::Escape if d > 0 => {
                close_above(open, d - 1);
                vec![d - 1]
            }
            MenuKey::Escape => {
                noren_macos::on_main(|_| close());
                vec![]
            }
            MenuKey::Activate => match lvl.nav.hover {
                Some(r) => activate(app, open, d, r),
                None => vec![],
            },
            _ => vec![],
        }
    });
}

/// Drops the levels deeper than `index`.
fn close_above(open: &mut Open, index: usize) {
    open.levels.truncate(index + 1);
    if let Some(l) = open.levels.get_mut(index) {
        l.opened = None;
    }
}

/// Opens row `row`'s submenu of level `index` beside it. Returns the levels to redraw.
fn open_submenu(app: &mut App, open: &mut Open, index: usize, row: usize) -> Vec<usize> {
    close_above(open, index);
    let (children, anchor) = {
        let lvl = &open.levels[index];
        let Some(MenuItem::Item { children, .. }) = lvl.items.get(row) else {
            return vec![];
        };
        let r = lvl.row_rects[row];
        (
            children.clone(),
            Rect::new(lvl.frame.x + r.x, lvl.frame.y + r.y, r.w, r.h),
        )
    };
    let mut sub = build(app, children, open.scale, index + 1);
    sub.frame = model::place_beside(anchor, (sub.frame.w, sub.frame.h), open.display);
    let primary_h = noren_macos::display::primary_height(app.mtm());
    sub.window.set_frame(sub.frame, primary_h);
    sub.window.show();
    open.levels.push(sub);
    open.levels[index].opened = Some(row);
    vec![index]
}

/// Picks row `row` of level `index`: a submenu opens; an item runs its action and closes all.
fn activate(app: &mut App, open: &mut Open, index: usize, row: usize) -> Vec<usize> {
    match open.levels[index].items.get(row) {
        Some(MenuItem::Item { children, .. }) if !children.is_empty() => {
            if open.levels[index].opened == Some(row) {
                return vec![];
            }
            let mut redraw = open_submenu(app, open, index, row);
            if let Some(sub) = open.levels.get_mut(index + 1) {
                sub.nav.step(true);
                redraw.push(index + 1);
            }
            redraw
        }
        Some(MenuItem::Item { id, .. }) => {
            match open.actions.get(id).and_then(Value::as_str) {
                Some(cmd) => {
                    let _g = open.rt.enter();
                    noren_modules::exec::spawn_detached(cmd, &[]);
                }
                None => tracing::debug!("menu item {id:?} has no menu-actions entry"),
            }
            // Closing drops the panel whose handler is running: do it after.
            noren_macos::on_main(|_| close());
            vec![]
        }
        _ => vec![],
    }
}
