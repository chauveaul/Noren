//! Colors: every CSS syntax GTK3 accepts, `@name` references, and GTK's color functions
//! (`alpha`, `shade`, `mix`, `lighter`, `darker`) with GTK's HLS math, so shades match waybar.

use std::collections::HashMap;

use cssparser::{Parser, Token};

use crate::error::{custom, PResult};

/// A resolved color, straight (non-premultiplied) RGBA with components in 0..=1.
#[derive(Clone, Copy, PartialEq)]
pub struct Rgba {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Rgba {
    pub const TRANSPARENT: Rgba = Rgba {
        r: 0.0,
        g: 0.0,
        b: 0.0,
        a: 0.0,
    };
    pub const BLACK: Rgba = Rgba {
        r: 0.0,
        g: 0.0,
        b: 0.0,
        a: 1.0,
    };
    pub const WHITE: Rgba = Rgba {
        r: 1.0,
        g: 1.0,
        b: 1.0,
        a: 1.0,
    };

    pub fn new(r: f32, g: f32, b: f32, a: f32) -> Self {
        Rgba {
            r: clamp01(r),
            g: clamp01(g),
            b: clamp01(b),
            a: clamp01(a),
        }
    }

    pub fn from_u8(r: u8, g: u8, b: u8, a: f32) -> Self {
        Rgba::new(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, a)
    }

    pub fn is_transparent(&self) -> bool {
        self.a <= 0.0
    }

    /// `#rrggbbaa`, for diagnostics and snapshot tests.
    pub fn to_hex(&self) -> String {
        let c = |v: f32| (v * 255.0).round() as u8;
        if self.a >= 1.0 {
            format!("#{:02x}{:02x}{:02x}", c(self.r), c(self.g), c(self.b))
        } else {
            format!(
                "#{:02x}{:02x}{:02x}{:02x}",
                c(self.r),
                c(self.g),
                c(self.b),
                c(self.a)
            )
        }
    }

    /// GTK's `shade()`: scale lightness and saturation in HLS space (gtk/gtkcolorvalue.c).
    pub fn shade(&self, factor: f32) -> Rgba {
        let (h, l, s) = rgb_to_hls(self.r, self.g, self.b);
        let l = clamp01(l * factor);
        let s = clamp01(s * factor);
        let (r, g, b) = hls_to_rgb(h, l, s);
        Rgba::new(r, g, b, self.a)
    }

    /// GTK's `mix(a, b, f)`: per-component linear interpolation, alpha included.
    pub fn mix(&self, other: &Rgba, f: f32) -> Rgba {
        let f = clamp01(f);
        let lerp = |x: f32, y: f32| x + (y - x) * f;
        Rgba::new(
            lerp(self.r, other.r),
            lerp(self.g, other.g),
            lerp(self.b, other.b),
            lerp(self.a, other.a),
        )
    }

    pub fn with_alpha_factor(&self, f: f32) -> Rgba {
        Rgba::new(self.r, self.g, self.b, self.a * f)
    }
}

fn clamp01(v: f32) -> f32 {
    if v.is_nan() {
        0.0
    } else {
        v.clamp(0.0, 1.0)
    }
}

// GTK 3 `_gtk_rgb_to_hls` / `_gtk_hls_to_rgb` (hue in degrees, l and s in 0..=1).
fn rgb_to_hls(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    let mut h = 0.0;
    let mut s = 0.0;
    if max != min {
        s = if l <= 0.5 {
            (max - min) / (max + min)
        } else {
            (max - min) / (2.0 - max - min)
        };
        let delta = max - min;
        if r == max {
            h = (g - b) / delta;
        } else if g == max {
            h = 2.0 + (b - r) / delta;
        } else {
            h = 4.0 + (r - g) / delta;
        }
        h *= 60.0;
        if h < 0.0 {
            h += 360.0;
        }
    }
    (h, l, s)
}

fn hls_to_rgb(h: f32, l: f32, s: f32) -> (f32, f32, f32) {
    if s == 0.0 {
        return (l, l, l);
    }
    let m2 = if l <= 0.5 {
        l * (1.0 + s)
    } else {
        l + s - l * s
    };
    let m1 = 2.0 * l - m2;
    let channel = |hue: f32| {
        let mut hue = hue;
        while hue > 360.0 {
            hue -= 360.0;
        }
        while hue < 0.0 {
            hue += 360.0;
        }
        if hue < 60.0 {
            m1 + (m2 - m1) * hue / 60.0
        } else if hue < 180.0 {
            m2
        } else if hue < 240.0 {
            m1 + (m2 - m1) * (240.0 - hue) / 60.0
        } else {
            m1
        }
    };
    (channel(h + 120.0), channel(h), channel(h - 120.0))
}

/// A color as written in the stylesheet. `@name` references and `currentColor` are resolved
/// at cascade time, because `@define-color` may come after the rule that uses it.
#[derive(Clone, Debug, PartialEq)]
pub enum ColorExpr {
    Rgba(Rgba),
    CurrentColor,
    Named(String),
    Alpha(Box<ColorExpr>, f32),
    Shade(Box<ColorExpr>, f32),
    Mix(Box<ColorExpr>, Box<ColorExpr>, f32),
}

/// Where `@name` lookups go: the stylesheet's `@define-color`s, then system/theme colors.
pub trait ColorScope {
    fn lookup(&self, name: &str) -> Option<&ColorExpr>;
}

impl ColorScope for HashMap<String, ColorExpr> {
    fn lookup(&self, name: &str) -> Option<&ColorExpr> {
        self.get(name)
    }
}

impl ColorExpr {
    /// Resolve to a concrete color. Unknown names and reference cycles yield `None`.
    pub fn resolve(&self, scope: &dyn ColorScope, current: Rgba) -> Option<Rgba> {
        self.resolve_depth(scope, current, 0)
    }

