//! Properties: parsing declarations into longhands (shorthands expanded), the CSS-wide
//! keywords, and the policy for properties GTK 3 or noren don't support.

use cssparser::{Parser, Token};

use crate::color::{parse_color, ColorExpr};
use crate::error::{custom, PResult};
use crate::values::*;

/// Every longhand noren computes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Prop {
    // Early properties: other values depend on them (em lengths, currentColor).
    FontSize,
    Color,
    FontFamily,
    FontWeight,
    FontStyle,
    FontFeatureSettings,
    LetterSpacing,
    TextShadow,
    TextDecorationLine,
    TextDecorationColor,
    TextDecorationStyle,
    Opacity,
    BackgroundColor,
    BackgroundImage,
    BackgroundSize,
    BackgroundPosition,
    BackgroundRepeat,
    BackgroundClip,
    MarginTop,
    MarginRight,
    MarginBottom,
    MarginLeft,
    PaddingTop,
    PaddingRight,
    PaddingBottom,
    PaddingLeft,
    BorderTopWidth,
    BorderRightWidth,
    BorderBottomWidth,
    BorderLeftWidth,
    BorderTopStyle,
    BorderRightStyle,
    BorderBottomStyle,
    BorderLeftStyle,
    BorderTopColor,
    BorderRightColor,
    BorderBottomColor,
    BorderLeftColor,
    BorderTopLeftRadius,
    BorderTopRightRadius,
    BorderBottomRightRadius,
    BorderBottomLeftRadius,
    MinWidth,
    MinHeight,
    BoxShadow,
    OutlineWidth,
    OutlineStyle,
    OutlineColor,
    OutlineOffset,
    TransitionProperty,
    TransitionDuration,
    TransitionTimingFunction,
    TransitionDelay,
    AnimationName,
    AnimationDuration,
    AnimationTimingFunction,
    AnimationDelay,
    AnimationIterationCount,
    AnimationDirection,
    AnimationFillMode,
    AnimationPlayState,
    GtkIconEffect,
    GtkIconShadow,
    GtkIconTransform,
    GtkIconSize,
    GtkIconStyle,
    NorenBackdropBlur,
    NorenMaterial,
    NorenCornerCurve,
    NorenCursor,
}

impl Prop {
    /// Inherited properties take the parent's computed value when not set.
    pub fn inherited(self) -> bool {
        use Prop::*;
        matches!(
            self,
            Color
                | FontFamily
                | FontSize
                | FontWeight
                | FontStyle
                | FontFeatureSettings
                | LetterSpacing
                | TextShadow
                | GtkIconEffect
                | GtkIconShadow
                | GtkIconStyle
                | GtkIconSize
                | NorenCursor
        )
    }

