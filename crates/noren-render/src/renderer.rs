//! The styled, laid-out node tree → a CALayer tree (NORE-165..174).
//!
//! Every node keeps the same layers across frames (NORE-166): a base layer, nested like the
//! node tree, carries opacity; a `deco` container at the bottom of the base layer holds the
//! box's paint (outer shadows, background, gradients and images, inset shadows, border,
//! outline), rebuilt only when those properties change; labels get a `text` layer on top. A
//! render pass otherwise only changes properties, inside a transaction with implicit animations
//! off (NORE-173).

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use noren_core::geometry::Rect;
use noren_core::layout::BarLayout;
use noren_css::computed::{ComputedImage, ComputedStyle};
use noren_css::properties::{BgSize, BorderStyle, BoxArea};
use noren_css::{NodeId, Rgba, StyleTree};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_core_foundation::{CFRetained, CGAffineTransform, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{CGColor, CGImage, CGMutablePath};
use objc2_foundation::{NSArray, NSNumber};
use objc2_quartz_core::{
    kCACornerCurveContinuous, kCAFillRuleEvenOdd, kCAGradientLayerAxial, kCAGradientLayerRadial,
    kCAGravityCenter, kCAGravityResize, kCAGravityResizeAspect, kCAGravityResizeAspectFill,
    kCALineCapRound, CACornerMask, CAGradientLayer, CALayer, CAShapeLayer, CATransaction,
};

use crate::paint::{self, Insets, PathOp, Radii};
use crate::text::{Label, TextEngine};

struct NodeLayers {
    /// The node's parent when the layer was attached: node ids are reused, so a node that
    /// comes back under another parent gets its layer moved.
    parent: Option<NodeId>,
    base: Retained<CALayer>,
    deco: Retained<CALayer>,
    text: Option<Retained<CALayer>>,
    debug: Option<Retained<CALayer>>,
    /// What `deco` currently shows, to skip rebuilding it.
    deco_key: Option<String>,
}

/// Renders one bar into a root layer.
pub struct Renderer {
    root: Retained<CALayer>,
    nodes: HashMap<NodeId, NodeLayers>,
    images: crate::images::Images,
    scale: f64,
    debug_layout: bool,
    /// Base directory for relative `url()`s: the stylesheet's folder.
    pub style_dir: Option<PathBuf>,
}

fn cg(c: Rgba) -> CFRetained<CGColor> {
    CGColor::new_srgb(c.r as f64, c.g as f64, c.b as f64, c.a as f64)
}

fn cg_rect(x: f64, y: f64, w: f64, h: f64) -> CGRect {
    CGRect::new(CGPoint::new(x, y), CGSize::new(w.max(0.0), h.max(0.0)))
}

fn as_obj<T>(cf: &CFRetained<T>) -> &AnyObject
where
    T: objc2_core_foundation::Type,
{
    // SAFETY: CoreFoundation objects are Objective-C objects (toll-free bridging for `id`).
    unsafe { &*(CFRetained::as_ptr(cf).as_ptr() as *const AnyObject) }
}

impl Renderer {
    pub fn new(root: Retained<CALayer>, scale: f64) -> Renderer {
        let debug_layout =
            std::env::var("NOREN_DEBUG").is_ok_and(|v| v.split(',').any(|p| p.trim() == "layout"));
        Renderer {
            root,
            nodes: HashMap::new(),
            images: crate::images::Images::default(),
            scale,
            debug_layout,
            style_dir: None,
        }
    }

    /// Backing scale changed (moved to another display).
    /// Turns the layout outlines on or off (also `NOREN_DEBUG=layout` at start).
    pub fn set_debug_layout(&mut self, on: bool) {
        self.debug_layout = on;
        if !on {
            for layers in self.nodes.values_mut() {
                if let Some(d) = layers.debug.take() {
                    d.removeFromSuperlayer();
                }
            }
        }
    }

    /// The bar as premultiplied RGBA pixels (width, height, rows top to bottom), drawn
    /// offscreen from the layer tree: golden-image tests and `noren msg screenshot`
    /// (NORE-472). No Screen Recording permission needed. `renderInContext` skips a few
    /// effects (background blur), which the goldens accept.
    pub fn snapshot(&self) -> Option<(usize, usize, Vec<u8>)> {
        use objc2_core_graphics::{
            CGBitmapContextCreate, CGColorSpace, CGContext, CGImageAlphaInfo,
        };
        let b = self.root.bounds();
        let (w, h) = (
            (b.size.width * self.scale).round() as usize,
            (b.size.height * self.scale).round() as usize,
        );
        if w == 0 || h == 0 {
            return None;
        }
        let mut data = vec![0u8; w * h * 4];
        let cs = CGColorSpace::new_device_rgb()?;
        // SAFETY: `data` is a w×h premultiplied RGBA buffer that outlives the context, which
        // is dropped at the end of this function.
        let ctx = unsafe {
            CGBitmapContextCreate(
                data.as_mut_ptr().cast(),
                w,
                h,
                8,
                w * 4,
                Some(&cs),
                CGImageAlphaInfo::PremultipliedLast.0,
            )
        }?;
        // Bitmap rows run top to bottom in memory while CG's origin is at the bottom left:
        // flip, so row 0 is the bar's top edge.
        CGContext::translate_ctm(Some(&ctx), 0.0, h as f64);
        CGContext::scale_ctm(Some(&ctx), self.scale, -self.scale);
        self.root.renderInContext(&ctx);
        drop(ctx);
        Some((w, h, data))
    }

    pub fn set_scale(&mut self, scale: f64) {
        if scale != self.scale {
            self.scale = scale;
            self.nodes.values_mut().for_each(|n| n.deco_key = None);
        }
    }

    /// Bring the layer tree in line with the tree, styles and layout.
    pub fn render(
        &mut self,
        tree: &StyleTree,
        styles: &[Option<ComputedStyle>],
        layout: &BarLayout,
        labels: &HashMap<NodeId, Label>,
        text: &mut TextEngine,
    ) {
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        let order = tree.preorder();
        let live: HashSet<NodeId> = order.iter().copied().collect();
        // Drop the layers of removed nodes.
        let dead: Vec<NodeId> = self
            .nodes
            .keys()
            .copied()
            .filter(|n| !live.contains(n))
            .collect();
        for n in dead {
            if let Some(l) = self.nodes.remove(&n) {
                l.base.removeFromSuperlayer();
            }
        }
        for node in order {
            let (Some(rect), Some(Some(style))) = (layout.rect(node), styles.get(node)) else {
                if let Some(l) = self.nodes.get(&node) {
                    l.base.setHidden(true);
                }
                continue;
            };
            let parent = tree.parent(node);
            let parent_rect = parent
                .and_then(|p| layout.rect(p))
                .unwrap_or(Rect::new(0.0, 0.0, 0.0, 0.0));
            let parent_layer = parent
                .and_then(|p| self.nodes.get(&p))
                .map(|l| l.base.clone())
                .unwrap_or_else(|| self.root.clone());
            let layers = self.nodes.entry(node).or_insert_with(|| {
                let base = CALayer::new();
                let deco = CALayer::new();
                base.addSublayer(&deco);
                parent_layer.addSublayer(&base);
                NodeLayers {
                    parent,
                    base,
                    deco,
                    text: None,
                    debug: None,
                    deco_key: None,
                }
            });
            if layers.parent != parent {
                layers.base.removeFromSuperlayer();
                parent_layer.addSublayer(&layers.base);
                layers.parent = parent;
            }
            let (w, h) = (rect.w, rect.h);
            layers.base.setHidden(false);
            layers.base.setMasksToBounds(layout.clips.contains(&node));
            layers.base.setFrame(cg_rect(
                rect.x - parent_rect.x,
                rect.y - parent_rect.y,
                w,
                h,
            ));
            layers.deco.setFrame(cg_rect(0.0, 0.0, w, h));
            let scale = self.scale;
            layers.base.setOpacity(style.opacity);
            let radii = paint::corner_radii(&style.border_radius, w, h, style.font_size);

            // Decorations change rarely: rebuild them only when their inputs change.
            let deco_key = format!(
                "{w}x{h}@{scale}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}",
                style.background_color,
                style.background_image,
                style.background_size,
                style.background_clip,
                style.box_shadow,
                style.border_width,
                style.border_style,
                style.border_color,
                radii,
                style.continuous_corners,
                style.outline_width,
                style.outline_style,
                style.outline_color,
                style.outline_offset,
                style.padding,
            );
            if layers.deco_key.as_deref() != Some(&deco_key) {
                let images = &mut self.images;
                let dir = self.style_dir.clone();
                build_deco(&layers.deco, style, w, h, &radii, scale, |img| match img {
                    ComputedImage::Url(url) => {
                        images.load(dir.as_deref(), url, scale, style.color, style.font_size)
                    }
                    ComputedImage::IconTheme(name) => {
                        images.icon_theme(name, scale, style.color, style.font_size)
                    }
                    _ => None,
                });
                layers.deco_key = Some(deco_key);
            }

            match labels.get(&node) {
                Some(label) => {
                    let t = layers.text.get_or_insert_with(|| {
                        let t = CALayer::new();
                        layers.base.addSublayer(&t);
                        t
                    });
                    match &label.image {
                        Some(src) => {
                            let side = label.image_size.unwrap_or(style.font_size);
                            let aspect = label.image_aspect.unwrap_or(1.0).max(0.05);
                            let img = self.images.icon(src, side, aspect, scale, style.color);
                            place_image(
                                t,
                                img.as_ref(),
                                side as f64,
                                aspect as f64,
                                style,
                                w,
                                h,
                                scale,
                            );
                        }
                        None => place_text(t, label, style, w, h, text, scale),
                    }
                }
                None => {
                    if let Some(t) = layers.text.take() {
                        t.removeFromSuperlayer();
                    }
                }
            }

            if self.debug_layout {
                // NORE-174: outline every box; leaves in magenta, boxes in cyan.
                let d = layers.debug.get_or_insert_with(|| {
                    let d = CALayer::new();
                    layers.base.addSublayer(&d);
                    d
                });
                d.setFrame(cg_rect(0.0, 0.0, w, h));
                d.setBorderWidth(1.0 / scale);
                let leaf = tree.children(node).is_empty();
                d.setBorderColor(Some(&cg(if leaf {
                    Rgba {
                        r: 1.0,
                        g: 0.0,
                        b: 1.0,
                        a: 0.8,
                    }
                } else {
                    Rgba {
                        r: 0.0,
                        g: 1.0,
                        b: 1.0,
                        a: 0.5,
                    }
                })));
            }
        }
        CATransaction::commit();
    }
}

/// A Core Graphics path from [`paint::PathOp`]s.
fn cg_path(ops: &[PathOp]) -> CFRetained<CGMutablePath> {
    let p = CGMutablePath::new();
    let n = std::ptr::null();
    for op in ops {
        // SAFETY: a valid mutable path and no transform.
        unsafe {
            match *op {
                PathOp::Move(x, y) => CGMutablePath::move_to_point(Some(&p), n, x, y),
                PathOp::Line(x, y) => CGMutablePath::add_line_to_point(Some(&p), n, x, y),
                PathOp::Curve(a, b, c, d, x, y) => {
                    CGMutablePath::add_curve_to_point(Some(&p), n, a, b, c, d, x, y)
                }
                PathOp::Close => CGMutablePath::close_subpath(Some(&p)),
            }
        }
    }
    p
}

fn polygon(pts: &[(f64, f64)]) -> Vec<PathOp> {
    let mut ops: Vec<PathOp> = pts
        .iter()
        .enumerate()
        .map(|(i, &(x, y))| {
            if i == 0 {
                PathOp::Move(x, y)
            } else {
                PathOp::Line(x, y)
            }
        })
        .collect();
    ops.push(PathOp::Close);
    ops
}

fn shape_layer(ops: &[PathOp], w: f64, h: f64, even_odd: bool) -> Retained<CAShapeLayer> {
    let l = CAShapeLayer::new();
    l.setFrame(cg_rect(0.0, 0.0, w, h));
    l.setPath(Some(&cg_path(ops)));
    if even_odd {
        // SAFETY: a CoreAnimation constant.
        l.setFillRule(unsafe { kCAFillRuleEvenOdd });
    }
    l
}

/// Clip `l` to a shape (its own coordinates) without touching its frame.
fn mask(l: &CALayer, ops: &[PathOp], w: f64, h: f64, even_odd: bool) {
    let m = shape_layer(ops, w, h, even_odd);
    m.setFillColor(Some(&cg(Rgba::BLACK)));
    // SAFETY: the mask layer isn't in any other tree.
    unsafe { l.setMask(Some(&m)) };
}

fn corner_bits(on: [bool; 4]) -> CACornerMask {
    let mut m = CACornerMask(0);
    // With the flipped (top-left origin) geometry, min-Y is the top edge.
    for (on, bit) in on.iter().zip([
        CACornerMask::LayerMinXMinYCorner,
        CACornerMask::LayerMaxXMinYCorner,
        CACornerMask::LayerMaxXMaxYCorner,
        CACornerMask::LayerMinXMaxYCorner,
    ]) {
        if *on {
            m |= bit;
        }
    }
    m
}

/// The border box's geometry, shared by every decoration of one node.
struct BoxGeom<'a> {
    w: f64,
    h: f64,
    radii: &'a Radii,
    continuous: bool,
}