    fn resolve_depth(&self, scope: &dyn ColorScope, current: Rgba, depth: u32) -> Option<Rgba> {
        if depth > 32 {
            return None;
        }
        let d = depth + 1;
        Some(match self {
            ColorExpr::Rgba(c) => *c,
            ColorExpr::CurrentColor => current,
            ColorExpr::Named(n) => scope.lookup(n)?.resolve_depth(scope, current, d)?,
            ColorExpr::Alpha(c, f) => c.resolve_depth(scope, current, d)?.with_alpha_factor(*f),
            ColorExpr::Shade(c, f) => c.resolve_depth(scope, current, d)?.shade(*f),
            ColorExpr::Mix(a, b, f) => {
                let a = a.resolve_depth(scope, current, d)?;
                let b = b.resolve_depth(scope, current, d)?;
                a.mix(&b, *f)
            }
        })
    }

    /// Every `@name` this expression refers to (for "undefined color" diagnostics).
    pub fn referenced_names<'a>(&'a self, out: &mut Vec<&'a str>) {
        match self {
            ColorExpr::Named(n) => out.push(n),
            ColorExpr::Alpha(c, _) | ColorExpr::Shade(c, _) => c.referenced_names(out),
            ColorExpr::Mix(a, b, _) => {
                a.referenced_names(out);
                b.referenced_names(out);
            }
            _ => {}
        }
    }
}

/// Parse one color value.
pub fn parse_color<'i>(input: &mut Parser<'i>) -> PResult<ColorExpr> {
    let location = input.current_source_location();
    let token = input.next()?.clone();
    match token {
        Token::Hash(ref v) | Token::IDHash(ref v) => {
            cssparser::color::parse_hash_color(v.as_bytes())
                .map(|(r, g, b, a)| ColorExpr::Rgba(Rgba::from_u8(r, g, b, a)))
                .map_err(|_| custom(location, format!("invalid hex color `#{v}`")))
        }
        Token::AtKeyword(ref name) => Ok(ColorExpr::Named(name.to_string())),
        Token::Ident(ref ident) => {
            let lower = ident.to_ascii_lowercase();
            match lower.as_str() {
                "transparent" => Ok(ColorExpr::Rgba(Rgba::TRANSPARENT)),
                "currentcolor" => Ok(ColorExpr::CurrentColor),
                _ => cssparser::color::parse_named_color(&lower)
                    .map(|(r, g, b)| ColorExpr::Rgba(Rgba::from_u8(r, g, b, 1.0)))
                    .map_err(|_| custom(location, format!("unknown color `{ident}`"))),
            }
        }
        Token::Function(ref name) => {
            let name = name.to_ascii_lowercase();
            input.parse_nested_block(|input| parse_color_function(&name, input))
        }
        t => Err(custom(location, format!("expected a color, found {t:?}"))),
    }
}

fn parse_color_function<'i>(name: &str, input: &mut Parser<'i>) -> PResult<ColorExpr> {
    let location = input.current_source_location();
    match name {
        "rgb" | "rgba" => {
            let (c, legacy_comma) = parse_component(input, 255.0)?;
            let sep = |input: &mut Parser<'i>| -> PResult<()> {
                if legacy_comma {
                    input.expect_comma()?;
                }
                Ok(())
            };
            let g = parse_number_or_percent(input, 255.0)?;
            sep(input)?;
            let b = parse_number_or_percent(input, 255.0)?;
            let a = parse_optional_alpha(input, legacy_comma)?;
            Ok(ColorExpr::Rgba(Rgba::new(
                c / 255.0,
                g / 255.0,
                b / 255.0,
                a,
            )))
        }
        "hsl" | "hsla" => {
            let h = parse_hue(input)?;
            let legacy_comma = input.try_parse(|i| i.expect_comma()).is_ok();
            let s = parse_number_or_percent(input, 100.0)? / 100.0;
            if legacy_comma {
                input.expect_comma()?;
            }
            let l = parse_number_or_percent(input, 100.0)? / 100.0;
            let a = parse_optional_alpha(input, legacy_comma)?;
            let (r, g, b) = hls_to_rgb(h, clamp01(l), clamp01(s));
            Ok(ColorExpr::Rgba(Rgba::new(r, g, b, a)))
        }
        "alpha" => {
            let c = parse_color(input)?;
            input.expect_comma()?;
            let f = input.expect_number()?;
            Ok(ColorExpr::Alpha(Box::new(c), f))
        }
        "shade" => {
            let c = parse_color(input)?;
            input.expect_comma()?;
            let f = input.expect_number()?;
            Ok(ColorExpr::Shade(Box::new(c), f))
        }
        "mix" => {
            let a = parse_color(input)?;
            input.expect_comma()?;
            let b = parse_color(input)?;
            input.expect_comma()?;
            let f = input.expect_number()?;
            Ok(ColorExpr::Mix(Box::new(a), Box::new(b), f))
        }
        // GTK: lighter = shade(1.3), darker = shade(0.7).
        "lighter" => Ok(ColorExpr::Shade(Box::new(parse_color(input)?), 1.3)),
        "darker" => Ok(ColorExpr::Shade(Box::new(parse_color(input)?), 0.7)),
        other => Err(custom(
            location,
            format!("unknown color function `{other}()`"),
        )),
    }
}