    /// The CSS name (for transitions and diagnostics).
    pub fn css_name(self) -> &'static str {
        use Prop::*;
        match self {
            FontSize => "font-size",
            Color => "color",
            FontFamily => "font-family",
            FontWeight => "font-weight",
            FontStyle => "font-style",
            FontFeatureSettings => "font-feature-settings",
            LetterSpacing => "letter-spacing",
            TextShadow => "text-shadow",
            TextDecorationLine => "text-decoration-line",
            TextDecorationColor => "text-decoration-color",
            TextDecorationStyle => "text-decoration-style",
            Opacity => "opacity",
            BackgroundColor => "background-color",
            BackgroundImage => "background-image",
            BackgroundSize => "background-size",
            BackgroundPosition => "background-position",
            BackgroundRepeat => "background-repeat",
            BackgroundClip => "background-clip",
            MarginTop => "margin-top",
            MarginRight => "margin-right",
            MarginBottom => "margin-bottom",
            MarginLeft => "margin-left",
            PaddingTop => "padding-top",
            PaddingRight => "padding-right",
            PaddingBottom => "padding-bottom",
            PaddingLeft => "padding-left",
            BorderTopWidth => "border-top-width",
            BorderRightWidth => "border-right-width",
            BorderBottomWidth => "border-bottom-width",
            BorderLeftWidth => "border-left-width",
            BorderTopStyle => "border-top-style",
            BorderRightStyle => "border-right-style",
            BorderBottomStyle => "border-bottom-style",
            BorderLeftStyle => "border-left-style",
            BorderTopColor => "border-top-color",
            BorderRightColor => "border-right-color",
            BorderBottomColor => "border-bottom-color",
            BorderLeftColor => "border-left-color",
            BorderTopLeftRadius => "border-top-left-radius",
            BorderTopRightRadius => "border-top-right-radius",
            BorderBottomRightRadius => "border-bottom-right-radius",
            BorderBottomLeftRadius => "border-bottom-left-radius",
            MinWidth => "min-width",
            MinHeight => "min-height",
            BoxShadow => "box-shadow",
            OutlineWidth => "outline-width",
            OutlineStyle => "outline-style",
            OutlineColor => "outline-color",
            OutlineOffset => "outline-offset",
            TransitionProperty => "transition-property",
            TransitionDuration => "transition-duration",
            TransitionTimingFunction => "transition-timing-function",
            TransitionDelay => "transition-delay",
            AnimationName => "animation-name",
            AnimationDuration => "animation-duration",
            AnimationTimingFunction => "animation-timing-function",
            AnimationDelay => "animation-delay",
            AnimationIterationCount => "animation-iteration-count",
            AnimationDirection => "animation-direction",
            AnimationFillMode => "animation-fill-mode",
            AnimationPlayState => "animation-play-state",
            GtkIconEffect => "-gtk-icon-effect",
            GtkIconShadow => "-gtk-icon-shadow",
            GtkIconTransform => "-gtk-icon-transform",
            GtkIconSize => "-gtk-icon-size",
            GtkIconStyle => "-gtk-icon-style",
            NorenBackdropBlur => "-noren-backdrop-blur",
            NorenMaterial => "-noren-material",
            NorenCornerCurve => "-noren-corner-curve",
            NorenCursor => "-noren-cursor",
        }
    }

    pub const ALL: &'static [Prop] = &[
        Prop::FontSize,
        Prop::Color,
        Prop::FontFamily,
        Prop::FontWeight,
        Prop::FontStyle,
        Prop::FontFeatureSettings,
        Prop::LetterSpacing,
        Prop::TextShadow,
        Prop::TextDecorationLine,
        Prop::TextDecorationColor,
        Prop::TextDecorationStyle,
        Prop::Opacity,
        Prop::BackgroundColor,
        Prop::BackgroundImage,
        Prop::BackgroundSize,
        Prop::BackgroundPosition,
        Prop::BackgroundRepeat,
        Prop::BackgroundClip,
        Prop::MarginTop,
        Prop::MarginRight,
        Prop::MarginBottom,
        Prop::MarginLeft,
        Prop::PaddingTop,
        Prop::PaddingRight,
        Prop::PaddingBottom,
        Prop::PaddingLeft,
        Prop::BorderTopWidth,
        Prop::BorderRightWidth,
        Prop::BorderBottomWidth,
        Prop::BorderLeftWidth,
        Prop::BorderTopStyle,
        Prop::BorderRightStyle,
        Prop::BorderBottomStyle,
        Prop::BorderLeftStyle,
        Prop::BorderTopColor,
        Prop::BorderRightColor,
        Prop::BorderBottomColor,
        Prop::BorderLeftColor,
        Prop::BorderTopLeftRadius,
        Prop::BorderTopRightRadius,
        Prop::BorderBottomRightRadius,
        Prop::BorderBottomLeftRadius,
        Prop::MinWidth,
        Prop::MinHeight,
        Prop::BoxShadow,
        Prop::OutlineWidth,
        Prop::OutlineStyle,
        Prop::OutlineColor,
        Prop::OutlineOffset,
        Prop::TransitionProperty,
        Prop::TransitionDuration,
        Prop::TransitionTimingFunction,
        Prop::TransitionDelay,
        Prop::AnimationName,
        Prop::AnimationDuration,
        Prop::AnimationTimingFunction,
        Prop::AnimationDelay,
        Prop::AnimationIterationCount,
        Prop::AnimationDirection,
        Prop::AnimationFillMode,
        Prop::AnimationPlayState,
        Prop::GtkIconEffect,
        Prop::GtkIconShadow,
        Prop::GtkIconTransform,
        Prop::GtkIconSize,
        Prop::GtkIconStyle,
        Prop::NorenBackdropBlur,
        Prop::NorenMaterial,
        Prop::NorenCornerCurve,
        Prop::NorenCursor,
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wide {
    Inherit,
    Initial,
    Unset,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BorderStyle {
    None,
    Hidden,
    Solid,
    Dashed,
    Dotted,
    Double,
    Groove,
    Ridge,
    Inset,
    Outset,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BgSize {
    Auto,
    Cover,
    Contain,
    Explicit(Option<Length>, Option<Length>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BgRepeat {
    Repeat,
    NoRepeat,
    RepeatX,
    RepeatY,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoxArea {
    BorderBox,
    PaddingBox,
    ContentBox,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FontSizeSpec {
    Length(Length),
    /// Scale factor relative to `medium` (absolute keywords).
    Keyword(f32),
    /// Factor relative to the parent (`smaller`, `larger`).
    Relative(f32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FontWeightSpec {
    Absolute(u16),
    Bolder,
    Lighter,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FontStyle {
    Normal,
    Italic,
    Oblique,
}

pub mod decoration {
    pub const UNDERLINE: u8 = 1;
    pub const OVERLINE: u8 = 2;
    pub const LINE_THROUGH: u8 = 4;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Transform {
    Scale(f32, f32),
    Rotate(f32),
    Translate(Length, Length),
}

/// A specified (not yet computed) value.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Color(ColorExpr),
    OptColor(Option<ColorExpr>),
    Length(Length),
    Radius(Length, Length),
    BorderStyle(BorderStyle),
    Number(f32),
    Shadows(Vec<Shadow>),
    Images(Vec<Image>),
    BgSizes(Vec<BgSize>),
    BgPositions(Vec<(Length, Length)>),
    BgRepeats(Vec<BgRepeat>),
    Area(BoxArea),
    Families(Vec<String>),
    FontSize(FontSizeSpec),
    FontWeight(FontWeightSpec),
    FontStyle(FontStyle),
    Features(Vec<(String, u32)>),
    Decoration(u8),
    Times(Vec<f32>),
    Timings(Vec<TimingFunction>),
    /// Iteration counts; `infinite` = `f32::INFINITY`.
    Counts(Vec<f32>),
    Idents(Vec<String>),
    Ident(String),
    Transforms(Vec<Transform>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum DeclValue {
    Wide(Wide),
    Value(Value),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Declaration {
    pub prop: Prop,
    pub value: DeclValue,
    pub important: bool,
}

/// What happened to a declaration we didn't turn into longhands.
#[derive(Debug, PartialEq)]
pub enum Unsupported {
    /// Known GTK-only property with no effect in noren; ignored without a warning.
    Silent,
    /// Valid CSS that GTK 3 (and so waybar) doesn't support either.
    NotGtk,
    /// Not a property at all.
    Unknown,
}

/// The result of parsing one `name: value` pair.
pub enum Parsed {
    Longhands(Vec<(Prop, DeclValue)>),
    /// `all: initial | inherit | unset`.
    All(Wide),
    Unsupported(Unsupported),
}

/// Valid GTK properties noren accepts and ignores without a warning (Info diagnostic).
pub const SILENT: &[&str] = &[
    "caret-color",
    "-gtk-secondary-caret-color",
    "-gtk-outline-radius",
    "-gtk-outline-top-left-radius",
    "-gtk-outline-top-right-radius",
    "-gtk-outline-bottom-left-radius",
    "-gtk-outline-bottom-right-radius",
    "-gtk-key-bindings",
    "-gtk-dpi",
    "-gtk-icon-palette",
    "-gtk-icon-filter",
    "icon-shadow",
    "background-origin",
    "background-attachment",
    "background-blend-mode",
    "outline-radius",
    "-webkit-font-smoothing",
    "-moz-osx-font-smoothing",
    "text-rendering",
    "font-variant",
    "font-stretch",
    "text-decoration-skip-ink",
    "will-change",
];

/// Web CSS properties GTK 3 doesn't have either; waybar ignores them with a warning, so does noren.
pub const NOT_GTK: &[&str] = &[
    "width",
    "height",
    "max-width",
    "max-height",
    "display",
    "position",
    "top",
    "left",
    "right",
    "bottom",
    "z-index",
    "float",
    "overflow",
    "text-align",
    "vertical-align",
    "line-height",
    "white-space",
    "cursor",
    "visibility",
    "filter",
    "transform",
    "content",
    "align-items",
    "justify-content",
    "flex",
    "gap",
    "box-sizing",
    "text-transform",
    "word-spacing",
    "pointer-events",
    "user-select",
];

/// Parse the value of `name` (already lowercased). The caller handles `!important`.
pub fn parse_property<'i>(name: &str, input: &mut Parser<'i>) -> PResult<Parsed> {
    use Prop::*;
    // CSS-wide keywords apply to every property, shorthands included.
    if let Ok(w) = input.try_parse(parse_wide) {
        if name == "all" {
            return Ok(Parsed::All(w));
        }
        return Ok(match longhands_of(name) {
            Some(props) => {
                Parsed::Longhands(props.iter().map(|&p| (p, DeclValue::Wide(w))).collect())
            }
            None => Parsed::Unsupported(classify_unsupported(name)),
        });
    }
    let v = |p: Prop, v: Value| (p, DeclValue::Value(v));
    let one = |p: Prop, val: Value| Ok(Parsed::Longhands(vec![v(p, val)]));
    match name {
        "color" => one(Color, Value::Color(parse_color(input)?)),
        "background-color" => one(BackgroundColor, Value::Color(parse_color(input)?)),
        "background-image" => one(
            BackgroundImage,
            Value::Images(input.parse_comma_separated(parse_image)?),
        ),
        "background-size" => one(
            BackgroundSize,
            Value::BgSizes(input.parse_comma_separated(parse_bg_size)?),
        ),
        "background-position" => one(
            BackgroundPosition,
            Value::BgPositions(input.parse_comma_separated(parse_bg_position)?),
        ),
        "background-repeat" => one(
            BackgroundRepeat,
            Value::BgRepeats(input.parse_comma_separated(parse_repeat)?),
        ),
        "background-clip" => one(BackgroundClip, Value::Area(parse_area(input)?)),
        "background" => parse_background(input),
        "opacity" => one(
            Opacity,
            Value::Number(parse_number_or_percent(input)?.clamp(0.0, 1.0)),
        ),
        "margin" => four(
            input,
            [MarginTop, MarginRight, MarginBottom, MarginLeft],
            |i| Ok(Value::Length(parse_absolute_length(i)?)),
        ),
        "padding" => four(
            input,
            [PaddingTop, PaddingRight, PaddingBottom, PaddingLeft],
            |i| Ok(Value::Length(parse_absolute_length(i)?)),
        ),
        "margin-top" => one(MarginTop, Value::Length(parse_absolute_length(input)?)),
        "margin-right" => one(MarginRight, Value::Length(parse_absolute_length(input)?)),
        "margin-bottom" => one(MarginBottom, Value::Length(parse_absolute_length(input)?)),
        "margin-left" => one(MarginLeft, Value::Length(parse_absolute_length(input)?)),
        "padding-top" => one(PaddingTop, Value::Length(parse_absolute_length(input)?)),
        "padding-right" => one(PaddingRight, Value::Length(parse_absolute_length(input)?)),
        "padding-bottom" => one(PaddingBottom, Value::Length(parse_absolute_length(input)?)),
        "padding-left" => one(PaddingLeft, Value::Length(parse_absolute_length(input)?)),
        "border-width" => four(input, BORDER_WIDTHS, |i| {
            Ok(Value::Length(parse_border_width(i)?))
        }),
        "border-style" => four(input, BORDER_STYLES, |i| {
            Ok(Value::BorderStyle(parse_border_style(i)?))
        }),
        "border-color" => four(input, BORDER_COLORS, |i| Ok(Value::Color(parse_color(i)?))),
        "border-top-width" => one(BorderTopWidth, Value::Length(parse_border_width(input)?)),
        "border-right-width" => one(BorderRightWidth, Value::Length(parse_border_width(input)?)),
        "border-bottom-width" => one(BorderBottomWidth, Value::Length(parse_border_width(input)?)),
        "border-left-width" => one(BorderLeftWidth, Value::Length(parse_border_width(input)?)),
        "border-top-style" => one(
            BorderTopStyle,
            Value::BorderStyle(parse_border_style(input)?),
        ),
        "border-right-style" => one(
            BorderRightStyle,
            Value::BorderStyle(parse_border_style(input)?),
        ),
        "border-bottom-style" => one(
            BorderBottomStyle,
            Value::BorderStyle(parse_border_style(input)?),
        ),
        "border-left-style" => one(
            BorderLeftStyle,
            Value::BorderStyle(parse_border_style(input)?),
        ),
        "border-top-color" => one(BorderTopColor, Value::Color(parse_color(input)?)),
        "border-right-color" => one(BorderRightColor, Value::Color(parse_color(input)?)),
        "border-bottom-color" => one(BorderBottomColor, Value::Color(parse_color(input)?)),
        "border-left-color" => one(BorderLeftColor, Value::Color(parse_color(input)?)),
        "border" => parse_border_side(input, &[0, 1, 2, 3]),
        "border-top" => parse_border_side(input, &[0]),
        "border-right" => parse_border_side(input, &[1]),
        "border-bottom" => parse_border_side(input, &[2]),
        "border-left" => parse_border_side(input, &[3]),
        "border-radius" => parse_border_radius(input),
        "border-top-left-radius" => one(BorderTopLeftRadius, parse_corner(input)?),
        "border-top-right-radius" => one(BorderTopRightRadius, parse_corner(input)?),
        "border-bottom-right-radius" => one(BorderBottomRightRadius, parse_corner(input)?),
        "border-bottom-left-radius" => one(BorderBottomLeftRadius, parse_corner(input)?),
        "min-width" => one(MinWidth, Value::Length(parse_absolute_length(input)?)),
        "min-height" => one(MinHeight, Value::Length(parse_absolute_length(input)?)),
        "box-shadow" => one(BoxShadow, Value::Shadows(parse_shadows(input, true)?)),
        "text-shadow" => one(TextShadow, Value::Shadows(parse_shadows(input, false)?)),
        "-gtk-icon-shadow" => one(GtkIconShadow, Value::Shadows(parse_shadows(input, false)?)),
        "outline" => parse_outline(input),
        "outline-width" => one(OutlineWidth, Value::Length(parse_border_width(input)?)),
        "outline-style" => one(OutlineStyle, Value::BorderStyle(parse_border_style(input)?)),
        "outline-color" => one(OutlineColor, Value::Color(parse_color(input)?)),
        "outline-offset" => one(OutlineOffset, Value::Length(parse_absolute_length(input)?)),
        "font-family" => one(FontFamily, Value::Families(parse_families(input)?)),
        "font-size" => one(FontSize, Value::FontSize(parse_font_size(input)?)),
        "font-weight" => one(FontWeight, Value::FontWeight(parse_font_weight(input)?)),
        "font-style" => one(FontStyle, Value::FontStyle(parse_font_style(input)?)),
        "font" => parse_font(input),
        "font-feature-settings" => {
            one(FontFeatureSettings, Value::Features(parse_features(input)?))
        }
        "letter-spacing" => {
            let l = if input
                .try_parse(|i| i.expect_ident_matching("normal"))
                .is_ok()
            {
                Length::ZERO
            } else {
                parse_absolute_length(input)?
            };
            one(LetterSpacing, Value::Length(l))
        }
        "text-decoration" => parse_text_decoration(input),
        "text-decoration-line" => one(
            TextDecorationLine,
            Value::Decoration(parse_decoration_line(input)?),
        ),
        "text-decoration-color" => one(
            TextDecorationColor,
            Value::OptColor(Some(parse_color(input)?)),
        ),
        "text-decoration-style" => one(
            TextDecorationStyle,
            Value::Ident(parse_ident_in(
                input,
                &["solid", "double", "wavy", "dotted", "dashed"],
            )?),
        ),
        "transition" => parse_transition(input),
        "transition-property" => one(
            TransitionProperty,
            Value::Idents(
                input.parse_comma_separated(|i| Ok(i.expect_ident()?.to_ascii_lowercase()))?,
            ),
        ),
        "transition-duration" => one(
            TransitionDuration,
            Value::Times(input.parse_comma_separated(parse_time)?),
        ),
        "transition-timing-function" => one(
            TransitionTimingFunction,
            Value::Timings(input.parse_comma_separated(parse_timing_function)?),
        ),
        "transition-delay" => one(
            TransitionDelay,
            Value::Times(input.parse_comma_separated(parse_time)?),
        ),
        "animation" => parse_animation(input),
        "animation-name" => one(
            AnimationName,
            Value::Idents(
                input.parse_comma_separated(|i| Ok(i.expect_ident_or_string()?.to_string()))?,
            ),
        ),
        "animation-duration" => one(
            AnimationDuration,
            Value::Times(input.parse_comma_separated(parse_time)?),
        ),
        "animation-timing-function" => one(
            AnimationTimingFunction,
            Value::Timings(input.parse_comma_separated(parse_timing_function)?),
        ),
        "animation-delay" => one(
            AnimationDelay,
            Value::Times(input.parse_comma_separated(parse_time)?),
        ),
        "animation-iteration-count" => one(
            AnimationIterationCount,
            Value::Counts(input.parse_comma_separated(parse_iteration_count)?),
        ),
        "animation-direction" => one(
            AnimationDirection,
            Value::Idents(input.parse_comma_separated(|i| parse_ident_in(i, DIRECTIONS))?),
        ),
        "animation-fill-mode" => one(
            AnimationFillMode,
            Value::Idents(input.parse_comma_separated(|i| parse_ident_in(i, FILL_MODES))?),
        ),
        "animation-play-state" => one(
            AnimationPlayState,
            Value::Idents(
                input.parse_comma_separated(|i| parse_ident_in(i, &["running", "paused"]))?,
            ),
        ),
        "-gtk-icon-effect" => one(
            GtkIconEffect,
            Value::Ident(parse_ident_in(input, &["none", "dim", "highlight"])?),
        ),
        "-gtk-icon-style" => one(
            GtkIconStyle,
            Value::Ident(parse_ident_in(
                input,
                &["requested", "regular", "symbolic"],
            )?),
        ),
        "-gtk-icon-size" => one(GtkIconSize, Value::Length(parse_absolute_length(input)?)),
        "-gtk-icon-transform" => one(
            GtkIconTransform,
            Value::Transforms(parse_transforms(input)?),
        ),
        "-noren-backdrop-blur" => one(
            NorenBackdropBlur,
            Value::Length(parse_absolute_length(input)?),
        ),
        "-noren-material" => one(
            NorenMaterial,
            Value::Ident(input.expect_ident()?.to_ascii_lowercase()),
        ),
        "-noren-corner-curve" => one(
            NorenCornerCurve,
            Value::Ident(parse_ident_in(input, &["circular", "continuous"])?),
        ),
        "-noren-cursor" => one(
            NorenCursor,
            Value::Ident(input.expect_ident()?.to_ascii_lowercase()),
        ),
        // Standard spelling of the blur extension (ADR-002): only `blur(<length>)` / `none`.
        "backdrop-filter" | "-webkit-backdrop-filter" => {
            if input.try_parse(|i| i.expect_ident_matching("none")).is_ok() {
                return one(NorenBackdropBlur, Value::Length(Length::ZERO));
            }
            input.expect_function_matching("blur")?;
            let l = input.parse_nested_block(parse_absolute_length)?;
            one(NorenBackdropBlur, Value::Length(l))
        }
        other => {
            // Consume the value so the caller doesn't report a second error.
            while input.next().is_ok() {}
            Ok(Parsed::Unsupported(classify_unsupported(other)))
        }
    }
}

fn classify_unsupported(name: &str) -> Unsupported {
    if SILENT.contains(&name)
        || name.starts_with("-gtkwidget-")
        || name.starts_with("-gtk-")
        || name.starts_with("-webkit-")
        || name.starts_with("-moz-")
    {
        Unsupported::Silent
    } else if NOT_GTK.contains(&name)
        || name.starts_with("flex-")
        || name.starts_with("grid")
        || name.starts_with("max-")
    {
        Unsupported::NotGtk
    } else {
        Unsupported::Unknown
    }
}

const BORDER_WIDTHS: [Prop; 4] = [
    Prop::BorderTopWidth,
    Prop::BorderRightWidth,
    Prop::BorderBottomWidth,
    Prop::BorderLeftWidth,
];
const BORDER_STYLES: [Prop; 4] = [
    Prop::BorderTopStyle,
    Prop::BorderRightStyle,
    Prop::BorderBottomStyle,
    Prop::BorderLeftStyle,
];
const BORDER_COLORS: [Prop; 4] = [
    Prop::BorderTopColor,
    Prop::BorderRightColor,
    Prop::BorderBottomColor,
    Prop::BorderLeftColor,
];
const RADII: [Prop; 4] = [
    Prop::BorderTopLeftRadius,
    Prop::BorderTopRightRadius,
    Prop::BorderBottomRightRadius,
    Prop::BorderBottomLeftRadius,
];
const DIRECTIONS: &[&str] = &["normal", "reverse", "alternate", "alternate-reverse"];
const FILL_MODES: &[&str] = &["none", "forwards", "backwards", "both"];

/// The longhands a (shorthand) name expands to, for CSS-wide keywords.
fn longhands_of(name: &str) -> Option<Vec<Prop>> {
    use Prop::*;
    let v: Vec<Prop> = match name {
        "margin" => vec![MarginTop, MarginRight, MarginBottom, MarginLeft],
        "padding" => vec![PaddingTop, PaddingRight, PaddingBottom, PaddingLeft],
        "border-width" => BORDER_WIDTHS.to_vec(),
        "border-style" => BORDER_STYLES.to_vec(),
        "border-color" => BORDER_COLORS.to_vec(),
        "border-radius" => RADII.to_vec(),
        "border" => [BORDER_WIDTHS, BORDER_STYLES, BORDER_COLORS].concat(),
        "border-top" => vec![BorderTopWidth, BorderTopStyle, BorderTopColor],
        "border-right" => vec![BorderRightWidth, BorderRightStyle, BorderRightColor],
        "border-bottom" => vec![BorderBottomWidth, BorderBottomStyle, BorderBottomColor],
        "border-left" => vec![BorderLeftWidth, BorderLeftStyle, BorderLeftColor],
        "background" => vec![
            BackgroundColor,
            BackgroundImage,
            BackgroundSize,
            BackgroundPosition,
            BackgroundRepeat,
            BackgroundClip,
        ],
        "outline" => vec![OutlineWidth, OutlineStyle, OutlineColor],
        "font" => vec![FontStyle, FontWeight, FontSize, FontFamily],
        "text-decoration" => vec![TextDecorationLine, TextDecorationColor, TextDecorationStyle],
        "transition" => vec![
            TransitionProperty,
            TransitionDuration,
            TransitionTimingFunction,
            TransitionDelay,
        ],
        "animation" => vec![
            AnimationName,
            AnimationDuration,
            AnimationTimingFunction,
            AnimationDelay,
            AnimationIterationCount,
            AnimationDirection,
            AnimationFillMode,
            AnimationPlayState,
        ],
        "backdrop-filter" | "-webkit-backdrop-filter" => vec![NorenBackdropBlur],
        _ => {
            return Prop::ALL
                .iter()
                .copied()
                .find(|p| p.css_name() == name)
                .map(|p| vec![p])
        }
    };
    Some(v)
}

fn parse_wide<'i>(input: &mut Parser<'i>) -> PResult<Wide> {
    let location = input.current_source_location();
    let w = match input.expect_ident()?.to_ascii_lowercase().as_str() {
        "inherit" => Wide::Inherit,
        "initial" => Wide::Initial,
        "unset" => Wide::Unset,
        _ => return Err(custom(location, "not a CSS-wide keyword")),
    };
    input.expect_exhausted()?;
    Ok(w)
}

/// 1–4 values → top, right, bottom, left.
fn four<'i>(
    input: &mut Parser<'i>,
    props: [Prop; 4],
    mut item: impl FnMut(&mut Parser<'i>) -> PResult<Value>,
) -> PResult<Parsed> {
    let mut vals = Vec::new();
    while !input.is_exhausted() && vals.len() < 4 {
        vals.push(item(input)?);
    }
    input.expect_exhausted()?;
    let (t, r, b, l) = match vals.len() {
        1 => (0, 0, 0, 0),
        2 => (0, 1, 0, 1),
        3 => (0, 1, 2, 1),
        4 => (0, 1, 2, 3),
        _ => return Err(input.new_error_for_next_token()),
    };
    Ok(Parsed::Longhands(
        [(props[0], t), (props[1], r), (props[2], b), (props[3], l)]
            .into_iter()
            .map(|(p, i)| (p, DeclValue::Value(vals[i].clone())))
            .collect(),
    ))
}

fn parse_number_or_percent<'i>(input: &mut Parser<'i>) -> PResult<f32> {
    let location = input.current_source_location();
    match *input.next()? {
        Token::Number { value, .. } => Ok(value),
        Token::Percentage { unit_value, .. } => Ok(unit_value),
        ref t => Err(custom(location, format!("expected a number, found {t:?}"))),
    }
}

fn parse_ident_in<'i>(input: &mut Parser<'i>, allowed: &[&str]) -> PResult<String> {
    let location = input.current_source_location();
    let id = input.expect_ident()?.to_ascii_lowercase();
    if allowed.contains(&id.as_str()) {
        Ok(id)
    } else {
        Err(custom(
            location,
            format!(
                "unexpected `{id}` (expected one of: {})",
                allowed.join(", ")
            ),
        ))
    }
}

fn parse_border_width<'i>(input: &mut Parser<'i>) -> PResult<Length> {
    if let Ok(k) = input.try_parse(|i| parse_ident_in(i, &["thin", "medium", "thick"])) {
        return Ok(Length::Px(match k.as_str() {
            "thin" => 1.0,
            "medium" => 3.0,
            _ => 5.0,
        }));
    }
    parse_absolute_length(input)
}

fn parse_border_style<'i>(input: &mut Parser<'i>) -> PResult<BorderStyle> {
    let location = input.current_source_location();
    Ok(match input.expect_ident()?.to_ascii_lowercase().as_str() {
        "none" => BorderStyle::None,
        "hidden" => BorderStyle::Hidden,
        "solid" => BorderStyle::Solid,
        "dashed" => BorderStyle::Dashed,
        "dotted" => BorderStyle::Dotted,
        "double" => BorderStyle::Double,
        "groove" => BorderStyle::Groove,
        "ridge" => BorderStyle::Ridge,
        "inset" => BorderStyle::Inset,
        "outset" => BorderStyle::Outset,
        s => return Err(custom(location, format!("unknown border style `{s}`"))),
    })
}

/// `border`, `border-top` etc: width, style and color in any order. Omitted parts reset.
fn parse_border_side<'i>(input: &mut Parser<'i>, sides: &[usize]) -> PResult<Parsed> {
    let (mut width, mut style, mut color) = (None, None, None);
    while !input.is_exhausted() {
        if width.is_none() {
            if let Ok(w) = input.try_parse(parse_border_width) {
                width = Some(w);
                continue;
            }
        }
        if style.is_none() {
            if let Ok(s) = input.try_parse(parse_border_style) {
                style = Some(s);
                continue;
            }
        }
        if color.is_none() {
            if let Ok(c) = input.try_parse(parse_color) {
                color = Some(c);
                continue;
            }
        }
        return Err(input.new_error_for_next_token());
    }
    let mut out = Vec::new();
    for &s in sides {
        out.push((
            BORDER_WIDTHS[s],
            DeclValue::Value(Value::Length(width.unwrap_or(Length::Px(3.0)))),
        ));
        out.push((
            BORDER_STYLES[s],
            DeclValue::Value(Value::BorderStyle(style.unwrap_or(BorderStyle::None))),
        ));
        out.push((
            BORDER_COLORS[s],
            DeclValue::Value(Value::Color(
                color.clone().unwrap_or(ColorExpr::CurrentColor),
            )),
        ));
    }
    Ok(Parsed::Longhands(out))
}

fn parse_corner<'i>(input: &mut Parser<'i>) -> PResult<Value> {
    let h = parse_length(input)?;
    let v = input.try_parse(parse_length).unwrap_or(h);
    Ok(Value::Radius(h, v))
}

/// `border-radius: 1–4 values [ / 1–4 values ]`.
fn parse_border_radius<'i>(input: &mut Parser<'i>) -> PResult<Parsed> {
    let mut h = Vec::new();
    while h.len() < 4 {
        match input.try_parse(parse_length) {
            Ok(l) => h.push(l),
            Err(_) => break,
        }
    }
    if h.is_empty() {
        return Err(input.new_error_for_next_token());
    }
    let mut v = Vec::new();
    if input.try_parse(|i| i.expect_delim('/')).is_ok() {
        while v.len() < 4 {
            match input.try_parse(parse_length) {
                Ok(l) => v.push(l),
                Err(_) => break,
            }
        }
    }
    input.expect_exhausted()?;
    let expand = |vals: &[Length]| -> [Length; 4] {
        match vals.len() {
            1 => [vals[0]; 4],
            2 => [vals[0], vals[1], vals[0], vals[1]],
            3 => [vals[0], vals[1], vals[2], vals[1]],
            _ => [vals[0], vals[1], vals[2], vals[3]],
        }
    };
    let hh = expand(&h);
    let vv = if v.is_empty() { hh } else { expand(&v) };
    Ok(Parsed::Longhands(
        (0..4)
            .map(|i| (RADII[i], DeclValue::Value(Value::Radius(hh[i], vv[i]))))
            .collect(),
    ))
}

fn parse_outline<'i>(input: &mut Parser<'i>) -> PResult<Parsed> {
    let Parsed::Longhands(border) = parse_border_side(input, &[0])? else {
        unreachable!()
    };
    let map = |p: Prop| match p {
        Prop::BorderTopWidth => Prop::OutlineWidth,
        Prop::BorderTopStyle => Prop::OutlineStyle,
        _ => Prop::OutlineColor,
    };
    Ok(Parsed::Longhands(
        border.into_iter().map(|(p, v)| (map(p), v)).collect(),
    ))
}

fn parse_bg_size<'i>(input: &mut Parser<'i>) -> PResult<BgSize> {
    if input
        .try_parse(|i| i.expect_ident_matching("cover"))
        .is_ok()
    {
        return Ok(BgSize::Cover);
    }
    if input
        .try_parse(|i| i.expect_ident_matching("contain"))
        .is_ok()
    {
        return Ok(BgSize::Contain);
    }
    let one = |i: &mut Parser<'i>| -> PResult<Option<Length>> {
        if i.try_parse(|i| i.expect_ident_matching("auto")).is_ok() {
            Ok(None)
        } else {
            Ok(Some(parse_length(i)?))
        }
    };
    let w = one(input)?;
    let h = input.try_parse(one).unwrap_or(None);
    Ok(if w.is_none() && h.is_none() {
        BgSize::Auto
    } else {
        BgSize::Explicit(w, h)
    })
}