impl BoxGeom<'_> {
    /// Make `l` cover the box inset by `i`, clipped to its rounded shape: Core Animation's own
    /// corner rounding when the corners are equal circles, a path mask otherwise.
    fn clip(&self, l: &CALayer, i: Insets) -> (f64, f64) {
        let (x, y, iw, ih) = paint::inset_rect(self.w, self.h, i);
        l.setFrame(cg_rect(x, y, iw, ih));
        let r = paint::adjust_radii(self.radii, i);
        match paint::uniform_circular(&r) {
            Some((radius, on)) => {
                l.setCornerRadius(radius);
                l.setMaskedCorners(corner_bits(on));
                if self.continuous {
                    // SAFETY: a CoreAnimation constant.
                    l.setCornerCurve(unsafe { kCACornerCurveContinuous });
                }
                l.setMasksToBounds(true);
            }
            None => mask(l, &paint::rounded_rect(0.0, 0.0, iw, ih, &r), iw, ih, false),
        }
        (iw, ih)
    }

    fn shape(&self, i: Insets) -> Vec<PathOp> {
        paint::inset_shape(self.w, self.h, self.radii, i)
    }

    /// The area between two insets of the box (a border band, an outline).
    fn ring(&self, outer: Insets, inner: Insets) -> Vec<PathOp> {
        let mut ops = self.shape(outer);
        ops.extend(self.shape(inner));
        ops
    }
}

