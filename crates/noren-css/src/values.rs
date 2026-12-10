//! Specified values: lengths, times, easing, shadows, gradients, images.

use cssparser::{Parser, Token};

use crate::color::{parse_color, ColorExpr};
use crate::error::{custom, PResult};

/// A length as written. GTK 3 treats `px` as logical pixels, which are macOS points; `pt` is
/// 1/72 inch at GTK's 96 dpi (so `12pt` = 16px, as in waybar).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Length {
    Px(f32),
    Em(f32),
    Rem(f32),
    Percent(f32),
}

impl Length {
    pub const ZERO: Length = Length::Px(0.0);

    /// Resolve against the element's font size, the root font size and a percentage basis.
    pub fn resolve(&self, font_size: f32, root_font_size: f32, percent_basis: f32) -> f32 {
        match *self {
            Length::Px(v) => v,
            Length::Em(v) => v * font_size,
            Length::Rem(v) => v * root_font_size,
            Length::Percent(v) => v * percent_basis,
        }
    }
}

pub fn length_from_unit(value: f32, unit: &str) -> Option<Length> {
    Some(match unit.to_ascii_lowercase().as_str() {
        "px" => Length::Px(value),
        "pt" => Length::Px(value * 96.0 / 72.0),
        "pc" => Length::Px(value * 16.0),
        "in" => Length::Px(value * 96.0),
        "cm" => Length::Px(value * 96.0 / 2.54),
        "mm" => Length::Px(value * 96.0 / 25.4),
        "em" => Length::Em(value),
        "ex" => Length::Em(value * 0.5),
        "rem" => Length::Rem(value),
        _ => return None,
    })
}

/// A length; unitless numbers are accepted as px (GTK 3 does, with a deprecation warning).
pub fn parse_length<'i>(input: &mut Parser<'i>) -> PResult<Length> {
    let location = input.current_source_location();
    match *input.next()? {
        Token::Dimension {
            value, ref unit, ..
        } => length_from_unit(value, unit)
            .ok_or_else(|| custom(location, format!("unknown length unit `{unit}`"))),
        Token::Number { value, .. } => Ok(Length::Px(value)),
        Token::Percentage { unit_value, .. } => Ok(Length::Percent(unit_value)),
        ref t => Err(custom(location, format!("expected a length, found {t:?}"))),
    }
}

/// A non-percentage length (most GTK properties reject percentages).
pub fn parse_absolute_length<'i>(input: &mut Parser<'i>) -> PResult<Length> {
    let location = input.current_source_location();
    match parse_length(input)? {
        Length::Percent(_) => Err(custom(location, "percentages are not allowed here")),
        l => Ok(l),
    }
}