fn parse_bg_position<'i>(input: &mut Parser<'i>) -> PResult<(Length, Length)> {
    let mut x = None;
    let mut y = None;
    for _ in 0..2 {
        let state = input.state();
        match input.next() {
            Ok(Token::Ident(id)) => match id.to_ascii_lowercase().as_str() {
                "left" => x = Some(Length::Percent(0.0)),
                "right" => x = Some(Length::Percent(1.0)),
                "top" => y = Some(Length::Percent(0.0)),
                "bottom" => y = Some(Length::Percent(1.0)),
                "center" => {
                    if x.is_none() {
                        x = Some(Length::Percent(0.5))
                    } else {
                        y = Some(Length::Percent(0.5))
                    }
                }
                _ => {
                    input.reset(&state);
                    break;
                }
            },
            Ok(_) => {
                input.reset(&state);
                match input.try_parse(parse_length) {
                    Ok(l) => {
                        if x.is_none() {
                            x = Some(l)
                        } else {
                            y = Some(l)
                        }
                    }
                    Err(_) => break,
                }
            }
            Err(_) => {
                input.reset(&state);
                break;
            }
        }
    }
    if x.is_none() && y.is_none() {
        return Err(input.new_error_for_next_token());
    }
    Ok((
        x.unwrap_or(Length::Percent(0.5)),
        y.unwrap_or(Length::Percent(0.5)),
    ))
}

