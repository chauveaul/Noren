//! The cascade: matching rules, ordering declarations, inheritance, CSS-wide keywords, and
//! resolving specified values (em, currentColor, `@name`) into computed styles. [`Styler`]
//! restyles only dirty nodes of a [`StyleTree`].

use std::collections::HashMap;

use crate::color::{ColorExpr, ColorScope, Rgba};
use crate::properties::*;
use crate::selector::RuleKey;
use crate::stylesheet::{ColorScheme, Stylesheet};
use crate::theme;
use crate::tree::{NodeId, StyleTree};
use crate::values::{ColorStop, Gradient, Image, Length, Shadow, TimingFunction};

/// GTK's default font size (`medium`), in px = points. Matches the macOS menu bar font.
pub const MEDIUM_FONT_SIZE: f32 = 13.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sides {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

impl Sides {
    pub fn horizontal(&self) -> f32 {
        self.left + self.right
    }
    pub fn vertical(&self) -> f32 {
        self.top + self.bottom
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ComputedShadow {
    pub inset: bool,
    pub x: f32,
    pub y: f32,
    pub blur: f32,
    pub spread: f32,
    pub color: Rgba,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ComputedStop {
    pub color: Rgba,
    pub position: Option<Length>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ComputedImage {
    None,
    Url(String),
    IconTheme(String),
    Linear {
        angle: f32,
        stops: Vec<ComputedStop>,
        repeating: bool,
    },
    Radial {
        cx: f32,
        cy: f32,
        circle: bool,
        stops: Vec<ComputedStop>,
        repeating: bool,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Transition {
    pub property: String,
    pub duration: f32,
    pub timing: TimingFunction,
    pub delay: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Animation {
    pub name: String,
    pub duration: f32,
    pub timing: TimingFunction,
    pub delay: f32,
    pub iterations: f32,
    pub direction: String,
    pub fill_mode: String,
    pub paused: bool,
}

/// Computed values for one node. Lengths are in points (= GTK px), except radii and
/// background geometry, which may be percentages of the box and resolve at layout time.
#[derive(Clone, Debug, PartialEq)]
pub struct ComputedStyle {
    pub color: Rgba,
    pub font_family: Vec<String>,
    pub font_size: f32,
    pub font_weight: u16,
    pub font_style: FontStyle,
    pub font_features: Vec<(String, u32)>,
    pub letter_spacing: f32,
    pub text_shadow: Vec<ComputedShadow>,
    pub text_decoration_line: u8,
    pub text_decoration_color: Option<Rgba>,
    pub text_decoration_style: String,
    pub opacity: f32,
    pub background_color: Rgba,
    pub background_image: Vec<ComputedImage>,
    pub background_size: Vec<BgSize>,
    pub background_position: Vec<(Length, Length)>,
    pub background_repeat: Vec<BgRepeat>,
    pub background_clip: BoxArea,
    pub margin: Sides,
    pub padding: Sides,
    pub border_width: Sides,
    pub border_style: [BorderStyle; 4],
    pub border_color: [Rgba; 4],
    /// top-left, top-right, bottom-right, bottom-left; (horizontal, vertical).
    pub border_radius: [(Length, Length); 4],
    pub min_width: f32,
    pub min_height: f32,
    pub box_shadow: Vec<ComputedShadow>,
    pub outline_width: f32,
    pub outline_style: BorderStyle,
    pub outline_color: Rgba,
    pub outline_offset: f32,
    pub transitions: Vec<Transition>,
    pub animations: Vec<Animation>,
    pub icon_effect: String,
    pub icon_shadow: Vec<ComputedShadow>,
    pub icon_transform: Vec<Transform>,
    pub icon_size: Option<f32>,
    pub icon_style: String,
    pub backdrop_blur: f32,
    pub material: Option<String>,
    pub continuous_corners: bool,
    pub cursor: Option<String>,
    // Specified lists kept until `finish()` zips them into `transitions` / `animations`.
    t_props: Vec<String>,
    t_durations: Vec<f32>,
    t_timings: Vec<TimingFunction>,
    t_delays: Vec<f32>,
    a_names: Vec<String>,
    a_durations: Vec<f32>,
    a_timings: Vec<TimingFunction>,
    a_delays: Vec<f32>,
    a_counts: Vec<f32>,
    a_directions: Vec<String>,
    a_fills: Vec<String>,
    a_states: Vec<String>,
}

impl Default for ComputedStyle {
    fn default() -> Self {
        Self::initial()
    }
}

impl ComputedStyle {
    /// CSS initial values.
    pub fn initial() -> Self {
        ComputedStyle {
            color: Rgba::BLACK,
            font_family: vec!["system-ui".into()],
            font_size: MEDIUM_FONT_SIZE,
            font_weight: 400,
            font_style: FontStyle::Normal,
            font_features: vec![],
            letter_spacing: 0.0,
            text_shadow: vec![],
            text_decoration_line: 0,
            text_decoration_color: None,
            text_decoration_style: "solid".into(),
            opacity: 1.0,
            background_color: Rgba::TRANSPARENT,
            background_image: vec![ComputedImage::None],
            background_size: vec![BgSize::Auto],
            background_position: vec![(Length::Percent(0.0), Length::Percent(0.0))],
            background_repeat: vec![BgRepeat::Repeat],
            background_clip: BoxArea::BorderBox,
            margin: Sides::default(),
            padding: Sides::default(),
            border_width: Sides {
                top: 3.0,
                right: 3.0,
                bottom: 3.0,
                left: 3.0,
            },
            border_style: [BorderStyle::None; 4],
            border_color: [Rgba::BLACK; 4],
            border_radius: [(Length::ZERO, Length::ZERO); 4],
            min_width: 0.0,
            min_height: 0.0,
            box_shadow: vec![],
            outline_width: 3.0,
            outline_style: BorderStyle::None,
            outline_color: Rgba::BLACK,
            outline_offset: 0.0,
            transitions: vec![],
            animations: vec![],
            icon_effect: "none".into(),
            icon_shadow: vec![],
            icon_transform: vec![],
            icon_size: None,
            icon_style: "requested".into(),
            backdrop_blur: 0.0,
            material: None,
            continuous_corners: false,
            cursor: None,
            t_props: vec!["all".into()],
            t_durations: vec![0.0],
            t_timings: vec![TimingFunction::EASE],
            t_delays: vec![0.0],
            a_names: vec!["none".into()],
            a_durations: vec![0.0],
            a_timings: vec![TimingFunction::EASE],
            a_delays: vec![0.0],
            a_counts: vec![1.0],
            a_directions: vec!["normal".into()],
            a_fills: vec!["none".into()],
            a_states: vec!["running".into()],
        }
    }

    /// Public fields that differ from [`ComputedStyle::initial`], as `(name, debug value)`.
    /// Used by snapshot tests and `noren doctor`.
    pub fn non_initial(&self) -> Vec<(&'static str, String)> {
        let mut init = Self::initial();
        init.finish();
        let mut out = vec![];
        macro_rules! fields {
            ($($f:ident),* $(,)?) => {$(
                if self.$f != init.$f {
                    out.push((stringify!($f), format!("{:?}", self.$f)));
                }
            )*};
        }
        fields!(
            color,
            font_family,
            font_size,
            font_weight,
            font_style,
            font_features,
            letter_spacing,
            text_shadow,
            text_decoration_line,
            text_decoration_color,
            text_decoration_style,
            opacity,
            background_color,
            background_image,
            background_size,
            background_position,
            background_repeat,
            background_clip,
            margin,
            padding,
            border_width,
            border_style,
            border_color,
            border_radius,
            min_width,
            min_height,
            box_shadow,
            outline_width,
            outline_style,
            outline_color,
            outline_offset,
            transitions,
            animations,
            icon_effect,
            icon_shadow,
            icon_transform,
            icon_size,
            icon_style,
            backdrop_blur,
            material,
            continuous_corners,
            cursor,
        );
        out
    }

    /// True if any border is drawn.
    pub fn has_border(&self) -> bool {
        self.border_width.top
            + self.border_width.right
            + self.border_width.bottom
            + self.border_width.left
            > 0.0
    }

    /// Margin + border + padding on each side.
    pub fn frame(&self) -> Sides {
        Sides {
            top: self.margin.top + self.border_width.top + self.padding.top,
            right: self.margin.right + self.border_width.right + self.padding.right,
            bottom: self.margin.bottom + self.border_width.bottom + self.padding.bottom,
            left: self.margin.left + self.border_width.left + self.padding.left,
        }
    }

    /// The transition for a property, if any (`all` matches everything).
    pub fn transition_for(&self, prop: &str) -> Option<&Transition> {
        self.transitions
            .iter()
            .rev()
            .find(|t| (t.property == prop || t.property == "all") && t.duration > 0.0)
    }

    fn finish(&mut self) {
        // Border/outline widths are 0 when there's no border style (CSS 2.1 §8.5.1).
        let styles = self.border_style;
        for (i, w) in [
            &mut self.border_width.top,
            &mut self.border_width.right,
            &mut self.border_width.bottom,
            &mut self.border_width.left,
        ]
        .into_iter()
        .enumerate()
        {
            if matches!(styles[i], BorderStyle::None | BorderStyle::Hidden) {
                *w = 0.0;
            }
        }
        if matches!(self.outline_style, BorderStyle::None | BorderStyle::Hidden) {
            self.outline_width = 0.0;
        }
        // List-valued properties repeat to the length of the driving list.
        let pick = |v: &[f32], i: usize| v.get(i % v.len().max(1)).copied().unwrap_or(0.0);
        self.transitions = self
            .t_props
            .iter()
            .enumerate()
            .filter(|(_, p)| p.as_str() != "none")
            .map(|(i, p)| Transition {
                property: p.clone(),
                duration: pick(&self.t_durations, i),
                timing: self
                    .t_timings
                    .get(i % self.t_timings.len().max(1))
                    .copied()
                    .unwrap_or(TimingFunction::EASE),
                delay: pick(&self.t_delays, i),
            })
            .filter(|t| t.duration > 0.0 || t.delay > 0.0)
            .collect();
        self.animations = self
            .a_names
            .iter()
            .enumerate()
            .filter(|(_, n)| n.as_str() != "none")
            .map(|(i, n)| {
                let s = |v: &[String], d: &str| {
                    v.get(i % v.len().max(1))
                        .cloned()
                        .unwrap_or_else(|| d.to_string())
                };
                Animation {
                    name: n.clone(),
                    duration: pick(&self.a_durations, i),
                    timing: self
                        .a_timings
                        .get(i % self.a_timings.len().max(1))
                        .copied()
                        .unwrap_or(TimingFunction::EASE),
                    delay: pick(&self.a_delays, i),
                    iterations: self
                        .a_counts
                        .get(i % self.a_counts.len().max(1))
                        .copied()
                        .unwrap_or(1.0),
                    direction: s(&self.a_directions, "normal"),
                    fill_mode: s(&self.a_fills, "none"),
                    paused: s(&self.a_states, "running") == "paused",
                }
            })
            .collect();
    }
}

/// Copy one property's computed value from `src` (inheritance and `initial`).
fn copy_prop(dst: &mut ComputedStyle, src: &ComputedStyle, prop: Prop) {
    use Prop::*;
    macro_rules! c {
        ($($f:ident).+) => { dst.$($f).+ = src.$($f).+.clone() };
    }
    match prop {
        FontSize => c!(font_size),
        Color => c!(color),
        FontFamily => c!(font_family),
        FontWeight => c!(font_weight),
        FontStyle => c!(font_style),
        FontFeatureSettings => c!(font_features),
        LetterSpacing => c!(letter_spacing),
        TextShadow => c!(text_shadow),
        TextDecorationLine => c!(text_decoration_line),
        TextDecorationColor => c!(text_decoration_color),
        TextDecorationStyle => c!(text_decoration_style),
        Opacity => c!(opacity),
        BackgroundColor => c!(background_color),
        BackgroundImage => c!(background_image),
        BackgroundSize => c!(background_size),
        BackgroundPosition => c!(background_position),
        BackgroundRepeat => c!(background_repeat),
        BackgroundClip => c!(background_clip),
        MarginTop => c!(margin.top),
        MarginRight => c!(margin.right),
        MarginBottom => c!(margin.bottom),
        MarginLeft => c!(margin.left),
        PaddingTop => c!(padding.top),
        PaddingRight => c!(padding.right),
        PaddingBottom => c!(padding.bottom),
        PaddingLeft => c!(padding.left),
        BorderTopWidth => c!(border_width.top),
        BorderRightWidth => c!(border_width.right),
        BorderBottomWidth => c!(border_width.bottom),
        BorderLeftWidth => c!(border_width.left),
        BorderTopStyle => dst.border_style[0] = src.border_style[0],
        BorderRightStyle => dst.border_style[1] = src.border_style[1],
        BorderBottomStyle => dst.border_style[2] = src.border_style[2],
        BorderLeftStyle => dst.border_style[3] = src.border_style[3],
        BorderTopColor => dst.border_color[0] = src.border_color[0],
        BorderRightColor => dst.border_color[1] = src.border_color[1],
        BorderBottomColor => dst.border_color[2] = src.border_color[2],
        BorderLeftColor => dst.border_color[3] = src.border_color[3],
        BorderTopLeftRadius => dst.border_radius[0] = src.border_radius[0],
        BorderTopRightRadius => dst.border_radius[1] = src.border_radius[1],
        BorderBottomRightRadius => dst.border_radius[2] = src.border_radius[2],
        BorderBottomLeftRadius => dst.border_radius[3] = src.border_radius[3],
        MinWidth => c!(min_width),
        MinHeight => c!(min_height),
        BoxShadow => c!(box_shadow),
        OutlineWidth => c!(outline_width),
        OutlineStyle => c!(outline_style),
        OutlineColor => c!(outline_color),
        OutlineOffset => c!(outline_offset),
        TransitionProperty => c!(t_props),
        TransitionDuration => c!(t_durations),
        TransitionTimingFunction => c!(t_timings),
        TransitionDelay => c!(t_delays),
        AnimationName => c!(a_names),
        AnimationDuration => c!(a_durations),
        AnimationTimingFunction => c!(a_timings),
        AnimationDelay => c!(a_delays),
        AnimationIterationCount => c!(a_counts),
        AnimationDirection => c!(a_directions),
        AnimationFillMode => c!(a_fills),
        AnimationPlayState => c!(a_states),
        GtkIconEffect => c!(icon_effect),
        GtkIconShadow => c!(icon_shadow),
        GtkIconTransform => c!(icon_transform),
        GtkIconSize => c!(icon_size),
        GtkIconStyle => c!(icon_style),
        NorenBackdropBlur => c!(backdrop_blur),
        NorenMaterial => c!(material),
        NorenCornerCurve => c!(continuous_corners),
        NorenCursor => c!(cursor),
    }
}

/// `@name` lookups: user sheet, then UA sheet, then theme colors.
struct Scope<'a> {
    layers: Vec<&'a HashMap<String, ColorExpr>>,
}

impl ColorScope for Scope<'_> {
    fn lookup(&self, name: &str) -> Option<&ColorExpr> {
        self.layers.iter().find_map(|l| l.get(name))
    }
}

struct ApplyCx<'a> {
    scope: &'a Scope<'a>,
    parent: &'a ComputedStyle,
    root_font_size: f32,
}

impl ApplyCx<'_> {
    fn color(&self, c: &ColorExpr, current: Rgba) -> Option<Rgba> {
        c.resolve(self.scope, current)
    }

    fn len(&self, l: &Length, font_size: f32) -> f32 {
        l.resolve(font_size, self.root_font_size, 0.0)
    }

    fn shadows(&self, s: &[Shadow], style: &ComputedStyle) -> Vec<ComputedShadow> {
        s.iter()
            .filter_map(|s| {
                Some(ComputedShadow {
                    inset: s.inset,
                    x: self.len(&s.x, style.font_size),
                    y: self.len(&s.y, style.font_size),
                    blur: self.len(&s.blur, style.font_size).max(0.0),
                    spread: self.len(&s.spread, style.font_size),
                    color: self.color(&s.color, style.color)?,
                })
            })
            .collect()
    }

    fn stops(&self, stops: &[ColorStop], current: Rgba) -> Vec<ComputedStop> {
        stops
            .iter()
            .map(|s| ComputedStop {
                color: self.color(&s.color, current).unwrap_or(Rgba::TRANSPARENT),
                position: s.position,
            })
            .collect()
    }

    fn image(&self, i: &Image, current: Rgba) -> ComputedImage {
        match i {
            Image::None => ComputedImage::None,
            Image::Url(u) => ComputedImage::Url(u.clone()),
            Image::IconTheme(n) => ComputedImage::IconTheme(n.clone()),
            Image::Gradient(Gradient::Linear {
                angle,
                stops,
                repeating,
            }) => ComputedImage::Linear {
                angle: *angle,
                stops: self.stops(stops, current),
                repeating: *repeating,
            },
            Image::Gradient(Gradient::Radial {
                cx,
                cy,
                circle,
                stops,
                repeating,
            }) => ComputedImage::Radial {
                cx: *cx,
                cy: *cy,
                circle: *circle,
                stops: self.stops(stops, current),
                repeating: *repeating,
            },
        }
    }

    /// Apply a specified value. Values that can't be resolved (undefined `@name`) are dropped,
    /// leaving the inherited/initial value, like an invalid-at-computed-value-time declaration.
    fn apply(&self, s: &mut ComputedStyle, prop: Prop, v: &Value) {
        use Prop::*;
        let fs = s.font_size;
        let cur = s.color;
        let len = |l: &Length| self.len(l, fs);
        let side = |i: usize| -> usize { i };
        match (prop, v) {
            (FontSize, Value::FontSize(spec)) => {
                let parent = self.parent.font_size;
                s.font_size = match spec {
                    FontSizeSpec::Length(Length::Em(e)) => e * parent,
                    FontSizeSpec::Length(Length::Percent(p)) => p * parent,
                    FontSizeSpec::Length(l) => l.resolve(parent, self.root_font_size, parent),
                    FontSizeSpec::Keyword(k) => MEDIUM_FONT_SIZE * k,
                    FontSizeSpec::Relative(f) => parent * f,
                }
                .max(0.0)
            }
            (Color, Value::Color(c)) => {
                if let Some(c) = self.color(c, self.parent.color) {
                    s.color = c;
                }
            }
            (FontFamily, Value::Families(f)) => s.font_family = f.clone(),
            (FontWeight, Value::FontWeight(w)) => {
                let p = self.parent.font_weight;
                s.font_weight = match w {
                    FontWeightSpec::Absolute(n) => *n,
                    // CSS Fonts 4 relative weights.
                    FontWeightSpec::Bolder => match p {
                        0..=349 => 400,
                        350..=549 => 700,
                        _ => 900,
                    },
                    FontWeightSpec::Lighter => match p {
                        0..=549 => 100,
                        550..=749 => 400,
                        _ => 700,
                    },
                }
            }
            (FontStyle, Value::FontStyle(st)) => s.font_style = *st,
            (FontFeatureSettings, Value::Features(f)) => s.font_features = f.clone(),
            (LetterSpacing, Value::Length(l)) => s.letter_spacing = len(l),
            (TextShadow, Value::Shadows(sh)) => s.text_shadow = self.shadows(sh, s),
            (TextDecorationLine, Value::Decoration(d)) => s.text_decoration_line = *d,
            (TextDecorationColor, Value::OptColor(c)) => {
                s.text_decoration_color = c.as_ref().and_then(|c| self.color(c, cur))
            }
            (TextDecorationStyle, Value::Ident(i)) => s.text_decoration_style = i.clone(),
            (Opacity, Value::Number(n)) => s.opacity = *n,
            (BackgroundColor, Value::Color(c)) => {
                if let Some(c) = self.color(c, cur) {
                    s.background_color = c
                }
            }
            (BackgroundImage, Value::Images(i)) => {
                s.background_image = i.iter().map(|i| self.image(i, cur)).collect()
            }
            (BackgroundSize, Value::BgSizes(v)) => s.background_size = v.clone(),
            (BackgroundPosition, Value::BgPositions(v)) => s.background_position = v.clone(),
            (BackgroundRepeat, Value::BgRepeats(v)) => s.background_repeat = v.clone(),
            (BackgroundClip, Value::Area(a)) => s.background_clip = *a,
            (MarginTop, Value::Length(l)) => s.margin.top = len(l),
            (MarginRight, Value::Length(l)) => s.margin.right = len(l),
            (MarginBottom, Value::Length(l)) => s.margin.bottom = len(l),
            (MarginLeft, Value::Length(l)) => s.margin.left = len(l),
            (PaddingTop, Value::Length(l)) => s.padding.top = len(l).max(0.0),
            (PaddingRight, Value::Length(l)) => s.padding.right = len(l).max(0.0),
            (PaddingBottom, Value::Length(l)) => s.padding.bottom = len(l).max(0.0),
            (PaddingLeft, Value::Length(l)) => s.padding.left = len(l).max(0.0),
            (BorderTopWidth, Value::Length(l)) => s.border_width.top = len(l).max(0.0),
            (BorderRightWidth, Value::Length(l)) => s.border_width.right = len(l).max(0.0),
            (BorderBottomWidth, Value::Length(l)) => s.border_width.bottom = len(l).max(0.0),
            (BorderLeftWidth, Value::Length(l)) => s.border_width.left = len(l).max(0.0),
            (BorderTopStyle, Value::BorderStyle(b)) => s.border_style[side(0)] = *b,
            (BorderRightStyle, Value::BorderStyle(b)) => s.border_style[side(1)] = *b,
            (BorderBottomStyle, Value::BorderStyle(b)) => s.border_style[side(2)] = *b,
            (BorderLeftStyle, Value::BorderStyle(b)) => s.border_style[side(3)] = *b,
            (
                BorderTopColor | BorderRightColor | BorderBottomColor | BorderLeftColor,
                Value::Color(c),
            ) => {
                let i = match prop {
                    BorderTopColor => 0,
                    BorderRightColor => 1,
                    BorderBottomColor => 2,
                    _ => 3,
                };
                if let Some(c) = self.color(c, cur) {
                    s.border_color[i] = c;
                }
            }
            (
                BorderTopLeftRadius
                | BorderTopRightRadius
                | BorderBottomRightRadius
                | BorderBottomLeftRadius,
                Value::Radius(h, v),
            ) => {
                let i = match prop {
                    BorderTopLeftRadius => 0,
                    BorderTopRightRadius => 1,
                    BorderBottomRightRadius => 2,
                    _ => 3,
                };
                // Keep percentages; resolve em/rem now.
                let r = |l: &Length| match l {
                    Length::Percent(_) => *l,
                    other => Length::Px(len(other).max(0.0)),
                };
                s.border_radius[i] = (r(h), r(v));
            }
            (MinWidth, Value::Length(l)) => s.min_width = len(l).max(0.0),
            (MinHeight, Value::Length(l)) => s.min_height = len(l).max(0.0),
            (BoxShadow, Value::Shadows(sh)) => s.box_shadow = self.shadows(sh, s),
            (OutlineWidth, Value::Length(l)) => s.outline_width = len(l).max(0.0),
            (OutlineStyle, Value::BorderStyle(b)) => s.outline_style = *b,
            (OutlineColor, Value::Color(c)) => {
                if let Some(c) = self.color(c, cur) {
                    s.outline_color = c
                }
            }
            (OutlineOffset, Value::Length(l)) => s.outline_offset = len(l),
            (TransitionProperty, Value::Idents(v)) => s.t_props = v.clone(),
            (TransitionDuration, Value::Times(v)) => s.t_durations = v.clone(),
            (TransitionTimingFunction, Value::Timings(v)) => s.t_timings = v.clone(),
            (TransitionDelay, Value::Times(v)) => s.t_delays = v.clone(),
            (AnimationName, Value::Idents(v)) => s.a_names = v.clone(),
            (AnimationDuration, Value::Times(v)) => s.a_durations = v.clone(),
            (AnimationTimingFunction, Value::Timings(v)) => s.a_timings = v.clone(),
            (AnimationDelay, Value::Times(v)) => s.a_delays = v.clone(),
            (AnimationIterationCount, Value::Counts(v)) => s.a_counts = v.clone(),
            (AnimationDirection, Value::Idents(v)) => s.a_directions = v.clone(),
            (AnimationFillMode, Value::Idents(v)) => s.a_fills = v.clone(),
            (AnimationPlayState, Value::Idents(v)) => s.a_states = v.clone(),
            (GtkIconEffect, Value::Ident(i)) => s.icon_effect = i.clone(),
            (GtkIconShadow, Value::Shadows(sh)) => s.icon_shadow = self.shadows(sh, s),
            (GtkIconTransform, Value::Transforms(t)) => s.icon_transform = t.clone(),
            (GtkIconSize, Value::Length(l)) => s.icon_size = Some(len(l).max(0.0)),
            (GtkIconStyle, Value::Ident(i)) => s.icon_style = i.clone(),
            (NorenBackdropBlur, Value::Length(l)) => s.backdrop_blur = len(l).max(0.0),
            (NorenMaterial, Value::Ident(i)) => s.material = (i != "none").then(|| i.clone()),
            (NorenCornerCurve, Value::Ident(i)) => s.continuous_corners = i == "continuous",
            (NorenCursor, Value::Ident(i)) => s.cursor = Some(i.clone()),
            (p, v) => debug_assert!(false, "value {v:?} doesn't fit {p:?}"),
        }
    }
}

/// Per-sheet index of (rule, selector) pairs keyed by the subject's most selective part.
#[derive(Debug, Default)]
struct Index {
    by_id: HashMap<String, Vec<(u32, u16)>>,
    by_class: HashMap<String, Vec<(u32, u16)>>,
    by_name: HashMap<String, Vec<(u32, u16)>>,
    universal: Vec<(u32, u16)>,
}

impl Index {
    fn build(sheet: &Stylesheet) -> Index {
        let mut ix = Index::default();
        for (ri, rule) in sheet.rules.iter().enumerate() {
            for (si, sel) in rule.selectors.iter().enumerate() {
                let entry = (ri as u32, si as u16);
                match sel.key() {
                    RuleKey::Id(k) => ix.by_id.entry(k.to_string()).or_default().push(entry),
                    RuleKey::Class(k) => ix.by_class.entry(k.to_string()).or_default().push(entry),
                    RuleKey::Name(k) => ix.by_name.entry(k.to_string()).or_default().push(entry),
                    RuleKey::Universal => ix.universal.push(entry),
                }
            }
        }
        ix
    }
}

/// Stylesheets plus the environment they're evaluated in.
pub struct Styler {
    /// Origin order: the built-in user-agent sheet first, then the user's.
    sheets: Vec<(Stylesheet, Index)>,
    pub theme: HashMap<String, ColorExpr>,
    pub scheme: ColorScheme,
    /// Accessibility display settings for `@media (prefers-reduced-motion)` and friends.
    pub prefs: crate::stylesheet::Prefs,
    /// The display the styled bar is on, for `@noren-display`.
    pub display: Option<String>,
}

/// Built-in defaults standing in for GTK's Adwaita theme, so an empty `style.css` looks like
/// waybar with no stylesheet.
pub const USER_AGENT_CSS: &str = include_str!("ua.css");

impl Styler {
    pub fn new(user: Stylesheet, scheme: ColorScheme) -> Styler {
        let ua = Stylesheet::parse(USER_AGENT_CSS, None);
        debug_assert!(
            ua.diagnostics_at_least(crate::Severity::Warning)
                .next()
                .is_none(),
            "{:?}",
            ua.diagnostics
        );
        let mut s = Styler {
            sheets: vec![],
            theme: theme::defaults(scheme),
            scheme,
            prefs: Default::default(),
            display: None,
        };
        for sheet in [ua, user] {
            let ix = Index::build(&sheet);
            s.sheets.push((sheet, ix));
        }
        s
    }

    pub fn user_sheet(&self) -> &Stylesheet {
        &self.sheets[1].0
    }

    /// Swap in a newly parsed user stylesheet (hot reload). Callers restyle everything after.
    pub fn set_user_sheet(&mut self, sheet: Stylesheet) {
        let ix = Index::build(&sheet);
        self.sheets[1] = (sheet, ix);
    }

    /// Hot reload with keep-last-good (NORE-154). A sheet with any `error` diagnostic is likely
    /// a half-saved edit, so it is rejected, the current sheet stays live, and its diagnostics
    /// are returned for the user. Warnings don't block a reload. The swap itself is a single
    /// assignment, so there is no window where a half-built sheet is in use. On `Ok`, callers
    /// mark the tree dirty and restyle.
    pub fn try_reload(&mut self, sheet: Stylesheet) -> Result<(), Vec<crate::Diagnostic>> {
        let errors: Vec<_> = sheet
            .diagnostics_at_least(crate::Severity::Error)
            .cloned()
            .collect();
        if !errors.is_empty() {
            return Err(errors);
        }
        self.set_user_sheet(sheet);
        Ok(())
    }

    pub fn has_sibling_combinators(&self) -> bool {
        self.sheets.iter().any(|(s, _)| s.has_sibling_combinators)
    }

    /// Keyframes by name (user sheet wins).
    pub fn keyframes(&self, name: &str) -> Option<&[crate::stylesheet::Keyframe]> {
        self.sheets
            .iter()
            .rev()
            .find_map(|(s, _)| s.keyframes.get(name).map(Vec::as_slice))
    }

    /// Compute one node's style given its parent's computed style.
    pub fn compute(
        &self,
        tree: &StyleTree,
        node: NodeId,
        parent: Option<&ComputedStyle>,
    ) -> ComputedStyle {
        let initial = ComputedStyle::initial();
        let parent_style = parent.unwrap_or(&initial);

        // 1. Matching rules: (important-agnostic) sort key = (origin, specificity, order).
        let n = tree.node(node);
        let mut matched: Vec<(usize, u32, u32, u32)> = vec![]; // (origin, spec, order, rule)
        for (origin, (sheet, ix)) in self.sheets.iter().enumerate() {
            let mut candidates: Vec<(u32, u16)> = ix.universal.clone();
            if let Some(id) = &n.id {
                candidates.extend(ix.by_id.get(id).into_iter().flatten());
            }
            for c in &n.classes {
                candidates.extend(ix.by_class.get(c).into_iter().flatten());
            }
            candidates.extend(ix.by_name.get(&n.name).into_iter().flatten());
            let mut best: HashMap<u32, u32> = HashMap::new();
            for (ri, si) in candidates {
                let rule = &sheet.rules[ri as usize];
                if !rule
                    .condition
                    .applies_with(self.scheme, self.prefs, self.display.as_deref())
                {
                    continue;
                }
                let sel = &rule.selectors[si as usize];
                if sel.matches(tree, node) {
                    let e = best.entry(ri).or_insert(0);
                    *e = (*e).max(sel.specificity);
                }
            }
            for (ri, spec) in best {
                matched.push((origin, spec, sheet.rules[ri as usize].order, ri));
            }
        }
        matched.sort_by_key(|&(o, s, ord, _)| (o, s, ord));

        // 2. Winning declaration per property: normal, then !important on top.
        let mut winners: Vec<Option<&DeclValue>> = vec![None; Prop::ALL.len()];
        let wide_values = [
            DeclValue::Wide(Wide::Inherit),
            DeclValue::Wide(Wide::Initial),
            DeclValue::Wide(Wide::Unset),
        ];
        let wide_ref = |w: Wide| match w {
            Wide::Inherit => &wide_values[0],
            Wide::Initial => &wide_values[1],
            Wide::Unset => &wide_values[2],
        };
        for important in [false, true] {
            for &(origin, _, _, ri) in &matched {
                let rule = &self.sheets[origin].0.rules[ri as usize];
                if let Some((w, imp)) = rule.all {
                    if imp == important {
                        winners
                            .iter_mut()
                            .for_each(|slot| *slot = Some(wide_ref(w)));
                    }
                }
                for d in rule
                    .declarations
                    .iter()
                    .filter(|d| d.important == important)
                {
                    winners[prop_index(d.prop)] = Some(&d.value);
                }
            }
        }

        // 3. Start from initial values with inherited properties taken from the parent.
        let mut style = initial.clone();
        for &p in Prop::ALL {
            if p.inherited() {
                copy_prop(&mut style, parent_style, p);
            }
        }
        let scope = Scope {
            layers: self
                .sheets
                .iter()
                .rev()
                .map(|(s, _)| &s.defines)
                .chain(std::iter::once(&self.theme))
                .collect(),
        };
        let cx = ApplyCx {
            scope: &scope,
            parent: parent_style,
            root_font_size: MEDIUM_FONT_SIZE,
        };
        // Prop::ALL lists font-size and color first, so later values can use em and currentColor.
        for &p in Prop::ALL {
            match winners[prop_index(p)] {
                None => {}
                Some(DeclValue::Wide(Wide::Inherit)) => copy_prop(&mut style, parent_style, p),
                Some(DeclValue::Wide(Wide::Initial)) => copy_prop(&mut style, &initial, p),
                Some(DeclValue::Wide(Wide::Unset)) => copy_prop(
                    &mut style,
                    if p.inherited() {
                        parent_style
                    } else {
                        &initial
                    },
                    p,
                ),
                Some(DeclValue::Value(v)) => cx.apply(&mut style, p, v),
            }
        }
        style.finish();
        style
    }

    /// `base` with `declarations` applied on top (a keyframe's), for animations (NORE-190).
    pub fn with_declarations(
        &self,
        base: &ComputedStyle,
        parent: Option<&ComputedStyle>,
        declarations: &[crate::properties::Declaration],
    ) -> ComputedStyle {
        let initial = ComputedStyle::initial();
        let parent_style = parent.unwrap_or(&initial);
        let scope = Scope {
            layers: self
                .sheets
                .iter()
                .rev()
                .map(|(s, _)| &s.defines)
                .chain(std::iter::once(&self.theme))
                .collect(),
        };
        let cx = ApplyCx {
            scope: &scope,
            parent: parent_style,
            root_font_size: MEDIUM_FONT_SIZE,
        };
        let mut style = base.clone();
        for &p in Prop::ALL {
            for d in declarations.iter().filter(|d| d.prop == p) {
                match &d.value {
                    DeclValue::Value(v) => cx.apply(&mut style, p, v),
                    DeclValue::Wide(Wide::Inherit) => copy_prop(&mut style, parent_style, p),
                    DeclValue::Wide(_) => copy_prop(&mut style, &initial, p),
                }
            }
        }
        // Keep the base's transitions and animations: keyframes don't animate those.
        style.finish();
        style.transitions = base.transitions.clone();
        style.animations = base.animations.clone();
        style
    }

    /// Restyle every dirty node (parents first), clearing dirty flags. Returns the nodes whose
    /// computed style changed. `styles` is indexed by `NodeId`.
    pub fn restyle(
        &self,
        tree: &mut StyleTree,
        styles: &mut Vec<Option<ComputedStyle>>,
    ) -> Vec<NodeId> {
        tree.sibling_sensitive = self.has_sibling_combinators();
        let mut changed = vec![];
        for node in tree.preorder() {
            if !tree.is_dirty(node) {
                continue;
            }
            if styles.len() <= node {
                styles.resize(node + 1, None);
            }
            let parent = tree
                .parent(node)
                .and_then(|p| styles.get(p).cloned().flatten());
            let new = self.compute(tree, node, parent.as_ref());
            if styles[node].as_ref() != Some(&new) {
                // Children inherit: if this node changed, they must be recomputed too.
                for &c in tree.children(node).to_vec().iter() {
                    tree.mark_dirty(c);
                }
                styles[node] = Some(new);
                changed.push(node);
            }
            tree.clear_dirty(node);
        }
        changed
    }
}

fn prop_index(p: Prop) -> usize {
    // Prop::ALL is in declaration order, so the discriminant is the index.
    p as usize
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::state;

    fn bar() -> (StyleTree, NodeId, NodeId, NodeId, NodeId) {
        let mut t = StyleTree::new();
        let w = t.add_root("window");
        t.set_id(w, Some("waybar"));
        let main = t.append(w, "box");
        let left = t.append(main, "box");
        t.set_classes(left, &["modules-left"]);
        let clock = t.append(left, "label");
        t.set_id(clock, Some("clock"));
        t.set_classes(clock, &["module"]);
        let bat = t.append(left, "label");
        t.set_id(bat, Some("battery"));
        t.set_classes(bat, &["module", "warning"]);
        (t, w, left, clock, bat)
    }

    fn styles(css: &str) -> (StyleTree, Vec<Option<ComputedStyle>>, [NodeId; 4], Styler) {
        let sheet = Stylesheet::parse(css, None);
        assert!(
            sheet
                .diagnostics_at_least(crate::Severity::Warning)
                .next()
                .is_none(),
            "{:?}",
            sheet.diagnostics
        );
        let styler = Styler::new(sheet, ColorScheme::Dark);
        let (mut t, w, left, clock, bat) = bar();
        let mut s = vec![];
        styler.restyle(&mut t, &mut s);
        (t, s, [w, left, clock, bat], styler)
    }

    #[test]
    fn cascade_inheritance_and_specificity() {
        let (_, s, [w, _, clock, bat], _) = styles(
            "@define-color fg #cdd6f4;\n\
             * { font-family: \"Hack Nerd Font\"; font-size: 14px; }\n\
             window#waybar { color: @fg; background-color: rgba(30, 30, 46, 0.9); }\n\
             #battery.warning { color: #f9e2af; }\n\
             .module { color: red; padding: 0 0.5em; }\n\
             label { color: blue !important; }\n\
             #clock { font-weight: bold; border-bottom: 2px solid currentColor; }",
        );
        let w = s[w].as_ref().unwrap();
        assert_eq!(w.color.to_hex(), "#cdd6f4");
        let clock = s[clock].as_ref().unwrap();
        assert_eq!(
            clock.color.to_hex(),
            "#0000ff",
            "!important beats specificity"
        );
        assert_eq!(clock.font_family, ["Hack Nerd Font"]);
        assert_eq!(clock.font_weight, 700);
        assert_eq!(clock.padding.left, 7.0, "0.5em at 14px");
        assert_eq!(clock.border_width.bottom, 2.0);
        assert_eq!(clock.border_width.top, 0.0, "no style → no width");
        assert_eq!(clock.border_color[2].to_hex(), "#0000ff", "currentColor");
        let bat = s[bat].as_ref().unwrap();
        assert_eq!(
            bat.background_color,
            Rgba::TRANSPARENT,
            "background is not inherited"
        );
    }

    #[test]
    fn wide_keywords() {
        let (_, s, [_, left, clock, _], _) = styles(
            "window { color: #111; padding: 4px; }\n\
             .modules-left { color: #222; padding: inherit; }\n\
             #clock { color: initial; padding: unset; }",
        );
        let left = s[left].as_ref().unwrap();
        assert_eq!(
            left.padding.top, 0.0,
            "box's parent (main box) has no padding"
        );
        let clock = s[clock].as_ref().unwrap();
        assert_eq!(clock.color, Rgba::BLACK);
        assert_eq!(clock.padding.top, 0.0);
    }

    #[test]
    fn incremental_restyle() {
        let (mut t, mut s, [_, _, clock, bat], styler) = styles(
            "#clock:hover { background-color: #fff; }\n#battery.critical { color: red; }\nlabel { transition: background-color 200ms ease; }",
        );
        assert!(styler.restyle(&mut t, &mut s).is_empty(), "nothing dirty");
        t.set_state(clock, state::HOVER, true);
        let changed = styler.restyle(&mut t, &mut s);
        assert_eq!(changed, vec![clock]);
        assert_eq!(s[clock].as_ref().unwrap().background_color, Rgba::WHITE);
        let tr = s[clock]
            .as_ref()
            .unwrap()
            .transition_for("background-color")
            .unwrap();
        assert_eq!(tr.duration, 0.2);
        t.add_class(bat, "critical");
        assert_eq!(styler.restyle(&mut t, &mut s), vec![bat]);
    }

    #[test]
    fn media_and_display_conditions() {
        let sheet = Stylesheet::parse(
            "#clock { color: #000 }\n@media (prefers-color-scheme: light) { #clock { color: #fff } }\n\
             @noren-display \"DELL\" { #clock { font-size: 20px } }",
            None,
        );
        let (mut t, _, _, clock, _) = bar();
        let mut styler = Styler::new(sheet, ColorScheme::Dark);
        let dark = styler.compute(&t, clock, None);
        assert_eq!(dark.color, Rgba::BLACK);
        styler.scheme = ColorScheme::Light;
        styler.display = Some("DELL".into());
        t.mark_all_dirty();
        let light = styler.compute(&t, clock, None);
        assert_eq!(light.color, Rgba::WHITE);
        assert_eq!(light.font_size, 20.0);
    }

    #[test]
    fn hot_reload_keeps_last_good() {
        let (mut t, mut s, [_, _, clock, _], mut styler) = styles("#clock { color: #111111; }");
        let half_saved = Stylesheet::parse(
            "#clock { color: #222222; }\n#battery { color: rgba(1, 2",
            None,
        );
        let errs = styler.try_reload(half_saved).unwrap_err();
        assert!(!errs.is_empty());
        t.mark_all_dirty();
        styler.restyle(&mut t, &mut s);
        assert_eq!(
            s[clock].as_ref().unwrap().color.to_hex(),
            "#111111",
            "old sheet still live"
        );
        let fixed = Stylesheet::parse("#clock { color: #222222; width: 4px; }", None);
        styler
            .try_reload(fixed)
            .expect("warnings don't block a reload");
        t.mark_all_dirty();
        assert_eq!(styler.restyle(&mut t, &mut s), vec![clock]);
        assert_eq!(s[clock].as_ref().unwrap().color.to_hex(), "#222222");
    }

    #[test]
    fn theme_colors_and_animation() {
        let (_, s, [_, _, clock, _], styler) = styles(
            "#clock { color: @theme_selected_bg_color; animation: blink 1s steps(2) infinite; }\n\
             @keyframes blink { to { opacity: 0 } }",
        );
        let clock = s[clock].as_ref().unwrap();
        assert_eq!(clock.color.to_hex(), "#15539e");
        assert_eq!(clock.animations.len(), 1);
        assert_eq!(clock.animations[0].iterations, f32::INFINITY);
        assert!(styler.keyframes("blink").is_some());
    }
}
