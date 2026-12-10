//! CSS transitions and `@keyframes` animations, evaluated per frame (NORE-188..190).
//!
//! The app keeps each animated node's *base* style (what the cascade computed) and asks for
//! the style at a point in time:
//!
//! - **transitions**: when a node's base style changes and a `transition` covers a changed
//!   property, [`interpolate`] goes from the old style to the new one;
//! - **animations**: [`Styler::keyframe_style`] applies the keyframes around the current
//!   progress on top of the base style and interpolates between them, with the animation's
//!   timing function per keyframe interval, as CSS does.
//!
//! Colors, opacity and lengths (margin, padding, border widths, min sizes, font size,
//! outline) interpolate; everything else switches halfway, like GTK.

use crate::computed::{Animation, ComputedStyle, Sides, Styler};
use crate::values::TimingFunction;
use crate::Rgba;

/// A cubic Bézier timing function at `x` (solved for the curve parameter by bisection).
fn bezier(x1: f32, y1: f32, x2: f32, y2: f32, x: f32) -> f32 {
    let at = |a: f32, b: f32, t: f32| {
        let u = 1.0 - t;
        3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t
    };
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    for _ in 0..30 {
        let mid = (lo + hi) / 2.0;
        if at(x1, x2, mid) < x {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    at(y1, y2, (lo + hi) / 2.0)
}

/// A timing function's output for input progress `x` in 0..=1.
pub fn ease(tf: &TimingFunction, x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    match *tf {
        TimingFunction::CubicBezier(x1, y1, x2, y2) => bezier(x1, y1, x2, y2, x),
        TimingFunction::Steps(n, start) => {
            let n = n.max(1) as f32;
            let step = if start {
                (x * n).floor() + 1.0
            } else {
                (x * n).floor()
            };
            (step / n).min(1.0)
        }
    }
}

/// An animation's progress through its current iteration (0..=1, direction applied) at
/// `elapsed` seconds since it started, or `None` when it has no effect (before the delay
/// without backwards fill, after the end without forwards fill).
pub fn progress(a: &Animation, elapsed: f32) -> Option<f32> {
    let fill = a.fill_mode.as_str();
    let t = elapsed - a.delay;
    let iterations = if a.iterations.is_finite() {
        a.iterations.max(0.0)
    } else {
        f32::INFINITY
    };
    let directed = |iter: f32, p: f32| {
        let odd = (iter as u64) % 2 == 1;
        match a.direction.as_str() {
            "reverse" => 1.0 - p,
            "alternate" if odd => 1.0 - p,
            "alternate-reverse" if !odd => 1.0 - p,
            _ => p,
        }
    };
    if t < 0.0 {
        return matches!(fill, "backwards" | "both").then(|| directed(0.0, 0.0));
    }
    if a.duration <= 0.0 {
        return matches!(fill, "forwards" | "both")
            .then(|| directed((iterations - 1.0).max(0.0), 1.0));
    }
    let done = t / a.duration;
    if done >= iterations {
        if !matches!(fill, "forwards" | "both") {
            return None;
        }
        let last = (iterations - 1.0).max(0.0).floor();
        let frac = iterations - iterations.floor();
        let p = if frac == 0.0 { 1.0 } else { frac };
        return Some(directed(last, p));
    }
    Some(directed(done.floor(), done.fract()))
}

/// Whether the animation has finished for good (finite iterations, past the end).
pub fn finished(a: &Animation, elapsed: f32) -> bool {
    a.iterations.is_finite() && elapsed - a.delay >= a.duration.max(0.0) * a.iterations.max(0.0)
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn mix_color(a: Rgba, b: Rgba, t: f32) -> Rgba {
    // Premultiplied, like CSS, so fading to transparent doesn't flash black.
    let (pa, pb) = (a.a, b.a);
    let alpha = mix(pa, pb, t);
    let ch = |x: f32, y: f32| {
        if alpha <= 0.0 {
            0.0
        } else {
            mix(x * pa, y * pb, t) / alpha
        }
    };
    Rgba {
        r: ch(a.r, b.r),
        g: ch(a.g, b.g),
        b: ch(a.b, b.b),
        a: alpha,
    }
}

fn mix_sides(a: &Sides, b: &Sides, t: f32) -> Sides {
    Sides {
        top: mix(a.top, b.top, t),
        right: mix(a.right, b.right, t),
        bottom: mix(a.bottom, b.bottom, t),
        left: mix(a.left, b.left, t),
    }
}

/// The style `t` of the way from `a` to `b`.
pub fn interpolate(a: &ComputedStyle, b: &ComputedStyle, t: f32) -> ComputedStyle {
    let mut s = if t < 0.5 { a.clone() } else { b.clone() };
    s.color = mix_color(a.color, b.color, t);
    s.background_color = mix_color(a.background_color, b.background_color, t);
    s.opacity = mix(a.opacity, b.opacity, t);
    for i in 0..4 {
        s.border_color[i] = mix_color(a.border_color[i], b.border_color[i], t);
    }
    s.outline_color = mix_color(a.outline_color, b.outline_color, t);
    s.outline_width = mix(a.outline_width, b.outline_width, t);
    s.margin = mix_sides(&a.margin, &b.margin, t);
    s.padding = mix_sides(&a.padding, &b.padding, t);
    s.border_width = mix_sides(&a.border_width, &b.border_width, t);
    s.min_width = mix(a.min_width, b.min_width, t);
    s.min_height = mix(a.min_height, b.min_height, t);
    s.font_size = mix(a.font_size, b.font_size, t);
    s
}

/// Only the properties a transition covers move from `from` toward `to`; the rest are `to`'s.
/// Returns the longest duration + delay involved, in seconds (0: nothing transitions).
pub fn transition_span(from: &ComputedStyle, to: &ComputedStyle) -> f32 {
    let changed: Vec<&str> = [
        ("color", from.color != to.color),
        (
            "background-color",
            from.background_color != to.background_color,
        ),
        ("background", from.background_color != to.background_color),
        ("opacity", from.opacity != to.opacity),
        ("border-color", from.border_color != to.border_color),
        ("margin", from.margin != to.margin),
        ("padding", from.padding != to.padding),
        ("border-width", from.border_width != to.border_width),
        ("min-width", from.min_width != to.min_width),
        ("min-height", from.min_height != to.min_height),
        ("font-size", from.font_size != to.font_size),
        ("outline-color", from.outline_color != to.outline_color),
    ]
    .into_iter()
    .filter(|(_, c)| *c)
    .map(|(p, _)| p)
    .collect();
    changed
        .iter()
        .filter_map(|p| to.transition_for(p))
        .map(|t| t.duration + t.delay.max(0.0))
        .fold(0.0, f32::max)
}

/// A running transition from `from` to `to`.
#[derive(Debug, Clone, PartialEq)]
pub struct Running {
    pub from: ComputedStyle,
    pub to: ComputedStyle,
}

impl Running {
    /// The style `elapsed` seconds in. Each covered property follows its own transition's
    /// duration, delay and timing; uncovered ones are `to`'s already.
    pub fn at(&self, elapsed: f32) -> ComputedStyle {
        let p = |prop: &str| -> f32 {
            match self.to.transition_for(prop) {
                Some(t) if t.duration > 0.0 => ease(&t.timing, (elapsed - t.delay) / t.duration),
                _ => 1.0,
            }
        };
        let mut s = self.to.clone();
        let (a, b) = (&self.from, &self.to);
        s.color = mix_color(a.color, b.color, p("color"));
        let bg = p("background-color").min(p("background"));
        s.background_color = mix_color(a.background_color, b.background_color, bg);
        s.opacity = mix(a.opacity, b.opacity, p("opacity"));
        let bc = p("border-color");
        for i in 0..4 {
            s.border_color[i] = mix_color(a.border_color[i], b.border_color[i], bc);
        }
        s.outline_color = mix_color(a.outline_color, b.outline_color, p("outline-color"));
        s.margin = mix_sides(&a.margin, &b.margin, p("margin"));
        s.padding = mix_sides(&a.padding, &b.padding, p("padding"));
        s.border_width = mix_sides(&a.border_width, &b.border_width, p("border-width"));
        s.min_width = mix(a.min_width, b.min_width, p("min-width"));
        s.min_height = mix(a.min_height, b.min_height, p("min-height"));
        s.font_size = mix(a.font_size, b.font_size, p("font-size"));
        s
    }
}

/// Whether two styles differ in anything that affects layout (relayout vs repaint).
pub fn layout_differs(a: &ComputedStyle, b: &ComputedStyle) -> bool {
    a.margin != b.margin
        || a.padding != b.padding
        || a.border_width != b.border_width
        || a.min_width != b.min_width
        || a.min_height != b.min_height
        || a.font_size != b.font_size
}

impl Styler {
    /// `base` animated by `anim` at raw iteration progress `p` (from [`progress`]).
    pub fn keyframe_style(
        &self,
        base: &ComputedStyle,
        parent: Option<&ComputedStyle>,
        anim: &Animation,
        p: f32,
    ) -> Option<ComputedStyle> {
        let frames = self.keyframes(&anim.name)?;
        // Implicit 0% and 100% keyframes are the base style.
        let mut stops: Vec<(f32, ComputedStyle)> = frames
            .iter()
            .map(|k| {
                (
                    k.offset,
                    self.with_declarations(base, parent, &k.declarations),
                )
            })
            .collect();
        stops.sort_by(|a, b| a.0.total_cmp(&b.0));
        if stops.first().is_none_or(|s| s.0 > 0.0) {
            stops.insert(0, (0.0, base.clone()));
        }
        if stops.last().is_none_or(|s| s.0 < 1.0) {
            stops.push((1.0, base.clone()));
        }
        let i = stops.iter().rposition(|s| s.0 <= p).unwrap_or(0);
        let j = (i + 1).min(stops.len() - 1);
        if i == j {
            return Some(stops[i].1.clone());
        }
        let span = (stops[j].0 - stops[i].0).max(f32::EPSILON);
        let u = ease(&anim.timing, (p - stops[i].0) / span);
        let mut s = interpolate(&stops[i].1, &stops[j].1, u);
        s.transitions = base.transitions.clone();
        s.animations = base.animations.clone();
        Some(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::StyleTree;
    use crate::{ColorScheme, Stylesheet};

    fn anim(css: &str) -> (Styler, ComputedStyle) {
        let styler = Styler::new(Stylesheet::parse(css, None), ColorScheme::Dark);
        let mut t = StyleTree::new();
        let n = t.add_root("label");
        t.set_id(n, Some("battery"));
        let mut styles = vec![];
        styler.restyle(&mut t, &mut styles);
        (styler, styles[n].clone().unwrap())
    }

    #[test]
    fn timing_functions() {
        assert!((ease(&TimingFunction::LINEAR, 0.3) - 0.3).abs() < 1e-4);
        assert!((ease(&TimingFunction::EASE, 0.5) - 0.8024).abs() < 0.01);
        let steps = TimingFunction::Steps(2, false);
        assert_eq!(
            [0.0, 0.49, 0.5, 0.99, 1.0].map(|x| ease(&steps, x)),
            [0.0, 0.0, 0.5, 0.5, 1.0]
        );
    }

    #[test]
    fn progress_with_direction_and_fill() {
        let (_, s) = anim("#battery { animation: blink 2s linear 1s 3 alternate forwards; }");
        let a = &s.animations[0];
        assert_eq!(progress(a, 0.5), None, "in the delay, no backwards fill");
        assert_eq!(progress(a, 1.5), Some(0.25));
        assert_eq!(
            progress(a, 3.5),
            Some(0.75),
            "second iteration runs backwards"
        );
        assert_eq!(
            progress(a, 10.0),
            Some(1.0),
            "forwards fill holds the last frame"
        );
        assert!(finished(a, 7.0) && !finished(a, 6.9));
        let (_, s) = anim("#battery { animation: blink 1s infinite; }");
        assert_eq!(progress(&s.animations[0], 10.25), Some(0.25));
        assert!(!finished(&s.animations[0], 1e6));
    }

    #[test]
    fn blinking_battery() {
        // The classic waybar example.
        let (styler, base) = anim(
            "#battery { color: white; background-color: black; \
             animation: blink 0.5s steps(12) infinite alternate; }\n\
             @keyframes blink { to { background-color: #ffffff; color: #000000; } }",
        );
        let a = &base.animations[0];
        let start = styler.keyframe_style(&base, None, a, 0.0).unwrap();
        assert_eq!(start.background_color, base.background_color);
        let end = styler.keyframe_style(&base, None, a, 1.0).unwrap();
        assert_eq!(
            end.background_color,
            Rgba {
                r: 1.0,
                g: 1.0,
                b: 1.0,
                a: 1.0
            }
        );
        assert_eq!(end.color.r, 0.0);
        let mid = styler.keyframe_style(&base, None, a, 0.5).unwrap();
        assert!(
            (mid.background_color.r - 0.5).abs() < 0.01,
            "steps(12) at 0.5 = 6/12"
        );
        assert_eq!(mid.animations, base.animations);
    }

    #[test]
    fn transitions_follow_their_own_timing() {
        let (_, a) = anim("#battery { color: black; background-color: black; opacity: 1; transition: background-color 1s linear; }");
        let (_, b) = anim("#battery { color: white; background-color: white; opacity: 0; transition: background-color 1s linear; }");
        assert_eq!(transition_span(&a, &b), 1.0);
        let r = Running {
            from: a.clone(),
            to: b.clone(),
        };
        let half = r.at(0.5);
        assert!((half.background_color.r - 0.5).abs() < 0.01);
        assert_eq!(
            half.color, b.color,
            "color has no transition: it switches at once"
        );
        assert_eq!(half.opacity, 0.0);
        assert_eq!(r.at(2.0).background_color, b.background_color);
        assert!(!layout_differs(&a, &b));
        let (_, c) = anim("#battery { padding: 4px; }");
        assert!(layout_differs(&a, &c));
        assert_eq!(transition_span(&a, &a), 0.0);
    }
}