fn parse_repeat<'i>(input: &mut Parser<'i>) -> PResult<BgRepeat> {
    let location = input.current_source_location();
    let a = input.expect_ident()?.to_ascii_lowercase();
    let b = input
        .try_parse(|i| i.expect_ident().map(|s| s.to_ascii_lowercase()))
        .ok();
    Ok(match (a.as_str(), b.as_deref()) {
        ("repeat-x", None) => BgRepeat::RepeatX,
        ("repeat-y", None) => BgRepeat::RepeatY,
        ("no-repeat", None | Some("no-repeat")) => BgRepeat::NoRepeat,
        ("repeat" | "space" | "round", None) => BgRepeat::Repeat,
        ("repeat", Some("no-repeat")) => BgRepeat::RepeatX,
        ("no-repeat", Some("repeat")) => BgRepeat::RepeatY,
        (_, Some(_)) => BgRepeat::Repeat,
        (other, None) => {
            return Err(custom(
                location,
                format!("unknown background-repeat `{other}`"),
            ))
        }
    })
}

fn parse_area<'i>(input: &mut Parser<'i>) -> PResult<BoxArea> {
    Ok(
        match parse_ident_in(input, &["border-box", "padding-box", "content-box"])?.as_str() {
            "border-box" => BoxArea::BorderBox,
            "padding-box" => BoxArea::PaddingBox,
            _ => BoxArea::ContentBox,
        },
    )
}