fn scale4(widths: [f64; 4], f: f64) -> Insets {
    widths.map(|x| x * f)
}

fn insets_of(s: &noren_css::Sides) -> Insets {
    [s.top as f64, s.right as f64, s.bottom as f64, s.left as f64]
}

fn dash_pattern(l: &CAShapeLayer, style: BorderStyle, width: f64) {
    let dotted = style == BorderStyle::Dotted;
    let pattern: Vec<Retained<NSNumber>> = if dotted {
        vec![NSNumber::new_f64(0.0), NSNumber::new_f64(width * 2.0)]
    } else {
        vec![
            NSNumber::new_f64(width * 3.0),
            NSNumber::new_f64(width * 3.0),
        ]
    };
    l.setLineDashPattern(Some(&NSArray::from_retained_slice(&pattern)));
    if dotted {
        // SAFETY: a CoreAnimation constant.
        l.setLineCap(unsafe { kCALineCapRound });
    }
}

fn visible(style: BorderStyle) -> bool {
    !matches!(style, BorderStyle::None | BorderStyle::Hidden)
}

/// Rebuild a node's decorations, bottom to top: outer shadows, background color, background
/// images and gradients, inset shadows, border, outline.
fn build_deco(
    deco: &CALayer,
    s: &ComputedStyle,
    w: f64,
    h: f64,
    radii: &Radii,
    scale: f64,
    mut image: impl FnMut(&ComputedImage) -> Option<CFRetained<CGImage>>,
) {
    // `sublayers` can hand back the layer's live array, and removing a layer mutates it, so
    // copy the layers out before removing them (enumerating while mutating aborts).
    // SAFETY: `deco` is a live layer used on the main thread.
    if let Some(subs) = unsafe { deco.sublayers() } {
        for l in subs.to_vec() {
            l.removeFromSuperlayer();
        }
    }
    let g = BoxGeom {
        w,
        h,
        radii,
        continuous: s.continuous_corners,
    };
    let border = insets_of(&s.border_width);
    let padding = insets_of(&s.padding);
    let clip_insets = match s.background_clip {
        BoxArea::BorderBox => [0.0; 4],
        BoxArea::PaddingBox => border,
        BoxArea::ContentBox => [0, 1, 2, 3].map(|i| border[i] + padding[i]),
    };

    // 1. Outer shadows, first one on top (NORE-169). Each casts from a path and is clipped to
    //    the outside of the border box, so a translucent background doesn't show it.
    for sh in s.box_shadow.iter().filter(|sh| !sh.inset).rev() {
        let holder = CALayer::new();
        holder.setFrame(cg_rect(0.0, 0.0, w, h));
        let reach = (sh.blur + sh.spread.abs() + sh.x.abs() + sh.y.abs()) as f64 + 4.0;
        let mut outside = polygon(&[
            (-reach, -reach),
            (w + reach, -reach),
            (w + reach, h + reach),
            (-reach, h + reach),
        ]);
        outside.extend(g.shape([0.0; 4]));
        mask(&holder, &outside, w, h, true);
        let caster = CALayer::new();
        caster.setFrame(cg_rect(0.0, 0.0, w, h));
        let spread = sh.spread as f64;
        caster.setShadowPath(Some(&cg_path(&g.shape([-spread; 4]))));
        caster.setShadowColor(Some(&cg(sh.color)));
        caster.setShadowOpacity(1.0);
        caster.setShadowOffset(CGSize::new(sh.x as f64, sh.y as f64));
        caster.setShadowRadius(sh.blur as f64 / 2.0);
        holder.addSublayer(&caster);
        deco.addSublayer(&holder);
    }

    // 2. Background color.
    if s.background_color.a > 0.0 {
        let l = CALayer::new();
        g.clip(&l, clip_insets);
        l.setBackgroundColor(Some(&cg(s.background_color)));
        deco.addSublayer(&l);
    }

    // 3. Background images: CSS paints the first one on top, so add them in reverse.
    for img in s.background_image.iter().rev() {
        match img {
            ComputedImage::Linear {
                angle,
                stops,
                repeating,
            } => {
                let l = CAGradientLayer::new();
                let (iw, ih) = g.clip(&l, clip_insets);
                // SAFETY: a CoreAnimation constant.
                l.setType(unsafe { kCAGradientLayerAxial });
                let (start, end) = paint::linear_points(*angle, iw, ih);
                l.setStartPoint(CGPoint::new(start.0, start.1));
                l.setEndPoint(CGPoint::new(end.0, end.1));
                set_stops(
                    &l,
                    stops,
                    paint::linear_length(*angle, iw, ih) as f32,
                    s.font_size,
                    *repeating,
                );
                deco.addSublayer(&l);
            }
            ComputedImage::Radial {
                cx,
                cy,
                circle,
                stops,
                repeating,
            } => {
                let l = CAGradientLayer::new();
                let (iw, ih) = g.clip(&l, clip_insets);
                // SAFETY: a CoreAnimation constant.
                l.setType(unsafe { kCAGradientLayerRadial });
                let (cx, cy) = (*cx as f64, *cy as f64);
                l.setStartPoint(CGPoint::new(cx, cy));
                let (ex, ey) = paint::radial_end(cx, cy, *circle, iw, ih);
                l.setEndPoint(CGPoint::new(ex, ey));
                set_stops(
                    &l,
                    stops,
                    ((ex - cx) * iw).abs().max(1.0) as f32,
                    s.font_size,
                    *repeating,
                );
                deco.addSublayer(&l);
            }
            ComputedImage::Url(_) | ComputedImage::IconTheme(_) => {
                if let Some(img) = image(img) {
                    let l = CALayer::new();
                    g.clip(&l, clip_insets);
                    // SAFETY: a CGImage is a valid `contents` value.
                    unsafe { l.setContents(Some(as_obj(&img))) };
                    let size = s.background_size.first().copied().unwrap_or(BgSize::Auto);
                    // SAFETY: CoreAnimation constants.
                    let gravity = unsafe {
                        match size {
                            BgSize::Cover => kCAGravityResizeAspectFill,
                            BgSize::Contain => kCAGravityResizeAspect,
                            BgSize::Explicit(Some(_), Some(_)) => kCAGravityResize,
                            _ => kCAGravityCenter,
                        }
                    };
                    l.setContentsGravity(gravity);
                    l.setContentsScale(scale);
                    deco.addSublayer(&l);
                }
            }
            ComputedImage::None => {}
        }
    }

    // 4. Inset shadows, inside the padding box: a frame covering everything but the shifted,
    //    shrunk inner shape, blurred inward by its own shadow.
    for sh in s.box_shadow.iter().filter(|sh| sh.inset).rev() {
        let holder = CALayer::new();
        let (iw, ih) = g.clip(&holder, border);
        let inner_radii = paint::adjust_radii(radii, border);
        let sp = sh.spread as f64;
        let pad = (sh.blur + sh.spread.abs() + sh.x.abs() + sh.y.abs()) as f64 + 10.0;
        let mut ops = polygon(&[
            (-pad, -pad),
            (iw + pad, -pad),
            (iw + pad, ih + pad),
            (-pad, ih + pad),
        ]);
        let r = paint::adjust_radii(&inner_radii, [sp; 4]);
        ops.extend(paint::rounded_rect(
            sh.x as f64 + sp,
            sh.y as f64 + sp,
            iw - 2.0 * sp,
            ih - 2.0 * sp,
            &r,
        ));
        let l = shape_layer(&ops, iw, ih, true);
        l.setFillColor(Some(&cg(sh.color)));
        if sh.blur > 0.0 {
            l.setShadowColor(Some(&cg(sh.color)));
            l.setShadowOpacity(1.0);
            l.setShadowOffset(CGSize::new(0.0, 0.0));
            l.setShadowRadius(sh.blur as f64 / 2.0);
            l.setShadowPath(Some(&cg_path(&ops)));
        }
        holder.addSublayer(&l);
        deco.addSublayer(&holder);
    }

    // 5. Border (NORE-168).
    draw_border(deco, &g, s, border);

    // 6. Outline, outside the border box by `outline-offset`, following its corners.
    if visible(s.outline_style) && s.outline_width > 0.0 && s.outline_color.a > 0.0 {
        let (o, ow) = (s.outline_offset as f64, s.outline_width as f64);
        match s.outline_style {
            BorderStyle::Dashed | BorderStyle::Dotted => {
                let l = shape_layer(&g.shape([-(o + ow / 2.0); 4]), w, h, false);
                l.setFillColor(None);
                l.setStrokeColor(Some(&cg(s.outline_color)));
                l.setLineWidth(ow);
                dash_pattern(&l, s.outline_style, ow);
                deco.addSublayer(&l);
            }
            style => {
                // Bands run outside → inside, like border bands; one color all round.
                for b in paint::border_bands(0, style, s.outline_color) {
                    let outer = [-(o + ow * (1.0 - b.from)); 4];
                    let inner = [-(o + ow * (1.0 - b.to)); 4];
                    let l = shape_layer(&g.ring(outer, inner), w, h, true);
                    l.setFillColor(Some(&cg(b.color)));
                    deco.addSublayer(&l);
                }
            }
        }
    }
}