/// First rgb() component; also reports whether the legacy comma syntax is in use.
fn parse_component<'i>(input: &mut Parser<'i>, scale: f32) -> PResult<(f32, bool)> {
    let v = parse_number_or_percent(input, scale)?;
    let comma = input.try_parse(|i| i.expect_comma()).is_ok();
    Ok((v, comma))
}

/// A number, or a percentage mapped onto `0..=scale`.
fn parse_number_or_percent<'i>(input: &mut Parser<'i>, scale: f32) -> PResult<f32> {
    let location = input.current_source_location();
    match *input.next()? {
        Token::Number { value, .. } => Ok(value),
        Token::Percentage { unit_value, .. } => Ok(unit_value * scale),
        ref t => Err(custom(
            location,
            format!("expected a number or percentage, found {t:?}"),
        )),
    }
}

fn parse_hue<'i>(input: &mut Parser<'i>) -> PResult<f32> {
    let location = input.current_source_location();
    match *input.next()? {
        Token::Number { value, .. } => Ok(value),
        Token::Dimension {
            value, ref unit, ..
        } => match unit.to_ascii_lowercase().as_str() {
            "deg" => Ok(value),
            "rad" => Ok(value.to_degrees()),
            "turn" => Ok(value * 360.0),
            "grad" => Ok(value * 0.9),
            u => Err(custom(location, format!("unknown angle unit `{u}`"))),
        },
        ref t => Err(custom(location, format!("expected a hue, found {t:?}"))),
    }
}

fn parse_optional_alpha<'i>(input: &mut Parser<'i>, legacy_comma: bool) -> PResult<f32> {
    if input.is_exhausted() {
        return Ok(1.0);
    }
    if legacy_comma {
        input.expect_comma()?;
    } else {
        input.expect_delim('/')?;
    }
    parse_number_or_percent(input, 1.0)
}

impl std::fmt::Debug for Rgba {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.to_hex())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn color(s: &str) -> ColorExpr {
        let mut p = Parser::new(s);
        parse_color(&mut p).unwrap_or_else(|e| panic!("{s}: {e:?}"))
    }

    fn hex(s: &str) -> String {
        let scope: HashMap<String, ColorExpr> = [
            ("bg".to_string(), color("#1e1e2e")),
            ("loop".to_string(), ColorExpr::Named("loop".into())),
        ]
        .into_iter()
        .collect();
        color(s)
            .resolve(&scope, Rgba::WHITE)
            .map(|c| c.to_hex())
            .unwrap_or_else(|| "none".into())
    }

    #[test]
    fn syntaxes() {
        assert_eq!(hex("#fff"), "#ffffff");
        assert_eq!(hex("#11223380"), "#11223380");
        assert_eq!(hex("rgb(255, 0, 0)"), "#ff0000");
        assert_eq!(hex("rgba(0, 0, 0, 0.5)"), "#00000080");
        assert_eq!(hex("rgb(0 0 255 / 50%)"), "#0000ff80");
        assert_eq!(hex("hsl(120, 100%, 50%)"), "#00ff00");
        assert_eq!(hex("RebeccaPurple"), "#663399");
        assert_eq!(hex("transparent"), "#00000000");
        assert_eq!(hex("currentColor"), "#ffffff");
    }

    #[test]
    fn gtk_functions() {
        assert_eq!(hex("alpha(@bg, 0.5)"), "#1e1e2e80");
        assert_eq!(hex("mix(#000, #fff, 0.5)"), "#808080");
        // Reference value from Python colorsys, which uses the same HLS model as GTK 3.
        assert_eq!(hex("shade(#336699, 1.2)"), "#317ac4");
        assert_eq!(hex("lighter(#336699)"), hex("shade(#336699, 1.3)"));
        assert_eq!(hex("darker(#336699)"), hex("shade(#336699, 0.7)"));
    }

    #[test]
    fn references() {
        assert_eq!(hex("@bg"), "#1e1e2e");
        assert_eq!(hex("@missing"), "none");
        assert_eq!(hex("@loop"), "none");
        let mut names = vec![];
        let c = color("mix(@a, alpha(@b, .5), .2)");
        c.referenced_names(&mut names);
        assert_eq!(names, ["a", "b"]);
    }
}