/// `background` shorthand: layers of image, position[/size], repeat, box; color in the last.
fn parse_background<'i>(input: &mut Parser<'i>) -> PResult<Parsed> {
    let mut images = Vec::new();
    let mut sizes = Vec::new();
    let mut positions = Vec::new();
    let mut repeats = Vec::new();
    let mut color = None;
    let mut clip = None;
    input.parse_comma_separated(|i| {
        let (mut image, mut pos, mut size, mut repeat) = (None, None, None, None);
        while !i.is_exhausted() {
            if image.is_none() {
                if let Ok(img) = i.try_parse(parse_image) {
                    image = Some(img);
                    continue;
                }
            }
            if pos.is_none() {
                if let Ok(p) = i.try_parse(parse_bg_position) {
                    pos = Some(p);
                    if i.try_parse(|i| i.expect_delim('/')).is_ok() {
                        size = Some(parse_bg_size(i)?);
                    }
                    continue;
                }
            }
            if repeat.is_none() {
                if let Ok(r) = i.try_parse(parse_repeat) {
                    repeat = Some(r);
                    continue;
                }
            }
            if let Ok(a) = i.try_parse(parse_area) {
                clip = Some(a);
                continue;
            }
            if i.try_parse(|i| parse_ident_in(i, &["scroll", "fixed", "local"]))
                .is_ok()
            {
                continue;
            }
            if color.is_none() {
                if let Ok(c) = i.try_parse(parse_color) {
                    color = Some(c);
                    continue;
                }
            }
            return Err(i.new_error_for_next_token());
        }
        images.push(image.unwrap_or(Image::None));
        positions.push(pos.unwrap_or((Length::Percent(0.0), Length::Percent(0.0))));
        sizes.push(size.unwrap_or(BgSize::Auto));
        repeats.push(repeat.unwrap_or(BgRepeat::Repeat));
        Ok(())
    })?;
    use Prop::*;
    let v = |p, x| (p, DeclValue::Value(x));
    Ok(Parsed::Longhands(vec![
        v(
            BackgroundColor,
            Value::Color(color.unwrap_or(ColorExpr::Rgba(crate::Rgba::TRANSPARENT))),
        ),
        v(BackgroundImage, Value::Images(images)),
        v(BackgroundSize, Value::BgSizes(sizes)),
        v(BackgroundPosition, Value::BgPositions(positions)),
        v(BackgroundRepeat, Value::BgRepeats(repeats)),
        v(
            BackgroundClip,
            Value::Area(clip.unwrap_or(BoxArea::BorderBox)),
        ),
    ]))
}

