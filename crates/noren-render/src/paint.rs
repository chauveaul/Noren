//! Platform-free paint geometry: rounded-rect paths with per-corner elliptical radii, border
//! bands and side wedges, gradient lines and stops.

use noren_css::computed::ComputedStop;
use noren_css::properties::BorderStyle;
use noren_css::values::Length;
use noren_css::Rgba;

/// Corner radii (TL, TR, BR, BL), each (horizontal, vertical), in points.
pub type Radii = [(f64, f64); 4];

/// Insets (top, right, bottom, left). Negative values grow the box.
pub type Insets = [f64; 4];

/// A path segment, in a top-left-origin coordinate space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PathOp {
    Move(f64, f64),
    Line(f64, f64),
    /// Cubic Bézier: two control points, then the end point.
    Curve(f64, f64, f64, f64, f64, f64),
    Close,
}

/// Resolved corner radii, scaled down together when adjacent corners overlap (CSS Backgrounds 3
/// §5.5).
pub fn corner_radii(radii: &[(Length, Length); 4], w: f64, h: f64, font_size: f32) -> Radii {
    let mut r = [(0.0, 0.0); 4];
    for (out, (x, y)) in r.iter_mut().zip(radii) {
        let rx = x.resolve(font_size, font_size, w as f32) as f64;
        let ry = y.resolve(font_size, font_size, h as f32) as f64;
        // A corner with a zero axis is square.
        *out = if rx > 0.0 && ry > 0.0 {
            (rx, ry)
        } else {
            (0.0, 0.0)
        };
    }
    let mut f: f64 = 1.0;
    for (sum, side) in [
        (r[0].0 + r[1].0, w),
        (r[3].0 + r[2].0, w),
        (r[0].1 + r[3].1, h),
        (r[1].1 + r[2].1, h),
    ] {
        if sum > side && sum > 0.0 {
            f = f.min(side / sum);
        }
    }
    r.map(|(x, y)| (x * f, y * f))
}

/// When every rounded corner is the same circle, Core Animation can draw the shape itself:
/// `Some((radius, which corners))`. Otherwise the shape needs a path.
pub fn uniform_circular(r: &Radii) -> Option<(f64, [bool; 4])> {
    let rounded: Vec<&(f64, f64)> = r.iter().filter(|c| c.0 > 0.0).collect();
    let first = rounded.first().map(|c| c.0).unwrap_or(0.0);
    let same = rounded
        .iter()
        .all(|c| (c.0 - first).abs() < 1e-6 && (c.1 - first).abs() < 1e-6);
    same.then(|| {
        (
            first,
            [r[0].0 > 0.0, r[1].0 > 0.0, r[2].0 > 0.0, r[3].0 > 0.0],
        )
    })
}

/// Radii of a box inset by `i` (positive shrinks, negative grows): rounded corners shrink or grow
/// with the edge, square corners stay square.
pub fn adjust_radii(r: &Radii, i: Insets) -> Radii {
    let [t, rt, b, l] = i;
    let adj = |c: (f64, f64), dx: f64, dy: f64| {
        if c.0 > 0.0 && c.1 > 0.0 {
            ((c.0 - dx).max(0.0), (c.1 - dy).max(0.0))
        } else {
            (0.0, 0.0)
        }
    };
    [
        adj(r[0], l, t),
        adj(r[1], rt, t),
        adj(r[2], rt, b),
        adj(r[3], l, b),
    ]
}

/// The box `(0, 0, w, h)` inset by `i`, as `(x, y, w, h)`.
pub fn inset_rect(w: f64, h: f64, i: Insets) -> (f64, f64, f64, f64) {
    (
        i[3],
        i[0],
        (w - i[1] - i[3]).max(0.0),
        (h - i[0] - i[2]).max(0.0),
    )
}

/// Quarter-ellipse Bézier constant.
const K: f64 = 0.552_284_749_830_793_4;