/// A duration in seconds.
pub fn parse_time<'i>(input: &mut Parser<'i>) -> PResult<f32> {
    let location = input.current_source_location();
    match *input.next()? {
        Token::Dimension {
            value, ref unit, ..
        } => match unit.to_ascii_lowercase().as_str() {
            "s" => Ok(value),
            "ms" => Ok(value / 1000.0),
            u => Err(custom(location, format!("unknown time unit `{u}`"))),
        },
        Token::Number { value: 0.0, .. } => Ok(0.0),
        ref t => Err(custom(location, format!("expected a time, found {t:?}"))),
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TimingFunction {
    CubicBezier(f32, f32, f32, f32),
    Steps(u32, bool /* jump at start */),
}

impl TimingFunction {
    pub const EASE: TimingFunction = TimingFunction::CubicBezier(0.25, 0.1, 0.25, 1.0);
    pub const LINEAR: TimingFunction = TimingFunction::CubicBezier(0.0, 0.0, 1.0, 1.0);
}

pub fn parse_timing_function<'i>(input: &mut Parser<'i>) -> PResult<TimingFunction> {
    let location = input.current_source_location();
    let t = input.next()?.clone();
    match t {
        Token::Ident(ref i) => Ok(match i.to_ascii_lowercase().as_str() {
            "ease" => TimingFunction::EASE,
            "linear" => TimingFunction::LINEAR,
            "ease-in" => TimingFunction::CubicBezier(0.42, 0.0, 1.0, 1.0),
            "ease-out" => TimingFunction::CubicBezier(0.0, 0.0, 0.58, 1.0),
            "ease-in-out" => TimingFunction::CubicBezier(0.42, 0.0, 0.58, 1.0),
            "step-start" => TimingFunction::Steps(1, true),
            "step-end" => TimingFunction::Steps(1, false),
            other => {
                return Err(custom(
                    location,
                    format!("unknown timing function `{other}`"),
                ))
            }
        }),
        Token::Function(ref f) if f.eq_ignore_ascii_case("cubic-bezier") => input
            .parse_nested_block(|i| {
                let a = i.expect_number()?;
                i.expect_comma()?;
                let b = i.expect_number()?;
                i.expect_comma()?;
                let c = i.expect_number()?;
                i.expect_comma()?;
                let d = i.expect_number()?;
                Ok(TimingFunction::CubicBezier(a, b, c, d))
            }),
        Token::Function(ref f) if f.eq_ignore_ascii_case("steps") => {
            input.parse_nested_block(|i| {
                let n = i.expect_integer()?.max(1) as u32;
                let start = i
                    .try_parse(|i| {
                        i.expect_comma()?;
                        let pos = i.expect_ident()?.to_ascii_lowercase();
                        Ok::<_, cssparser::BasicParseError>(pos == "start" || pos == "jump-start")
                    })
                    .unwrap_or(false);
                Ok(TimingFunction::Steps(n, start))
            })
        }
        t => Err(custom(
            location,
            format!("expected a timing function, found {t:?}"),
        )),
    }
}

/// `box-shadow`, `text-shadow` and `-gtk-icon-shadow` entries.
#[derive(Clone, Debug, PartialEq)]
pub struct Shadow {
    pub inset: bool,
    pub x: Length,
    pub y: Length,
    pub blur: Length,
    pub spread: Length,
    pub color: ColorExpr,
}

/// `none` or a comma-separated list of shadows. `allow_inset_spread` is false for text shadows.
pub fn parse_shadows<'i>(input: &mut Parser<'i>, allow_inset_spread: bool) -> PResult<Vec<Shadow>> {
    if input.try_parse(|i| i.expect_ident_matching("none")).is_ok() {
        return Ok(vec![]);
    }
    input.parse_comma_separated(|input| {
        let location = input.current_source_location();
        let mut inset = false;
        let mut color = None;
        let mut lengths = Vec::new();
        while !input.is_exhausted() {
            if allow_inset_spread
                && input
                    .try_parse(|i| i.expect_ident_matching("inset"))
                    .is_ok()
            {
                inset = true;
            } else if let Ok(l) = input.try_parse(parse_absolute_length) {
                lengths.push(l);
            } else if color.is_none() {
                color = Some(parse_color(input)?);
            } else {
                return Err(input.new_error_for_next_token());
            }
        }
        let max = if allow_inset_spread { 4 } else { 3 };
        if lengths.len() < 2 || lengths.len() > max {
            return Err(custom(
                location,
                format!("a shadow takes 2 to {max} lengths"),
            ));
        }
        let get = |i: usize| lengths.get(i).copied().unwrap_or(Length::ZERO);
        Ok(Shadow {
            inset,
            x: get(0),
            y: get(1),
            blur: get(2),
            spread: get(3),
            color: color.unwrap_or(ColorExpr::CurrentColor),
        })
    })
}