fn parse_families<'i>(input: &mut Parser<'i>) -> PResult<Vec<String>> {
    input.parse_comma_separated(|i| {
        if let Ok(s) = i.try_parse(|i| i.expect_string().map(|s| s.to_string())) {
            return Ok(s);
        }
        let mut words = vec![i.expect_ident()?.to_string()];
        while let Ok(w) = i.try_parse(|i| i.expect_ident().map(|s| s.to_string())) {
            words.push(w);
        }
        Ok(words.join(" "))
    })
}

fn parse_font_size<'i>(input: &mut Parser<'i>) -> PResult<FontSizeSpec> {
    if let Ok(k) = input.try_parse(|i| i.expect_ident_cloned()) {
        let location = input.current_source_location();
        return Ok(match k.to_ascii_lowercase().as_str() {
            "xx-small" => FontSizeSpec::Keyword(3.0 / 5.0),
            "x-small" => FontSizeSpec::Keyword(3.0 / 4.0),
            "small" => FontSizeSpec::Keyword(8.0 / 9.0),
            "medium" => FontSizeSpec::Keyword(1.0),
            "large" => FontSizeSpec::Keyword(6.0 / 5.0),
            "x-large" => FontSizeSpec::Keyword(3.0 / 2.0),
            "xx-large" => FontSizeSpec::Keyword(2.0),
            "smaller" => FontSizeSpec::Relative(1.0 / 1.2),
            "larger" => FontSizeSpec::Relative(1.2),
            other => return Err(custom(location, format!("unknown font size `{other}`"))),
        });
    }
    Ok(FontSizeSpec::Length(parse_length(input)?))
}

fn parse_font_weight<'i>(input: &mut Parser<'i>) -> PResult<FontWeightSpec> {
    let location = input.current_source_location();
    match input.next()?.clone() {
        Token::Number { value, .. } if (1.0..=1000.0).contains(&value) => {
            Ok(FontWeightSpec::Absolute(value as u16))
        }
        Token::Ident(id) => Ok(match id.to_ascii_lowercase().as_str() {
            "normal" => FontWeightSpec::Absolute(400),
            "bold" => FontWeightSpec::Absolute(700),
            "bolder" => FontWeightSpec::Bolder,
            "lighter" => FontWeightSpec::Lighter,
            other => return Err(custom(location, format!("unknown font weight `{other}`"))),
        }),
        t => Err(custom(
            location,
            format!("expected a font weight, found {t:?}"),
        )),
    }
}

fn parse_font_style<'i>(input: &mut Parser<'i>) -> PResult<FontStyle> {
    Ok(
        match parse_ident_in(input, &["normal", "italic", "oblique"])?.as_str() {
            "italic" => FontStyle::Italic,
            "oblique" => FontStyle::Oblique,
            _ => FontStyle::Normal,
        },
    )
}