/// Borders: Core Animation's own border for a uniform solid border on equal circular corners;
/// otherwise rings between insets of the box (so widths may differ per side and corners stay
/// rounded), split into per-side wedges when the sides differ in color or style.
fn draw_border(deco: &CALayer, g: &BoxGeom, s: &ComputedStyle, widths: [f64; 4]) {
    let styles = s.border_style;
    let colors = s.border_color;
    let shown: Vec<usize> = (0..4)
        .filter(|&i| widths[i] > 0.0 && visible(styles[i]) && colors[i].a > 0.0)
        .collect();
    if shown.is_empty() {
        return;
    }
    // inset/outset/groove/ridge shade each side differently, so they never share one layer.
    let unshaded = matches!(
        styles[0],
        BorderStyle::Solid | BorderStyle::Dashed | BorderStyle::Dotted | BorderStyle::Double
    );
    let all_same = unshaded
        && shown.len() == 4
        && (1..4).all(|i| styles[i] == styles[0] && colors[i] == colors[0]);
    let same_width = (1..4).all(|i| (widths[i] - widths[0]).abs() < 1e-6);
    let dashed = |st: BorderStyle| matches!(st, BorderStyle::Dashed | BorderStyle::Dotted);

    // Fast path.
    if all_same
        && same_width
        && styles[0] == BorderStyle::Solid
        && paint::uniform_circular(g.radii).is_some()
    {
        let l = CALayer::new();
        g.clip(&l, [0.0; 4]);
        l.setMasksToBounds(false);
        l.setBorderWidth(widths[0]);
        l.setBorderColor(Some(&cg(colors[0])));
        deco.addSublayer(&l);
        return;
    }

    let (w, h) = (g.w, g.h);
    let centerline = g.shape(widths.map(|x| x / 2.0));
    // One layer for the whole border, or one per side clipped to its wedge.
    let groups: Vec<(Vec<usize>, Option<usize>)> = if all_same {
        vec![(vec![0, 1, 2, 3], None)]
    } else {
        shown.iter().map(|&i| (vec![i], Some(i))).collect()
    };
    for (sides, wedge) in groups {
        let i = sides[0];
        let holder = CALayer::new();
        holder.setFrame(cg_rect(0.0, 0.0, w, h));
        if let Some(side) = wedge {
            mask(
                &holder,
                &polygon(&paint::side_wedge(side, w, h, widths, g.radii)),
                w,
                h,
                false,
            );
        }
        if dashed(styles[i]) {
            if wedge.is_none() && !same_width {
                // Mixed widths can't share one stroke: draw each side.
                for side in 0..4 {
                    let sub = CALayer::new();
                    sub.setFrame(cg_rect(0.0, 0.0, w, h));
                    mask(
                        &sub,
                        &polygon(&paint::side_wedge(side, w, h, widths, g.radii)),
                        w,
                        h,
                        false,
                    );
                    sub.addSublayer(&stroke(
                        &centerline,
                        w,
                        h,
                        colors[side],
                        styles[side],
                        widths[side],
                    ));
                    holder.addSublayer(&sub);
                }
            } else {
                holder.addSublayer(&stroke(&centerline, w, h, colors[i], styles[i], widths[i]));
            }
        } else {
            // A shared layer only happens for unshaded styles, where every side's bands match.
            for b in paint::border_bands(i, styles[i], colors[i]) {
                let l = shape_layer(
                    &g.ring(scale4(widths, b.from), scale4(widths, b.to)),
                    w,
                    h,
                    true,
                );
                l.setFillColor(Some(&cg(b.color)));
                holder.addSublayer(&l);
            }
        }
        deco.addSublayer(&holder);
    }
}