#[derive(Clone, Debug, PartialEq)]
pub struct ColorStop {
    pub color: ColorExpr,
    /// Position along the gradient line, 0..=1; `None` = distribute evenly.
    pub position: Option<Length>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Gradient {
    /// Angle in degrees, CSS convention (0deg = to top, 90deg = to right).
    Linear {
        angle: f32,
        stops: Vec<ColorStop>,
        repeating: bool,
    },
    /// Ellipse centered at (cx, cy) as fractions of the box.
    Radial {
        cx: f32,
        cy: f32,
        circle: bool,
        stops: Vec<ColorStop>,
        repeating: bool,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Image {
    None,
    Url(String),
    Gradient(Gradient),
    /// `-gtk-icontheme("name")`: mapped to an SF Symbol or app icon by the renderer.
    IconTheme(String),
}

pub fn parse_image<'i>(input: &mut Parser<'i>) -> PResult<Image> {
    let location = input.current_source_location();
    if input.try_parse(|i| i.expect_ident_matching("none")).is_ok() {
        return Ok(Image::None);
    }
    if let Ok(url) = input.try_parse(|i| i.expect_url()) {
        return Ok(Image::Url(url.to_string()));
    }
    let name = input.expect_function()?.to_ascii_lowercase();
    match name.as_str() {
        "linear-gradient" | "repeating-linear-gradient" => {
            let repeating = name.starts_with("repeating");
            input.parse_nested_block(|i| parse_linear(i, repeating))
        }
        "radial-gradient" | "repeating-radial-gradient" => {
            let repeating = name.starts_with("repeating");
            input.parse_nested_block(|i| parse_radial(i, repeating))
        }
        "-gtk-gradient" => input.parse_nested_block(parse_gtk_gradient),
        "-gtk-icontheme" => {
            input.parse_nested_block(|i| Ok(Image::IconTheme(i.expect_string()?.to_string())))
        }
        // -gtk-scaled(url(a), url(b@2x)): take the hi-dpi one if present.
        "-gtk-scaled" => input.parse_nested_block(|i| {
            let images = i.parse_comma_separated(parse_image)?;
            Ok(images.into_iter().last().unwrap_or(Image::None))
        }),
        other => Err(custom(
            location,
            format!("unsupported image function `{other}()`"),
        )),
    }
}

fn parse_stops<'i>(input: &mut Parser<'i>) -> PResult<Vec<ColorStop>> {
    let stops = input.parse_comma_separated(|i| {
        let color = parse_color(i)?;
        let position = i.try_parse(parse_length).ok();
        Ok(ColorStop { color, position })
    })?;
    if stops.len() < 2 {
        return Err(custom(
            input.current_source_location(),
            "a gradient needs at least two color stops",
        ));
    }
    Ok(stops)
}

fn parse_linear<'i>(input: &mut Parser<'i>, repeating: bool) -> PResult<Image> {
    let angle = input
        .try_parse(|i| -> PResult<f32> {
            let a = parse_angle(i)?;
            i.expect_comma()?;
            Ok(a)
        })
        .or_else(|_| {
            input.try_parse(|i| -> PResult<f32> {
                i.expect_ident_matching("to")?;
                let mut dx: f32 = 0.0;
                let mut dy: f32 = 0.0;
                while let Ok(side) = i.try_parse(|i| i.expect_ident_cloned()) {
                    match side.to_ascii_lowercase().as_str() {
                        "top" => dy = 1.0,
                        "bottom" => dy = -1.0,
                        "left" => dx = -1.0,
                        "right" => dx = 1.0,
                        _ => return Err(i.new_error_for_next_token()),
                    }
                }
                i.expect_comma()?;
                // atan2 with 0deg = up, clockwise.
                Ok(dx.atan2(dy).to_degrees().rem_euclid(360.0))
            })
        })
        .unwrap_or(180.0);
    let stops = parse_stops(input)?;
    Ok(Image::Gradient(Gradient::Linear {
        angle,
        stops,
        repeating,
    }))
}