/// `font: [style] [weight] size[/line-height] family, ...`
fn parse_font<'i>(input: &mut Parser<'i>) -> PResult<Parsed> {
    let mut style = FontStyle::Normal;
    let mut weight = FontWeightSpec::Absolute(400);
    loop {
        if let Ok(s) = input.try_parse(parse_font_style) {
            style = s;
            continue;
        }
        if let Ok(w) = input.try_parse(parse_font_weight) {
            weight = w;
            continue;
        }
        // `small-caps`, stretch keywords: accepted and ignored.
        if input
            .try_parse(|i| parse_ident_in(i, &["small-caps", "condensed", "expanded"]))
            .is_ok()
        {
            continue;
        }
        break;
    }
    let size = parse_font_size(input)?;
    if input.try_parse(|i| i.expect_delim('/')).is_ok() {
        let _line_height = input.next()?;
    }
    let families = parse_families(input)?;
    let v = |p, x| (p, DeclValue::Value(x));
    Ok(Parsed::Longhands(vec![
        v(Prop::FontStyle, Value::FontStyle(style)),
        v(Prop::FontWeight, Value::FontWeight(weight)),
        v(Prop::FontSize, Value::FontSize(size)),
        v(Prop::FontFamily, Value::Families(families)),
    ]))
}

fn parse_features<'i>(input: &mut Parser<'i>) -> PResult<Vec<(String, u32)>> {
    if input
        .try_parse(|i| i.expect_ident_matching("normal"))
        .is_ok()
    {
        return Ok(vec![]);
    }
    input.parse_comma_separated(|i| {
        let location = i.current_source_location();
        let tag = i.expect_string()?.to_string();
        if tag.len() != 4 {
            return Err(custom(
                location,
                format!("OpenType feature tags have 4 letters, got \"{tag}\""),
            ));
        }
        let value = if let Ok(n) = i.try_parse(|i| i.expect_integer()) {
            n.max(0) as u32
        } else if let Ok(on) = i.try_parse(|i| parse_ident_in(i, &["on", "off"])) {
            (on == "on") as u32
        } else {
            1
        };
        Ok((tag, value))
    })
}

fn parse_decoration_line<'i>(input: &mut Parser<'i>) -> PResult<u8> {
    let mut flags = 0;
    while let Ok(id) =
        input.try_parse(|i| parse_ident_in(i, &["none", "underline", "overline", "line-through"]))
    {
        flags |= match id.as_str() {
            "underline" => decoration::UNDERLINE,
            "overline" => decoration::OVERLINE,
            "line-through" => decoration::LINE_THROUGH,
            _ => 0,
        };
    }
    Ok(flags)
}

fn parse_text_decoration<'i>(input: &mut Parser<'i>) -> PResult<Parsed> {
    let mut line = 0;
    let mut color = None;
    let mut style = "solid".to_string();
    while !input.is_exhausted() {
        let l = input.try_parse(parse_decoration_line).unwrap_or(0);
        if l != 0 {
            line |= l;
            continue;
        }
        if let Ok(s) =
            input.try_parse(|i| parse_ident_in(i, &["solid", "double", "wavy", "dotted", "dashed"]))
        {
            style = s;
            continue;
        }
        if input.try_parse(|i| i.expect_ident_matching("none")).is_ok() {
            continue;
        }
        color = Some(parse_color(input)?);
    }
    use Prop::*;
    Ok(Parsed::Longhands(vec![
        (
            TextDecorationLine,
            DeclValue::Value(Value::Decoration(line)),
        ),
        (
            TextDecorationColor,
            DeclValue::Value(Value::OptColor(color)),
        ),
        (TextDecorationStyle, DeclValue::Value(Value::Ident(style))),
    ]))
}

fn parse_iteration_count<'i>(input: &mut Parser<'i>) -> PResult<f32> {
    if input
        .try_parse(|i| i.expect_ident_matching("infinite"))
        .is_ok()
    {
        return Ok(f32::INFINITY);
    }
    Ok(input.expect_number()?.max(0.0))
}

/// `transition: [property] [duration] [timing] [delay], ...`
fn parse_transition<'i>(input: &mut Parser<'i>) -> PResult<Parsed> {
    let (mut props, mut durations, mut timings, mut delays) = (vec![], vec![], vec![], vec![]);
    input.parse_comma_separated(|i| {
        let (mut prop, mut timing, mut times) = (None, None, Vec::new());
        while !i.is_exhausted() {
            if let Ok(t) = i.try_parse(parse_time) {
                times.push(t);
                continue;
            }
            if timing.is_none() {
                if let Ok(t) = i.try_parse(parse_timing_function) {
                    timing = Some(t);
                    continue;
                }
            }
            if prop.is_none() {
                if let Ok(p) = i.try_parse(|i| i.expect_ident().map(|s| s.to_ascii_lowercase())) {
                    prop = Some(p);
                    continue;
                }
            }
            return Err(i.new_error_for_next_token());
        }
        props.push(prop.unwrap_or_else(|| "all".into()));
        durations.push(times.first().copied().unwrap_or(0.0));
        delays.push(times.get(1).copied().unwrap_or(0.0));
        timings.push(timing.unwrap_or(TimingFunction::EASE));
        Ok(())
    })?;
    use Prop::*;
    Ok(Parsed::Longhands(vec![
        (TransitionProperty, DeclValue::Value(Value::Idents(props))),
        (
            TransitionDuration,
            DeclValue::Value(Value::Times(durations)),
        ),
        (
            TransitionTimingFunction,
            DeclValue::Value(Value::Timings(timings)),
        ),
        (TransitionDelay, DeclValue::Value(Value::Times(delays))),
    ]))
}

/// `animation: name duration timing delay count direction fill-mode play-state, ...`
fn parse_animation<'i>(input: &mut Parser<'i>) -> PResult<Parsed> {
    let mut names = vec![];
    let mut durations = vec![];
    let mut timings = vec![];
    let mut delays = vec![];
    let mut counts = vec![];
    let mut directions = vec![];
    let mut fills = vec![];
    let mut states = vec![];
    input.parse_comma_separated(|i| {
        let (mut name, mut timing, mut count, mut dir, mut fill, mut state) =
            (None, None, None, None, None, None);
        let mut times = Vec::new();
        while !i.is_exhausted() {
            if let Ok(t) = i.try_parse(parse_time) {
                times.push(t);
                continue;
            }
            if timing.is_none() {
                if let Ok(t) = i.try_parse(parse_timing_function) {
                    timing = Some(t);
                    continue;
                }
            }
            if count.is_none() {
                if let Ok(c) = i.try_parse(parse_iteration_count) {
                    count = Some(c);
                    continue;
                }
            }
            if dir.is_none() {
                if let Ok(d) = i.try_parse(|i| parse_ident_in(i, DIRECTIONS)) {
                    dir = Some(d);
                    continue;
                }
            }
            if fill.is_none() {
                if let Ok(f) = i.try_parse(|i| parse_ident_in(i, FILL_MODES)) {
                    fill = Some(f);
                    continue;
                }
            }
            if state.is_none() {
                if let Ok(s) = i.try_parse(|i| parse_ident_in(i, &["running", "paused"])) {
                    state = Some(s);
                    continue;
                }
            }
            if name.is_none() {
                if let Ok(n) = i.try_parse(|i| i.expect_ident_or_string().map(|s| s.to_string())) {
                    name = Some(n);
                    continue;
                }
            }
            return Err(i.new_error_for_next_token());
        }
        names.push(name.unwrap_or_else(|| "none".into()));
        durations.push(times.first().copied().unwrap_or(0.0));
        delays.push(times.get(1).copied().unwrap_or(0.0));
        timings.push(timing.unwrap_or(TimingFunction::EASE));
        counts.push(count.unwrap_or(1.0));
        directions.push(dir.unwrap_or_else(|| "normal".into()));
        fills.push(fill.unwrap_or_else(|| "none".into()));
        states.push(state.unwrap_or_else(|| "running".into()));
        Ok(())
    })?;
    use Prop::*;
    let v = |p, x| (p, DeclValue::Value(x));
    Ok(Parsed::Longhands(vec![
        v(AnimationName, Value::Idents(names)),
        v(AnimationDuration, Value::Times(durations)),
        v(AnimationTimingFunction, Value::Timings(timings)),
        v(AnimationDelay, Value::Times(delays)),
        v(AnimationIterationCount, Value::Counts(counts)),
        v(AnimationDirection, Value::Idents(directions)),
        v(AnimationFillMode, Value::Idents(fills)),
        v(AnimationPlayState, Value::Idents(states)),
    ]))
}