fn stroke(
    path: &[PathOp],
    w: f64,
    h: f64,
    color: Rgba,
    style: BorderStyle,
    width: f64,
) -> Retained<CAShapeLayer> {
    let l = shape_layer(path, w, h, false);
    l.setFillColor(None);
    l.setStrokeColor(Some(&cg(color)));
    l.setLineWidth(width);
    dash_pattern(&l, style, width);
    l
}

fn set_stops(
    g: &CAGradientLayer,
    stops: &[noren_css::computed::ComputedStop],
    line: f32,
    font_size: f32,
    repeating: bool,
) {
    let mut resolved: Vec<(Rgba, f32)> = stops
        .iter()
        .map(|s| s.color)
        .zip(paint::stop_positions(stops, line, font_size))
        .collect();
    if repeating {
        resolved = paint::repeat_stops(&resolved);
    }
    let colors: Vec<CFRetained<CGColor>> = resolved.iter().map(|(c, _)| cg(*c)).collect();
    let objs: Vec<&AnyObject> = colors.iter().map(as_obj).collect();
    let arr = NSArray::from_slice(&objs);
    // SAFETY: CAGradientLayer.colors takes an array of CGColorRef.
    unsafe { g.setColors(Some(&arr)) };
    let locs: Vec<Retained<NSNumber>> = resolved
        .iter()
        .map(|(_, p)| NSNumber::new_f64(*p as f64))
        .collect();
    g.setLocations(Some(&NSArray::from_retained_slice(&locs)));
}