fn parse_radial<'i>(input: &mut Parser<'i>, repeating: bool) -> PResult<Image> {
    // Accept and mostly ignore the shape/size/position prelude; keep circle and center.
    let mut circle = false;
    let (mut cx, mut cy) = (0.5, 0.5);
    let _ = input.try_parse(|i| -> PResult<()> {
        let mut any = false;
        loop {
            if let Ok(id) = i.try_parse(|i| i.expect_ident_cloned()) {
                any = true;
                match id.to_ascii_lowercase().as_str() {
                    "circle" => circle = true,
                    "at" => {
                        cx = parse_position_component(i, true).unwrap_or(0.5);
                        cy = i
                            .try_parse(|i| parse_position_component(i, false))
                            .unwrap_or(0.5);
                    }
                    _ => {}
                }
            } else if i.try_parse(parse_length).is_ok() {
                any = true;
            } else {
                break;
            }
        }
        if !any {
            return Err(i.new_error_for_next_token());
        }
        i.expect_comma()?;
        Ok(())
    });
    let stops = parse_stops(input)?;
    Ok(Image::Gradient(Gradient::Radial {
        cx,
        cy,
        circle,
        stops,
        repeating,
    }))
}

fn parse_position_component<'i>(input: &mut Parser<'i>, horizontal: bool) -> PResult<f32> {
    let location = input.current_source_location();
    match input.next()?.clone() {
        Token::Ident(id) => Ok(match (id.to_ascii_lowercase().as_str(), horizontal) {
            ("left", _) | ("top", _) => 0.0,
            ("right", _) | ("bottom", _) => 1.0,
            ("center", _) => 0.5,
            _ => return Err(custom(location, format!("unknown position `{id}`"))),
        }),
        Token::Percentage { unit_value, .. } => Ok(unit_value),
        t => Err(custom(
            location,
            format!("expected a position, found {t:?}"),
        )),
    }
}

/// GTK's legacy `-gtk-gradient(linear, left top, right bottom, from(c), color-stop(f, c), to(c))`.
fn parse_gtk_gradient<'i>(input: &mut Parser<'i>) -> PResult<Image> {
    let kind = input.expect_ident_cloned()?.to_ascii_lowercase();
    input.expect_comma()?;
    let mut points = Vec::new();
    let mut stops = Vec::new();
    for part in input.parse_comma_separated(|i| {
        if let Ok(f) = i.try_parse(|i| i.expect_function().cloned()) {
            let f = f.to_ascii_lowercase();
            return i.parse_nested_block(|i| {
                let (pos, color) = match f.as_str() {
                    "from" => (0.0, parse_color(i)?),
                    "to" => (1.0, parse_color(i)?),
                    "color-stop" => {
                        let p = i.expect_number()?;
                        i.expect_comma()?;
                        (p, parse_color(i)?)
                    }
                    _ => return Err(i.new_error_for_next_token()),
                };
                Ok(GtkPart::Stop(pos, color))
            });
        }
        let x = parse_position_component(i, true)?;
        let y = i
            .try_parse(|i| parse_position_component(i, false))
            .unwrap_or(0.5);
        // A radial gradient also takes a radius after each point.
        let _ = i.try_parse(|i| i.expect_number());
        Ok(GtkPart::Point(x, y))
    })? {
        match part {
            GtkPart::Point(x, y) => points.push((x, y)),
            GtkPart::Stop(p, c) => stops.push(ColorStop {
                color: c,
                position: Some(Length::Percent(p)),
            }),
        }
    }
    if kind == "radial" {
        let (cx, cy) = points.first().copied().unwrap_or((0.5, 0.5));
        return Ok(Image::Gradient(Gradient::Radial {
            cx,
            cy,
            circle: true,
            stops,
            repeating: false,
        }));
    }
    let (x0, y0) = points.first().copied().unwrap_or((0.0, 0.0));
    let (x1, y1) = points.get(1).copied().unwrap_or((0.0, 1.0));
    let angle = (x1 - x0).atan2(-(y1 - y0)).to_degrees().rem_euclid(360.0);
    Ok(Image::Gradient(Gradient::Linear {
        angle,
        stops,
        repeating: false,
    }))
}

enum GtkPart {
    Point(f32, f32),
    Stop(f32, ColorExpr),
}