fn parse_transforms<'i>(input: &mut Parser<'i>) -> PResult<Vec<Transform>> {
    if input.try_parse(|i| i.expect_ident_matching("none")).is_ok() {
        return Ok(vec![]);
    }
    let mut out = Vec::new();
    while !input.is_exhausted() {
        let location = input.current_source_location();
        let f = input.expect_function()?.to_ascii_lowercase();
        out.push(input.parse_nested_block(|i| -> PResult<Transform> {
            Ok(match f.as_str() {
                "scale" => {
                    let x = i.expect_number()?;
                    let y = i.try_parse(|i| -> PResult<f32> {
                        i.expect_comma()?;
                        Ok(i.expect_number()?)
                    });
                    Transform::Scale(x, y.unwrap_or(x))
                }
                "scalex" => Transform::Scale(i.expect_number()?, 1.0),
                "scaley" => Transform::Scale(1.0, i.expect_number()?),
                "rotate" => Transform::Rotate(parse_angle(i)?),
                "translate" => {
                    let x = parse_length(i)?;
                    let y = i
                        .try_parse(|i| -> PResult<Length> {
                            i.expect_comma()?;
                            parse_length(i)
                        })
                        .unwrap_or(Length::ZERO);
                    Transform::Translate(x, y)
                }
                other => {
                    return Err(custom(
                        location,
                        format!("unsupported transform `{other}()`"),
                    ))
                }
            })
        })?);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(name: &str, value: &str) -> Vec<(Prop, DeclValue)> {
        let mut p = Parser::new(value);
        match parse_property(name, &mut p).unwrap_or_else(|e| panic!("{name}: {value}: {e:?}")) {
            Parsed::Longhands(l) => l,
            _ => panic!("{name}: not longhands"),
        }
    }

    fn get(l: &[(Prop, DeclValue)], p: Prop) -> &Value {
        match &l.iter().find(|(q, _)| *q == p).unwrap().1 {
            DeclValue::Value(v) => v,
            w => panic!("{w:?}"),
        }
    }

    #[test]
    fn box_shorthands() {
        let l = parse("margin", "1px 2px 3px");
        assert_eq!(get(&l, Prop::MarginLeft), &Value::Length(Length::Px(2.0)));
        assert_eq!(get(&l, Prop::MarginBottom), &Value::Length(Length::Px(3.0)));
        let l = parse("border", "2px solid #fff");
        assert_eq!(l.len(), 12);
        assert_eq!(
            get(&l, Prop::BorderLeftStyle),
            &Value::BorderStyle(BorderStyle::Solid)
        );
        let l = parse("border-bottom", "3px solid");
        assert_eq!(
            get(&l, Prop::BorderBottomColor),
            &Value::Color(ColorExpr::CurrentColor)
        );
        let l = parse("border-radius", "10px 5px / 2px");
        assert_eq!(
            get(&l, Prop::BorderTopRightRadius),
            &Value::Radius(Length::Px(5.0), Length::Px(2.0))
        );
        assert_eq!(
            get(&l, Prop::BorderBottomLeftRadius),
            &Value::Radius(Length::Px(5.0), Length::Px(2.0))
        );
    }

    #[test]
    fn background_and_font() {
        let l = parse("background", "rgba(0,0,0,.5)");
        assert!(matches!(get(&l, Prop::BackgroundColor), Value::Color(_)));
        assert_eq!(
            get(&l, Prop::BackgroundImage),
            &Value::Images(vec![Image::None])
        );
        let l = parse("background", "url(\"x.png\") center / cover no-repeat #222");
        assert_eq!(
            get(&l, Prop::BackgroundSize),
            &Value::BgSizes(vec![BgSize::Cover])
        );
        assert_eq!(
            get(&l, Prop::BackgroundRepeat),
            &Value::BgRepeats(vec![BgRepeat::NoRepeat])
        );
        let l = parse("font", "bold 13px \"JetBrainsMono Nerd Font\", monospace");
        assert_eq!(
            get(&l, Prop::FontWeight),
            &Value::FontWeight(FontWeightSpec::Absolute(700))
        );
        assert_eq!(
            get(&l, Prop::FontFamily),
            &Value::Families(vec!["JetBrainsMono Nerd Font".into(), "monospace".into()])
        );
        let l = parse("font-family", "Hack Nerd Font, sans-serif");
        assert_eq!(
            get(&l, Prop::FontFamily),
            &Value::Families(vec!["Hack Nerd Font".into(), "sans-serif".into()])
        );
        let l = parse("font-feature-settings", "\"tnum\", \"ss01\" off");
        assert_eq!(
            get(&l, Prop::FontFeatureSettings),
            &Value::Features(vec![("tnum".into(), 1), ("ss01".into(), 0)])
        );
    }

    #[test]
    fn motion() {
        let l = parse(
            "transition",
            "background-color 0.3s ease-in-out, color 200ms",
        );
        assert_eq!(
            get(&l, Prop::TransitionProperty),
            &Value::Idents(vec!["background-color".into(), "color".into()])
        );
        assert_eq!(
            get(&l, Prop::TransitionDuration),
            &Value::Times(vec![0.3, 0.2])
        );
        let l = parse("animation", "blink 0.5s linear infinite alternate");
        assert_eq!(
            get(&l, Prop::AnimationName),
            &Value::Idents(vec!["blink".into()])
        );
        assert_eq!(
            get(&l, Prop::AnimationIterationCount),
            &Value::Counts(vec![f32::INFINITY])
        );
        assert_eq!(
            get(&l, Prop::AnimationDirection),
            &Value::Idents(vec!["alternate".into()])
        );
    }

    #[test]
    fn wide_and_unsupported() {
        let l = parse("padding", "inherit");
        assert_eq!(l.len(), 4);
        assert!(l.iter().all(|(_, v)| *v == DeclValue::Wide(Wide::Inherit)));
        assert!(matches!(
            parse_property("all", &mut Parser::new("unset")),
            Ok(Parsed::All(Wide::Unset))
        ));
        for (name, kind) in [
            ("-gtk-outline-radius", Unsupported::Silent),
            ("width", Unsupported::NotGtk),
            ("colour", Unsupported::Unknown),
        ] {
            match parse_property(name, &mut Parser::new("3px")) {
                Ok(Parsed::Unsupported(k)) => assert_eq!(k, kind, "{name}"),
                _ => panic!("{name}"),
            }
        }
        let l = parse("backdrop-filter", "blur(20px)");
        assert_eq!(
            get(&l, Prop::NorenBackdropBlur),
            &Value::Length(Length::Px(20.0))
        );
    }
}