/// Size and place the label's bitmap in its content box: `align` horizontally (GTK xalign,
/// default centered), centered vertically, rotated by `rotate`.
/// An image leaf: `img` as a `side`-point square centered in the content box.
fn place_image(
    t: &CALayer,
    img: Option<&CFRetained<CGImage>>,
    side: f64,
    aspect: f64,
    s: &ComputedStyle,
    w: f64,
    h: f64,
    scale: f64,
) {
    match img {
        // SAFETY: a CGImage is a valid `contents` value.
        Some(img) => unsafe { t.setContents(Some(as_obj(img))) },
        // SAFETY: clearing contents.
        None => unsafe { t.setContents(None) },
    }
    t.setContentsScale(scale);
    // SAFETY: a CoreAnimation constant.
    t.setContentsGravity(unsafe { kCAGravityResizeAspect });
    t.setAffineTransform(CGAffineTransform {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
        tx: 0.0,
        ty: 0.0,
    });
    let cx = s.border_width.left as f64 + s.padding.left as f64;
    let cy = s.border_width.top as f64 + s.padding.top as f64;
    let cw = (w - cx - s.border_width.right as f64 - s.padding.right as f64).max(0.0);
    let ch = (h - cy - s.border_width.bottom as f64 - s.padding.bottom as f64).max(0.0);
    let side = side.min(cw / aspect).min(ch).max(0.0);
    t.setBounds(cg_rect(0.0, 0.0, side * aspect, side));
    t.setPosition(CGPoint::new(cx + cw / 2.0, cy + ch / 2.0));
}