/// A rounded rectangle, clockwise from the top-left corner's end.
pub fn rounded_rect(x: f64, y: f64, w: f64, h: f64, r: &Radii) -> Vec<PathOp> {
    // Keep radii inside the rect (inset rects can get smaller than their corners).
    let fit = |(rx, ry): (f64, f64)| (rx.min(w / 2.0).max(0.0), ry.min(h / 2.0).max(0.0));
    let [tl, tr, br, bl] = r.map(fit);
    let (x1, y1) = (x + w, y + h);
    vec![
        PathOp::Move(x + tl.0, y),
        PathOp::Line(x1 - tr.0, y),
        PathOp::Curve(
            x1 - tr.0 * (1.0 - K),
            y,
            x1,
            y + tr.1 * (1.0 - K),
            x1,
            y + tr.1,
        ),
        PathOp::Line(x1, y1 - br.1),
        PathOp::Curve(
            x1,
            y1 - br.1 * (1.0 - K),
            x1 - br.0 * (1.0 - K),
            y1,
            x1 - br.0,
            y1,
        ),
        PathOp::Line(x + bl.0, y1),
        PathOp::Curve(
            x + bl.0 * (1.0 - K),
            y1,
            x,
            y1 - bl.1 * (1.0 - K),
            x,
            y1 - bl.1,
        ),
        PathOp::Line(x, y + tl.1),
        PathOp::Curve(
            x,
            y + tl.1 * (1.0 - K),
            x + tl.0 * (1.0 - K),
            y,
            x + tl.0,
            y,
        ),
        PathOp::Close,
    ]
}

/// The box `(0, 0, w, h)` inset by `i` with its radii adjusted to match.
pub fn inset_shape(w: f64, h: f64, r: &Radii, i: Insets) -> Vec<PathOp> {
    let (x, y, iw, ih) = inset_rect(w, h, i);
    rounded_rect(x, y, iw, ih, &adjust_radii(r, i))
}

/// The polygon that owns side `side` (0 top, 1 right, 2 bottom, 3 left) of a border: bounded by
/// the box edge and the lines from each outer corner through its inner corner, extended far
/// enough to cover a rounded corner. Clipping a ring to it splits the corners like browsers do.
pub fn side_wedge(side: usize, w: f64, h: f64, widths: [f64; 4], r: &Radii) -> Vec<(f64, f64)> {
    let [t, rt, b, l] = widths;
    // Outer corners TL, TR, BR, BL and the direction from each to its inner corner.
    let corners = [(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)];
    let dirs = [(l, t), (-rt, t), (-rt, -b), (l, -b)];
    let point = |c: usize| {
        let (cx, cy) = corners[c];
        let (mut dx, mut dy) = dirs[c];
        if dx == 0.0 && dy == 0.0 {
            (dx, dy) = (w / 2.0 - cx, h / 2.0 - cy);
        }
        let ax = r[c].0.max(dx.abs());
        let ay = r[c].1.max(dy.abs());
        let mut s: f64 = 1.0;
        if dx != 0.0 {
            s = s.max(ax / dx.abs());
        }
        if dy != 0.0 {
            s = s.max(ay / dy.abs());
        }
        ((cx + s * dx).clamp(0.0, w), (cy + s * dy).clamp(0.0, h))
    };
    // Side n runs from corner n to corner n+1.
    let (a, b2) = (side, (side + 1) % 4);
    vec![corners[a], corners[b2], point(b2), point(a)]
}

/// One band of a border side: the part of the border between `from` and `to` (fractions of the
/// side's width, outside → inside), in `color`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Band {
    pub from: f64,
    pub to: f64,
    pub color: Rgba,
}