pub fn parse_angle<'i>(input: &mut Parser<'i>) -> PResult<f32> {
    let location = input.current_source_location();
    match *input.next()? {
        Token::Dimension {
            value, ref unit, ..
        } => match unit.to_ascii_lowercase().as_str() {
            "deg" => Ok(value),
            "rad" => Ok(value.to_degrees()),
            "turn" => Ok(value * 360.0),
            "grad" => Ok(value * 0.9),
            u => Err(custom(location, format!("unknown angle unit `{u}`"))),
        },
        Token::Number { value: 0.0, .. } => Ok(0.0),
        ref t => Err(custom(location, format!("expected an angle, found {t:?}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with<T>(s: &str, f: impl FnOnce(&mut Parser<'_>) -> PResult<T>) -> T {
        let mut p = Parser::new(s);
        let v = f(&mut p).unwrap_or_else(|e| panic!("{s}: {e:?}"));
        assert!(p.is_exhausted(), "{s}: trailing input");
        v
    }

    #[test]
    fn lengths() {
        assert_eq!(with("12pt", parse_length), Length::Px(16.0));
        assert_eq!(with("3", parse_length), Length::Px(3.0));
        assert_eq!(with("1.5em", parse_length), Length::Em(1.5));
        assert_eq!(with("50%", parse_length), Length::Percent(0.5));
        assert_eq!(Length::Em(2.0).resolve(13.0, 16.0, 0.0), 26.0);
    }

    #[test]
    fn times_and_easing() {
        assert_eq!(with("200ms", parse_time), 0.2);
        assert_eq!(
            with("ease-in-out", parse_timing_function),
            TimingFunction::CubicBezier(0.42, 0.0, 0.58, 1.0)
        );
        assert_eq!(
            with("steps(4, start)", parse_timing_function),
            TimingFunction::Steps(4, true)
        );
    }

    #[test]
    fn shadows() {
        let s = with("inset 0 -3px 0 #fff, 2px 2px 4px 1px rgba(0,0,0,.5)", |i| {
            parse_shadows(i, true)
        });
        assert_eq!(s.len(), 2);
        assert!(s[0].inset);
        assert_eq!(s[0].y, Length::Px(-3.0));
        assert_eq!(s[1].spread, Length::Px(1.0));
        assert!(with("none", |i| parse_shadows(i, true)).is_empty());
    }

    #[test]
    fn gradients() {
        match with("linear-gradient(to right, #000 0%, #fff)", parse_image) {
            Image::Gradient(Gradient::Linear { angle, stops, .. }) => {
                assert_eq!(angle, 90.0);
                assert_eq!(stops.len(), 2);
            }
            other => panic!("{other:?}"),
        }
        match with("linear-gradient(45deg, red, blue)", parse_image) {
            Image::Gradient(Gradient::Linear { angle, .. }) => assert_eq!(angle, 45.0),
            other => panic!("{other:?}"),
        }
        match with("linear-gradient(red, blue)", parse_image) {
            Image::Gradient(Gradient::Linear { angle, .. }) => assert_eq!(angle, 180.0),
            other => panic!("{other:?}"),
        }
        match with(
            "-gtk-gradient(linear, left top, right top, from(#000), to(#fff))",
            parse_image,
        ) {
            Image::Gradient(Gradient::Linear { angle, stops, .. }) => {
                assert_eq!(angle, 90.0);
                assert_eq!(stops.len(), 2);
            }
            other => panic!("{other:?}"),
        }
        assert!(matches!(
            with("radial-gradient(circle at center, red, blue)", parse_image),
            Image::Gradient(Gradient::Radial { circle: true, .. })
        ));
        assert_eq!(
            with("url(\"bg.png\")", parse_image),
            Image::Url("bg.png".into())
        );
        assert_eq!(
            with("-gtk-icontheme(\"battery\")", parse_image),
            Image::IconTheme("battery".into())
        );
    }
}