fn place_text(
    t: &CALayer,
    label: &Label,
    s: &ComputedStyle,
    w: f64,
    h: f64,
    text: &mut TextEngine,
    scale: f64,
) {
    let (bl, bt) = (s.border_width.left as f64, s.border_width.top as f64);
    let cx = bl + s.padding.left as f64;
    let cy = bt + s.padding.top as f64;
    let cw = (w - cx - s.border_width.right as f64 - s.padding.right as f64).max(0.0);
    let ch = (h - cy - s.border_width.bottom as f64 - s.padding.bottom as f64).max(0.0);
    let rotated = label.rotate % 180 == 90;
    let avail = if rotated { ch } else { cw };
    let r = text.render(label, s, avail, scale);
    match &r.image {
        // SAFETY: a CGImage is a valid `contents` value.
        Some(img) => unsafe { t.setContents(Some(as_obj(img))) },
        // SAFETY: clearing contents.
        None => unsafe { t.setContents(None) },
    }
    t.setContentsScale(scale);
    let (tw, th) = r.size;
    let align = label.align.unwrap_or(0.5).clamp(0.0, 1.0) as f64;
    // The text box, centered in the content box on the cross axis.
    let (bw_, bh_) = if rotated {
        (th, tw.min(avail))
    } else {
        (tw.min(avail), th)
    };
    let x = cx + (cw - bw_) * if rotated { 0.5 } else { align };
    let y = cy + (ch - bh_) * if rotated { 1.0 - align } else { 0.5 };
    // Bitmap bounds include shadow room: offset by the frame origin.
    t.setBounds(cg_rect(0.0, 0.0, r.frame.size.width, r.frame.size.height));
    let center_text = (tw / 2.0, th / 2.0);
    let bitmap_center = (
        r.frame.size.width / 2.0 + r.frame.origin.x,
        r.frame.size.height / 2.0 + r.frame.origin.y,
    );
    let (dx, dy) = (
        bitmap_center.0 - center_text.0,
        bitmap_center.1 - center_text.1,
    );
    let angle = -(label.rotate as f64).to_radians();
    let (sin, cos) = angle.sin_cos();
    // Rotate the shadow offset with the text.
    let (rdx, rdy) = (dx * cos - dy * sin, dx * sin + dy * cos);
    t.setPosition(CGPoint::new(x + bw_ / 2.0 + rdx, y + bh_ / 2.0 + rdy));
    t.setAffineTransform(CGAffineTransform {
        a: cos,
        b: sin,
        c: -sin,
        d: cos,
        tx: 0.0,
        ty: 0.0,
    });
    t.setMasksToBounds(false);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rebuilding a node's decorations removes the old layers without enumerating the
    /// array it mutates (this aborted with "mutation detected during enumeration").
    #[test]
    fn rebuilding_decorations_replaces_old_layers() {
        let deco = CALayer::new();
        for _ in 0..3 {
            deco.addSublayer(&CALayer::new());
        }
        let s = ComputedStyle::default();
        let radii = paint::corner_radii(&s.border_radius, 40.0, 20.0, s.font_size);
        build_deco(&deco, &s, 40.0, 20.0, &radii, 2.0, |_| None);
        // SAFETY: a live layer.
        let left = unsafe { deco.sublayers() }.map_or(0, |a| a.count());
        assert_eq!(left, 0);
    }
}