/// How GTK draws a side in a given style (gtkrenderborder.c): `inset`/`outset` lighten the
/// bottom-right or top-left sides (`shade 1.8`), `groove`/`ridge` split the side into two such
/// halves, `double` draws the outer and inner thirds. Dashed/dotted are stroked separately.
pub fn border_bands(side: usize, style: BorderStyle, color: Rgba) -> Vec<Band> {
    let light = color.shade(1.8);
    let top_left = side == 0 || side == 3;
    // `inset` light on bottom/right; `outset` light on top/left.
    let inset = if top_left { color } else { light };
    let outset = if top_left { light } else { color };
    let band = |from, to, color| Band { from, to, color };
    match style {
        BorderStyle::None | BorderStyle::Hidden => vec![],
        BorderStyle::Solid | BorderStyle::Dashed | BorderStyle::Dotted => {
            vec![band(0.0, 1.0, color)]
        }
        BorderStyle::Inset => vec![band(0.0, 1.0, inset)],
        BorderStyle::Outset => vec![band(0.0, 1.0, outset)],
        BorderStyle::Groove => vec![band(0.0, 0.5, inset), band(0.5, 1.0, outset)],
        BorderStyle::Ridge => vec![band(0.0, 0.5, outset), band(0.5, 1.0, inset)],
        BorderStyle::Double => vec![band(0.0, 1.0 / 3.0, color), band(2.0 / 3.0, 1.0, color)],
    }
}

/// A CSS linear-gradient angle (0° = to top, clockwise) as start/end points in the layer's unit
/// space (top-left origin, y down), following the CSS gradient-line length rule so corners get
/// the first/last colors.
pub fn linear_points(angle_deg: f32, w: f64, h: f64) -> ((f64, f64), (f64, f64)) {
    let a = (angle_deg as f64).to_radians();
    let (dx, dy) = (a.sin(), -a.cos());
    let len = linear_length(angle_deg, w, h);
    let (cx, cy) = (w / 2.0, h / 2.0);
    let half = (dx * len / 2.0, dy * len / 2.0);
    let unit = |x: f64, y: f64| {
        (
            if w > 0.0 { x / w } else { 0.5 },
            if h > 0.0 { y / h } else { 0.5 },
        )
    };
    (
        unit(cx - half.0, cy - half.1),
        unit(cx + half.0, cy + half.1),
    )
}

/// Length of the CSS gradient line for an angle in a `w`×`h` box.
pub fn linear_length(angle_deg: f32, w: f64, h: f64) -> f64 {
    let a = (angle_deg as f64).to_radians();
    (w * a.sin()).abs() + (h * a.cos()).abs()
}

/// Radial gradient end point for a `farthest-corner` ending shape centered at (cx, cy) (unit
/// space): CAGradientLayer's radial type scales the circle by (end − start) on each axis.
pub fn radial_end(cx: f64, cy: f64, circle: bool, w: f64, h: f64) -> (f64, f64) {
    let fx = cx.max(1.0 - cx);
    let fy = cy.max(1.0 - cy);
    if circle && w > 0.0 && h > 0.0 {
        let r = ((fx * w).powi(2) + (fy * h).powi(2)).sqrt();
        (cx + r / w, cy + r / h)
    } else {
        let s = std::f64::consts::SQRT_2;
        (cx + fx * s, cy + fy * s)
    }
}

/// Stop positions in 0..=1 along a gradient line of `line_len` points, with CSS fix-up: first
/// defaults to 0, last to 1, positions never go backwards, gaps are spread evenly.
pub fn stop_positions(stops: &[ComputedStop], line_len: f32, font_size: f32) -> Vec<f32> {
    let n = stops.len();
    let mut pos: Vec<Option<f32>> = stops
        .iter()
        .map(|s| {
            s.position.map(|l| match l {
                Length::Percent(p) => p / 100.0,
                other if line_len > 0.0 => other.resolve(font_size, font_size, line_len) / line_len,
                _ => 0.0,
            })
        })
        .collect();
    if n == 0 {
        return vec![];
    }
    if pos[0].is_none() {
        pos[0] = Some(0.0);
    }
    if pos[n - 1].is_none() {
        pos[n - 1] = Some(1.0);
    }
    let mut max = f32::MIN;
    for p in pos.iter_mut().flatten() {
        max = max.max(*p);
        *p = max;
    }
    let mut i = 0;
    while i < n {
        if pos[i].is_some() {
            i += 1;
            continue;
        }
        let start = i - 1;
        let end = (i..n)
            .find(|&j| pos[j].is_some())
            .expect("last stop is set");
        let (a, b) = (pos[start].expect("set"), pos[end].expect("set"));
        for (k, slot) in pos.iter_mut().enumerate().take(end).skip(i) {
            *slot = Some(a + (b - a) * (k - start) as f32 / (end - start) as f32);
        }
        i = end;
    }
    pos.into_iter().map(|p| p.unwrap_or(0.0)).collect()
}

/// The color at `t` between resolved stops.
fn color_at(stops: &[(Rgba, f32)], t: f32) -> Rgba {
    let Some(first) = stops.first() else {
        return Rgba::TRANSPARENT;
    };
    if t <= first.1 {
        return first.0;
    }
    for w in stops.windows(2) {
        let ((ca, pa), (cb, pb)) = (w[0], w[1]);
        if t <= pb {
            let f = if pb > pa { (t - pa) / (pb - pa) } else { 1.0 };
            return ca.mix(&cb, f);
        }
    }
    stops.last().expect("non-empty").0
}

/// Most stops a repeating gradient expands to; tighter periods are drawn as their average color.
const MAX_REPEATED_STOPS: usize = 512;

/// `repeating-*-gradient`: tile the stop pattern (its first..last span) across 0..=1, with
/// interpolated stops at both ends, since Core Animation gradients don't repeat.
pub fn repeat_stops(stops: &[(Rgba, f32)]) -> Vec<(Rgba, f32)> {
    let (Some(first), Some(last)) = (stops.first(), stops.last()) else {
        return vec![];
    };
    let period = last.1 - first.1;
    if period <= 1e-6 {
        // CSS: a zero-length pattern paints the average color; use the last stop.
        return vec![(last.0, 0.0), (last.0, 1.0)];
    }
    let k0 = ((0.0 - first.1) / period).floor() as i64;
    let k1 = ((1.0 - first.1) / period).ceil() as i64;
    if (k1 - k0) as usize * stops.len() > MAX_REPEATED_STOPS {
        let n = 16;
        let avg = (0..n)
            .map(|i| color_at(stops, first.1 + period * i as f32 / n as f32))
            .fold(Rgba::TRANSPARENT, |acc, c| {
                Rgba::new(
                    acc.r + c.r / n as f32,
                    acc.g + c.g / n as f32,
                    acc.b + c.b / n as f32,
                    acc.a + c.a / n as f32,
                )
            });
        return vec![(avg, 0.0), (avg, 1.0)];
    }
    // `end`: at a period boundary, take the color the period ends with (approaching from the
    // left), not the one the next period starts with.
    let at = |t: f32, end: bool| {
        let mut local = (t - first.1).rem_euclid(period);
        if end && local < 1e-6 && t > first.1 {
            local = period;
        }
        color_at(stops, local + first.1)
    };
    let mut out = vec![(at(0.0, false), 0.0)];
    for k in k0..=k1 {
        for (c, p) in stops {
            let q = p + k as f32 * period;
            if q > 0.0 && q < 1.0 {
                out.push((*c, q));
            }
        }
    }
    out.push((at(1.0, true), 1.0));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: (f64, f64), b: (f64, f64)) -> bool {
        (a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9
    }

    #[test]
    fn linear() {
        // `to bottom` (180°): top center → bottom center.
        let (s, e) = linear_points(180.0, 100.0, 20.0);
        assert!(close(s, (0.5, 0.0)) && close(e, (0.5, 1.0)), "{s:?} {e:?}");
        // `to right` (90°).
        let (s, e) = linear_points(90.0, 100.0, 20.0);
        assert!(close(s, (0.0, 0.5)) && close(e, (1.0, 0.5)), "{s:?} {e:?}");
        // 45° on a square reaches exactly the corners.
        let (s, e) = linear_points(45.0, 10.0, 10.0);
        assert!(close(s, (0.0, 1.0)) && close(e, (1.0, 0.0)), "{s:?} {e:?}");
    }

    #[test]
    fn radial() {
        let s2 = std::f64::consts::SQRT_2;
        assert!(close(
            radial_end(0.5, 0.5, false, 100.0, 20.0),
            (0.5 + 0.5 * s2, 0.5 + 0.5 * s2)
        ));
        let (ex, ey) = radial_end(0.5, 0.5, true, 100.0, 100.0);
        assert!((ex - (0.5 + 0.5f64.hypot(0.5))).abs() < 1e-9 && (ex - ey).abs() < 1e-9);
    }

    #[test]
    fn stops() {
        let s = |p: Option<Length>| ComputedStop {
            color: Rgba::BLACK,
            position: p,
        };
        assert_eq!(
            stop_positions(&[s(None), s(None), s(None)], 100.0, 13.0),
            vec![0.0, 0.5, 1.0]
        );
        assert_eq!(
            stop_positions(
                &[
                    s(None),
                    s(Some(Length::Percent(80.0))),
                    s(Some(Length::Px(50.0)))
                ],
                100.0,
                13.0
            ),
            vec![0.0, 0.8, 0.8]
        );
        let got = stop_positions(
            &[
                s(Some(Length::Percent(20.0))),
                s(None),
                s(None),
                s(Some(Length::Percent(80.0))),
            ],
            10.0,
            13.0,
        );
        for (g, want) in got.iter().zip([0.2f32, 0.4, 0.6, 0.8]) {
            assert!((g - want).abs() < 1e-6, "{got:?}");
        }
    }

    #[test]
    fn repeating() {
        let (r, b) = (Rgba::new(1.0, 0.0, 0.0, 1.0), Rgba::new(0.0, 0.0, 1.0, 1.0));
        // red 0–25%, blue 25–50%: two periods across the box.
        let out = repeat_stops(&[(r, 0.0), (r, 0.25), (b, 0.25), (b, 0.5)]);
        let pos: Vec<f32> = out.iter().map(|s| s.1).collect();
        assert_eq!(pos, vec![0.0, 0.25, 0.25, 0.5, 0.5, 0.75, 0.75, 1.0]);
        assert_eq!(out.last().unwrap().0, b);
        // A pattern that starts mid-box tiles backwards too.
        let out = repeat_stops(&[(r, 0.6), (b, 0.8)]);
        assert_eq!(out.first().unwrap().1, 0.0);
        assert!(out.iter().any(|s| (s.1 - 0.4).abs() < 1e-6 && s.0 == r));
        // Very fine patterns collapse to their average.
        let out = repeat_stops(&[(r, 0.0), (b, 0.0001)]);
        assert_eq!(out.len(), 2);
        assert!((out[0].0.r - 0.5).abs() < 0.1);
    }

    #[test]
    fn radii() {
        let px = |v: f32| (Length::Px(v), Length::Px(v));
        assert_eq!(
            corner_radii(&[px(4.0); 4], 50.0, 20.0, 13.0),
            [(4.0, 4.0); 4]
        );
        // 999px pills clamp to half the height.
        assert_eq!(
            corner_radii(&[px(999.0); 4], 50.0, 20.0, 13.0),
            [(10.0, 10.0); 4]
        );
        let pct = (Length::Percent(50.0), Length::Percent(50.0));
        assert_eq!(corner_radii(&[pct; 4], 40.0, 20.0, 13.0), [(20.0, 10.0); 4]);
        let r = corner_radii(&[px(6.0), px(6.0), px(0.0), px(0.0)], 50.0, 20.0, 13.0);
        assert_eq!(
            uniform_circular(&r),
            Some((6.0, [true, true, false, false]))
        );
        assert_eq!(
            uniform_circular(&corner_radii(
                &[px(6.0), px(2.0), px(0.0), px(0.0)],
                50.0,
                20.0,
                13.0
            )),
            None
        );
        assert_eq!(
            uniform_circular(&corner_radii(&[pct; 4], 40.0, 20.0, 13.0)),
            None,
            "elliptical"
        );
        assert_eq!(
            adjust_radii(
                &[(6.0, 6.0), (0.0, 0.0), (6.0, 6.0), (1.0, 1.0)],
                [2.0, 2.0, 2.0, 2.0]
            ),
            [(4.0, 4.0), (0.0, 0.0), (4.0, 4.0), (0.0, 0.0)]
        );
        assert_eq!(
            adjust_radii(&[(6.0, 6.0), (0.0, 0.0), (6.0, 6.0), (6.0, 6.0)], [-2.0; 4]),
            [(8.0, 8.0), (0.0, 0.0), (8.0, 8.0), (8.0, 8.0)]
        );
    }

    #[test]
    fn paths() {
        let p = rounded_rect(0.0, 0.0, 20.0, 10.0, &[(0.0, 0.0); 4]);
        assert_eq!(p[0], PathOp::Move(0.0, 0.0));
        assert_eq!(p[1], PathOp::Line(20.0, 0.0));
        assert_eq!(p[3], PathOp::Line(20.0, 10.0));
        let p = rounded_rect(0.0, 0.0, 20.0, 10.0, &[(4.0, 4.0); 4]);
        assert_eq!(p[0], PathOp::Move(4.0, 0.0));
        assert!(matches!(p[2], PathOp::Curve(_, _, _, _, x, y) if x == 20.0 && y == 4.0));
        // Inset shapes shrink with the border.
        let p = inset_shape(20.0, 10.0, &[(4.0, 4.0); 4], [1.0, 2.0, 1.0, 2.0]);
        assert_eq!(p[0], PathOp::Move(4.0, 1.0));
    }

    #[test]
    fn wedges() {
        // Square box, equal widths: each wedge is a trapezoid ending at the inner corners.
        let w = side_wedge(0, 10.0, 10.0, [1.0; 4], &[(0.0, 0.0); 4]);
        assert_eq!(w, vec![(0.0, 0.0), (10.0, 0.0), (9.0, 1.0), (1.0, 1.0)]);
        // Rounded corners push the split point along the diagonal to cover the curve.
        let w = side_wedge(0, 20.0, 20.0, [1.0; 4], &[(4.0, 4.0); 4]);
        assert_eq!(w[3], (4.0, 4.0));
        // No left border: the top side owns the whole top-left corner.
        let w = side_wedge(0, 20.0, 10.0, [2.0, 0.0, 0.0, 0.0], &[(0.0, 0.0); 4]);
        assert_eq!(w[3], (0.0, 2.0));
    }

    #[test]
    fn bands() {
        let c = Rgba::new(0.2, 0.4, 0.6, 1.0);
        assert_eq!(border_bands(0, BorderStyle::Double, c).len(), 2);
        assert_eq!(border_bands(0, BorderStyle::Inset, c)[0].color, c);
        assert_ne!(
            border_bands(2, BorderStyle::Inset, c)[0].color,
            c,
            "inset lightens bottom"
        );
        assert_ne!(
            border_bands(0, BorderStyle::Outset, c)[0].color,
            c,
            "outset lightens top"
        );
        let g = border_bands(1, BorderStyle::Groove, c);
        assert_eq!((g[0].to, g[1].from), (0.5, 0.5));
        assert!(border_bands(0, BorderStyle::None, c).is_empty());
    }
}
