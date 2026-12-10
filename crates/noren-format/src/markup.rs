//! Pango markup → attributed runs (NORE-176).
//!
//! waybar labels are Pango markup: `<b>`, `<i>`, `<span foreground="#f38ba8" size="large">`,
//! entities, and so on. This parser turns markup into a list of [`Run`]s, each a piece of text
//! with the attributes in effect. `noren-render` maps them onto CoreText attributes.
//!
//! Like Pango, it is strict: an unknown tag, a bad attribute value or a mismatched end tag is
//! an error. Callers fall back to showing the text without markup (GTK keeps the label's old
//! text instead, which hides the mistake).

use std::fmt;

/// A color as written in markup: `#rgb`, `#rrggbb`, `#rrggbbaa`, `#rrrrggggbbbb` or a name.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MarkupColor {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

/// Font size in a run, relative to the label's CSS font size or absolute.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Size {
    /// Points (Pango `size="12pt"`, or `size="12288"` in 1024ths).
    Points(f32),
    /// A factor of the label's font size (`larger`, `small`, `<big>`, percentages).
    Scale(f32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Underline {
    None,
    Single,
    Double,
    Low,
    Error,
}

/// Attributes in effect for a run. `None` means "inherit from the label's CSS".
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Attrs {
    pub family: Option<String>,
    pub size: Option<Size>,
    /// CSS weight 100..1000.
    pub weight: Option<u16>,
    pub italic: Option<bool>,
    pub small_caps: bool,
    pub foreground: Option<MarkupColor>,
    pub background: Option<MarkupColor>,
    /// Foreground alpha 0..1 (`alpha`/`fgalpha`), applied on top of the color.
    pub alpha: Option<f32>,
    pub underline: Option<Underline>,
    pub underline_color: Option<MarkupColor>,
    pub strikethrough: Option<bool>,
    pub strikethrough_color: Option<MarkupColor>,
    /// Baseline shift in points (positive raises).
    pub rise: f32,
    /// Extra space between characters, points.
    pub letter_spacing: Option<f32>,
    /// OpenType features (`font_features="tnum 1, liga 0"`), in order; later entries win.
    pub font_features: Vec<(String, u32)>,
    /// `<tt>`/`font_family="monospace"`.
    pub monospace: bool,
}

/// A piece of text with uniform attributes.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub text: String,
    pub attrs: Attrs,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MarkupError {
    /// Byte offset in the markup.
    pub offset: usize,
    pub message: String,
}

impl fmt::Display for MarkupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "markup error at byte {}: {}", self.offset, self.message)
    }
}

impl std::error::Error for MarkupError {}

/// The plain text of runs, concatenated.
pub fn plain_text(runs: &[Run]) -> String {
    runs.iter().map(|r| r.text.as_str()).collect()
}

/// Parse markup. Adjacent runs with equal attributes are merged; empty runs are dropped.
pub fn parse(markup: &str) -> Result<Vec<Run>, MarkupError> {
    let mut p = Parser {
        s: markup,
        pos: 0,
        stack: vec![(String::new(), Attrs::default())],
        runs: vec![],
    };
    p.run()?;
    Ok(p.runs)
}

/// Escape text for inclusion in markup (`&`, `<`, `>`, quotes).
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c => out.push(c),
        }
    }
    out
}

/// Number of grapheme clusters (user-perceived characters) in the runs.
pub fn grapheme_count(runs: &[Run]) -> usize {
    use unicode_segmentation::UnicodeSegmentation;
    runs.iter().map(|r| r.text.graphemes(true).count()).sum()
}

/// Keep the first `keep` grapheme clusters and append `…` in the attributes of the last kept
/// character (NORE-180, GTK's `PANGO_ELLIPSIZE_END`). Runs that already fit are returned
/// unchanged.
pub fn truncate_runs(runs: &[Run], keep: usize) -> Vec<Run> {
    use unicode_segmentation::UnicodeSegmentation;
    if grapheme_count(runs) <= keep {
        return runs.to_vec();
    }
    let mut out: Vec<Run> = vec![];
    let mut left = keep;
    for r in runs {
        if left == 0 {
            break;
        }
        let text: String = r.text.graphemes(true).take(left).collect();
        left -= text.graphemes(true).count();
        out.push(Run {
            text,
            attrs: r.attrs.clone(),
        });
    }
    match out.last_mut() {
        Some(last) => last.text.push('…'),
        None => out.push(Run {
            text: "…".into(),
            attrs: runs.first().map(|r| r.attrs.clone()).unwrap_or_default(),
        }),
    }
    out
}

/// The longest truncation of `runs` whose width (by `width`) fits in `max_width`: binary search
/// over grapheme counts, so `width` runs O(log n) times.
pub fn ellipsize_to_width(
    runs: &[Run],
    max_width: f32,
    mut width: impl FnMut(&[Run]) -> f32,
) -> Vec<Run> {
    if width(runs) <= max_width {
        return runs.to_vec();
    }
    let (mut lo, mut hi) = (0usize, grapheme_count(runs));
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if width(&truncate_runs(runs, mid)) <= max_width {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    truncate_runs(runs, lo)
}

const MAX_DEPTH: usize = 64;

struct Parser<'a> {
    s: &'a str,
    pos: usize,
    stack: Vec<(String, Attrs)>,
    runs: Vec<Run>,
}

impl Parser<'_> {
    fn err<T>(&self, at: usize, msg: impl Into<String>) -> Result<T, MarkupError> {
        Err(MarkupError {
            offset: at,
            message: msg.into(),
        })
    }

    fn attrs(&self) -> &Attrs {
        &self.stack.last().expect("root frame").1
    }

    fn push_text(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let attrs = self.attrs().clone();
        match self.runs.last_mut() {
            Some(last) if last.attrs == attrs => last.text.push_str(text),
            _ => self.runs.push(Run {
                text: text.to_string(),
                attrs,
            }),
        }
    }

    fn run(&mut self) -> Result<(), MarkupError> {
        let mut text = String::new();
        while self.pos < self.s.len() {
            let rest = &self.s[self.pos..];
            if rest.starts_with('<') {
                let t = std::mem::take(&mut text);
                self.push_text(&t);
                self.tag()?;
            } else if rest.starts_with('&') {
                let start = self.pos;
                let end = rest.find(';').filter(|&e| e <= 12).map(|e| start + e);
                let Some(end) = end else {
                    return self.err(start, "`&` must start an entity (write `&amp;`)");
                };
                let name = &self.s[start + 1..end];
                let c = match name {
                    "amp" => '&',
                    "lt" => '<',
                    "gt" => '>',
                    "quot" => '"',
                    "apos" => '\'',
                    _ => {
                        let code = if let Some(hex) =
                            name.strip_prefix("#x").or_else(|| name.strip_prefix("#X"))
                        {
                            u32::from_str_radix(hex, 16).ok()
                        } else if let Some(dec) = name.strip_prefix('#') {
                            dec.parse().ok()
                        } else {
                            None
                        };
                        match code.and_then(char::from_u32) {
                            Some(c) => c,
                            None => return self.err(start, format!("unknown entity `&{name};`")),
                        }
                    }
                };
                text.push(c);
                self.pos = end + 1;
            } else {
                let next = rest.find(['<', '&']).unwrap_or(rest.len());
                text.push_str(&rest[..next]);
                self.pos += next;
            }
        }
        let t = std::mem::take(&mut text);
        self.push_text(&t);
        if self.stack.len() > 1 {
            let open = self.stack.last().expect("frame").0.clone();
            return self.err(self.s.len(), format!("`<{open}>` is never closed"));
        }
        Ok(())
    }

    fn tag(&mut self) -> Result<(), MarkupError> {
        let start = self.pos;
        let rest = &self.s[start..];
        let Some(end) = find_tag_end(rest) else {
            return self.err(start, "unterminated tag");
        };
        let inner = &rest[1..end];
        self.pos = start + end + 1;
        if let Some(name) = inner.strip_prefix('/') {
            let name = name.trim();
            let (open, _) = self.stack.last().expect("frame");
            if self.stack.len() == 1 || open != name {
                return self.err(start, format!("`</{name}>` doesn't match an open tag"));
            }
            self.stack.pop();
            return Ok(());
        }
        let (inner, self_closing) = match inner.strip_suffix('/') {
            Some(i) => (i, true),
            None => (inner, false),
        };
        let name_end = inner
            .find(|c: char| c.is_whitespace())
            .unwrap_or(inner.len());
        let name = &inner[..name_end];
        let mut attrs = self.attrs().clone();
        let scale = |a: &mut Attrs, f: f32| {
            a.size = Some(match a.size {
                Some(Size::Points(p)) => Size::Points(p * f),
                Some(Size::Scale(s)) => Size::Scale(s * f),
                None => Size::Scale(f),
            })
        };
        match name {
            "b" => attrs.weight = Some(700),
            "i" => attrs.italic = Some(true),
            "s" => attrs.strikethrough = Some(true),
            "u" => attrs.underline = Some(Underline::Single),
            "tt" => attrs.monospace = true,
            "big" => scale(&mut attrs, 1.2),
            "small" => scale(&mut attrs, 1.0 / 1.2),
            "sub" => {
                scale(&mut attrs, 1.0 / 1.2);
                attrs.rise -= 3.0;
            }
            "sup" => {
                scale(&mut attrs, 1.0 / 1.2);
                attrs.rise += 3.0;
            }
            "span" => {
                for (k, v) in parse_attributes(&inner[name_end..]).map_err(|m| MarkupError {
                    offset: start,
                    message: m,
                })? {
                    apply_span_attr(&mut attrs, &k, &v).map_err(|m| MarkupError {
                        offset: start,
                        message: m,
                    })?;
                }
            }
            "markup" => {}
            "" => return self.err(start, "empty tag"),
            other => return self.err(start, format!("unknown tag `<{other}>`")),
        }
        if !self_closing {
            if self.stack.len() >= MAX_DEPTH {
                return self.err(start, "tags nested too deeply");
            }
            self.stack.push((name.to_string(), attrs));
        }
        Ok(())
    }
}

/// Index of the `>` closing a tag that starts at 0, skipping quoted attribute values.
fn find_tag_end(s: &str) -> Option<usize> {
    let mut quote: Option<char> = None;
    for (i, c) in s.char_indices().skip(1) {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '>') => return Some(i),
            (None, '<') => return None,
            _ => {}
        }
    }
    None
}

fn parse_attributes(s: &str) -> Result<Vec<(String, String)>, String> {
    let mut out = vec![];
    let mut rest = s.trim_start();
    while !rest.is_empty() {
        let eq = rest
            .find('=')
            .ok_or_else(|| format!("attribute without a value near `{rest}`"))?;
        let key = rest[..eq].trim().to_string();
        let after = rest[eq + 1..].trim_start();
        let q = after
            .chars()
            .next()
            .filter(|c| *c == '"' || *c == '\'')
            .ok_or("attribute values must be quoted")?;
        let close = after[1..].find(q).ok_or("unterminated attribute value")? + 1;
        let raw = &after[1..close];
        let value = match parse(raw) {
            // Entities inside values (`&amp;`); markup inside values is not allowed.
            Ok(runs) if runs.iter().all(|r| r.attrs == Attrs::default()) => plain_text(&runs),
            _ => raw.to_string(),
        };
        out.push((key, value));
        rest = after[close + 1..].trim_start();
    }
    Ok(out)
}

fn parse_bool(v: &str) -> Result<bool, String> {
    match v.to_ascii_lowercase().as_str() {
        "true" | "yes" | "1" => Ok(true),
        "false" | "no" | "0" => Ok(false),
        _ => Err(format!("expected true/false, got {v:?}")),
    }
}

fn parse_weight(v: &str) -> Result<u16, String> {
    Ok(match v.to_ascii_lowercase().as_str() {
        "thin" => 100,
        "ultralight" | "extralight" => 200,
        "light" => 300,
        "semilight" | "book" => 350,
        "normal" | "regular" => 400,
        "medium" => 500,
        "semibold" | "demibold" => 600,
        "bold" => 700,
        "ultrabold" | "extrabold" => 800,
        "heavy" | "black" => 900,
        "ultraheavy" => 1000,
        n => n
            .parse::<u16>()
            .ok()
            .filter(|w| (100..=1000).contains(w))
            .ok_or_else(|| format!("bad weight {v:?}"))?,
    })
}

fn parse_size(v: &str) -> Result<Size, String> {
    let keyword = |f: f32| Ok(Size::Scale(f));
    match v {
        "xx-small" => keyword(1.0 / (1.2f32).powi(3)),
        "x-small" => keyword(1.0 / (1.2f32).powi(2)),
        "small" => keyword(1.0 / 1.2),
        "medium" => keyword(1.0),
        "large" => keyword(1.2),
        "x-large" => keyword(1.2f32.powi(2)),
        "xx-large" => keyword(1.2f32.powi(3)),
        "smaller" => keyword(1.0 / 1.2),
        "larger" => keyword(1.2),
        _ => {
            if let Some(pt) = v.strip_suffix("pt") {
                pt.trim()
                    .parse::<f32>()
                    .map(Size::Points)
                    .map_err(|_| format!("bad size {v:?}"))
            } else if let Some(pc) = v.strip_suffix('%') {
                pc.trim()
                    .parse::<f32>()
                    .map(|p| Size::Scale(p / 100.0))
                    .map_err(|_| format!("bad size {v:?}"))
            } else {
                // Pango units: 1024ths of a point.
                v.trim()
                    .parse::<f32>()
                    .map(|u| Size::Points(u / 1024.0))
                    .map_err(|_| format!("bad size {v:?}"))
            }
        }
    }
}

/// `#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`, `#rrrrggggbbbb` (Pango's 16-bit form), or a CSS
/// color name.
pub fn parse_color(v: &str) -> Result<MarkupColor, String> {
    let bad = || format!("bad color {v:?}");
    if let Some(hex) = v.strip_prefix('#') {
        if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(bad());
        }
        let ch = |s: &str| u32::from_str_radix(s, 16).map_err(|_| bad());
        let n = |s: &str, max: f32| ch(s).map(|x| x as f32 / max);
        let (r, g, b, a) = match hex.len() {
            3 | 4 => {
                let d: Vec<f32> = hex
                    .chars()
                    .map(|c| c.to_digit(16).unwrap_or(0) as f32 / 15.0)
                    .collect();
                (d[0], d[1], d[2], d.get(3).copied().unwrap_or(1.0))
            }
            6 | 8 => (
                n(&hex[0..2], 255.0)?,
                n(&hex[2..4], 255.0)?,
                n(&hex[4..6], 255.0)?,
                if hex.len() == 8 {
                    n(&hex[6..8], 255.0)?
                } else {
                    1.0
                },
            ),
            12 => (
                n(&hex[0..4], 65535.0)?,
                n(&hex[4..8], 65535.0)?,
                n(&hex[8..12], 65535.0)?,
                1.0,
            ),
            _ => return Err(bad()),
        };
        return Ok(MarkupColor { r, g, b, a });
    }
    named_color(&v.to_ascii_lowercase())
        .map(|(r, g, b)| MarkupColor {
            r: r as f32 / 255.0,
            g: g as f32 / 255.0,
            b: b as f32 / 255.0,
            a: 1.0,
        })
        .ok_or_else(bad)
}

fn named_color(n: &str) -> Option<(u8, u8, u8)> {
    Some(match n {
        "black" => (0, 0, 0),
        "white" => (255, 255, 255),
        "red" => (255, 0, 0),
        "green" => (0, 128, 0),
        "lime" => (0, 255, 0),
        "blue" => (0, 0, 255),
        "yellow" => (255, 255, 0),
        "cyan" | "aqua" => (0, 255, 255),
        "magenta" | "fuchsia" => (255, 0, 255),
        "gray" | "grey" => (128, 128, 128),
        "silver" => (192, 192, 192),
        "maroon" => (128, 0, 0),
        "olive" => (128, 128, 0),
        "navy" => (0, 0, 128),
        "purple" => (128, 0, 128),
        "teal" => (0, 128, 128),
        "orange" => (255, 165, 0),
        "pink" => (255, 192, 203),
        "brown" => (165, 42, 42),
        "gold" => (255, 215, 0),
        "violet" => (238, 130, 238),
        "indigo" => (75, 0, 130),
        "coral" => (255, 127, 80),
        "salmon" => (250, 128, 114),
        "tomato" => (255, 99, 71),
        "crimson" => (220, 20, 60),
        "darkgray" | "darkgrey" => (169, 169, 169),
        "lightgray" | "lightgrey" => (211, 211, 211),
        "dimgray" | "dimgrey" => (105, 105, 105),
        "orangered" => (255, 69, 0),
        "darkred" => (139, 0, 0),
        "darkgreen" => (0, 100, 0),
        "darkblue" => (0, 0, 139),
        "lightblue" => (173, 216, 230),
        "lightgreen" => (144, 238, 144),
        "skyblue" => (135, 206, 235),
        "steelblue" => (70, 130, 180),
        "royalblue" => (65, 105, 225),
        "turquoise" => (64, 224, 208),
        "khaki" => (240, 230, 140),
        "plum" => (221, 160, 221),
        "orchid" => (218, 112, 214),
        "chartreuse" => (127, 255, 0),
        "firebrick" => (178, 34, 34),
        "goldenrod" => (218, 165, 32),
        "slategray" | "slategrey" => (112, 128, 144),
        _ => return None,
    })
}

fn apply_span_attr(a: &mut Attrs, key: &str, v: &str) -> Result<(), String> {
    match key {
        "font" | "font_desc" => {
            // "Family Name Bold Italic 12": trailing size and style words, the rest is family.
            let mut words: Vec<&str> = v.split_whitespace().collect();
            if let Some(last) = words.last() {
                if let Ok(pt) = last.trim_end_matches("px").parse::<f32>() {
                    a.size = Some(Size::Points(pt));
                    words.pop();
                }
            }
            while let Some(last) = words.last() {
                match last.to_ascii_lowercase().as_str() {
                    "italic" | "oblique" => a.italic = Some(true),
                    w => match parse_weight(w) {
                        Ok(weight) if w.parse::<u16>().is_err() => a.weight = Some(weight),
                        _ => break,
                    },
                }
                words.pop();
            }
            if !words.is_empty() {
                let family = words.join(" ").trim_end_matches(',').to_string();
                a.monospace = family.eq_ignore_ascii_case("monospace");
                a.family = Some(family);
            }
        }
        "font_family" | "face" => {
            a.monospace = v.eq_ignore_ascii_case("monospace");
            a.family = Some(v.to_string());
        }
        "size" | "font_size" => a.size = Some(parse_size(v)?),
        "font_scale" => {}
        "style" | "font_style" => {
            a.italic = Some(match v {
                "normal" => false,
                "italic" | "oblique" => true,
                _ => return Err(format!("bad style {v:?}")),
            })
        }
        "weight" | "font_weight" => a.weight = Some(parse_weight(v)?),
        "variant" | "font_variant" => a.small_caps = v.contains("small-caps") || v == "smallcaps",
        "stretch" | "font_stretch" => {}
        "foreground" | "fgcolor" | "color" => a.foreground = Some(parse_color(v)?),
        "background" | "bgcolor" => a.background = Some(parse_color(v)?),
        "alpha" | "fgalpha" => a.alpha = Some(parse_alpha(v)?),
        "bgalpha" => {
            let al = parse_alpha(v)?;
            if let Some(bg) = &mut a.background {
                bg.a = al;
            }
        }
        "underline" => {
            a.underline = Some(match v {
                "none" | "false" => Underline::None,
                "single" | "true" => Underline::Single,
                "double" => Underline::Double,
                "low" => Underline::Low,
                "error" => Underline::Error,
                _ => return Err(format!("bad underline {v:?}")),
            })
        }
        "underline_color" => a.underline_color = Some(parse_color(v)?),
        "strikethrough" => a.strikethrough = Some(parse_bool(v)?),
        "strikethrough_color" => a.strikethrough_color = Some(parse_color(v)?),
        "rise" | "baseline_shift" => {
            a.rise = match v {
                "superscript" => 3.0,
                "subscript" => -3.0,
                "none" => 0.0,
                _ => {
                    let (n, div) = match v.strip_suffix("pt") {
                        Some(pt) => (pt, 1.0),
                        None => (v, 1024.0),
                    };
                    n.trim()
                        .parse::<f32>()
                        .map(|x| x / div)
                        .map_err(|_| format!("bad rise {v:?}"))?
                }
            }
        }
        "letter_spacing" => {
            a.letter_spacing = Some(
                v.parse::<f32>()
                    .map(|x| x / 1024.0)
                    .map_err(|_| format!("bad letter_spacing {v:?}"))?,
            )
        }
        "font_features" => a.font_features.extend(parse_font_features(v)?),
        // Accepted, no visible effect on a single-line label.
        "gravity" | "gravity_hint" | "fallback" | "lang" | "insert_hyphens" | "allow_breaks"
        | "show" | "line_height" | "segment" | "text_transform" | "overline" | "overline_color" => {
        }
        _ => return Err(format!("unknown span attribute `{key}`")),
    }
    Ok(())
}

/// OpenType feature settings, as Pango and CSS `font-feature-settings` write them:
/// `"tnum" 1, liga 0, "ss01", "zero" on`. A tag alone means on (1).
pub fn parse_font_features(v: &str) -> Result<Vec<(String, u32)>, String> {
    let mut out = vec![];
    for item in v.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        let mut words = item.split_whitespace();
        let tag = words
            .next()
            .unwrap_or_default()
            .trim_matches(|c| c == '"' || c == '\'');
        if tag.len() != 4 || !tag.chars().all(|c| c.is_ascii_graphic()) {
            return Err(format!("bad OpenType feature tag {tag:?}"));
        }
        let value = match words.next() {
            None | Some("on") => 1,
            Some("off") => 0,
            Some(n) => n
                .parse::<u32>()
                .map_err(|_| format!("bad value for feature {tag:?}: {n:?}"))?,
        };
        if words.next().is_some() {
            return Err(format!("unexpected text in font feature {item:?}"));
        }
        out.push((tag.to_string(), value));
    }
    Ok(out)
}

fn parse_alpha(v: &str) -> Result<f32, String> {
    if let Some(p) = v.strip_suffix('%') {
        p.parse::<f32>()
            .map(|p| (p / 100.0).clamp(0.0, 1.0))
            .map_err(|_| format!("bad alpha {v:?}"))
    } else {
        v.parse::<f32>()
            .map(|x| (x / 65535.0).clamp(0.0, 1.0))
            .map_err(|_| format!("bad alpha {v:?}"))
    }
}

/// Splits runs into lines at `\n` (multi-line labels and tooltips, NORE-179). Every line
/// keeps at least one (possibly empty) run so it keeps its font's height.
pub fn split_lines(runs: &[Run]) -> Vec<Vec<Run>> {
    let mut lines: Vec<Vec<Run>> = vec![vec![]];
    for run in runs {
        for (i, part) in run.text.split('\n').enumerate() {
            if i > 0 {
                lines.push(vec![]);
            }
            let line = lines.last_mut().expect("never empty");
            if !part.is_empty() || line.is_empty() {
                line.push(Run {
                    text: part.to_string(),
                    attrs: run.attrs.clone(),
                });
            }
        }
    }
    for line in &mut lines {
        if line.len() > 1 {
            line.retain(|r| !r.text.is_empty());
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(m: &str) -> Run {
        let r = parse(m).unwrap();
        assert_eq!(r.len(), 1, "{r:?}");
        r.into_iter().next().unwrap()
    }

    #[test]
    fn plain_and_entities() {
        assert_eq!(parse("").unwrap(), vec![]);
        assert_eq!(
            one("50% &amp; up &lt;3 &#x1F50B; &#65;").text,
            "50% & up <3 🔋 A"
        );
        assert!(parse("a & b").is_err());
        assert!(parse("&bogus;").is_err());
        assert_eq!(escape("<a & 'b'>"), "&lt;a &amp; &apos;b&apos;&gt;");
    }

    #[test]
    fn tags() {
        let r = parse("<b>bold</b> <i>it</i><span foreground='#f38ba8' size='large'>red</span>")
            .unwrap();
        assert_eq!(r.len(), 4);
        assert_eq!((r[0].text.as_str(), r[0].attrs.weight), ("bold", Some(700)));
        assert_eq!(r[1].text, " ");
        assert_eq!(r[2].attrs.italic, Some(true));
        let red = &r[3].attrs;
        assert_eq!(
            red.foreground,
            Some(MarkupColor {
                r: 0xf3 as f32 / 255.0,
                g: 0x8b as f32 / 255.0,
                b: 0xa8 as f32 / 255.0,
                a: 1.0
            })
        );
        assert_eq!(red.size, Some(Size::Scale(1.2)));
        let nested = one("<span weight=\"bold\"><span style=\"italic\">x</span></span>");
        assert_eq!(
            (nested.attrs.weight, nested.attrs.italic),
            (Some(700), Some(true))
        );
    }

    #[test]
    fn waybar_patterns() {
        // Common in waybar configs: font sizes in Pango units, rise, font descriptions.
        let r = one("<span size='14000' rise='-1500'>x</span>");
        assert_eq!(r.attrs.size, Some(Size::Points(14000.0 / 1024.0)));
        assert!((r.attrs.rise + 1500.0 / 1024.0).abs() < 1e-6);
        let r = one("<span font='JetBrainsMono Nerd Font Bold 11'>x</span>");
        assert_eq!(r.attrs.family.as_deref(), Some("JetBrainsMono Nerd Font"));
        assert_eq!(
            (r.attrs.weight, r.attrs.size),
            (Some(700), Some(Size::Points(11.0)))
        );
        let r = one("<span color='white' alpha='50%'>x</span>");
        assert_eq!(r.attrs.alpha, Some(0.5));
        assert!(one("<tt><small>cal</small></tt>").attrs.monospace);
        assert_eq!(
            one("<span fgcolor='#ffff00000000'>x</span>")
                .attrs
                .foreground
                .unwrap()
                .r,
            1.0
        );
    }

    #[test]
    fn font_features() {
        let r = one("<span font_features='\"tnum\" 1, liga 0, ss01, zero on'>1</span>");
        assert_eq!(
            r.attrs.font_features,
            vec![
                ("tnum".into(), 1),
                ("liga".into(), 0),
                ("ss01".into(), 1),
                ("zero".into(), 1)
            ]
        );
        assert!(parse_font_features("toolong 1").is_err());
        assert!(parse_font_features("tnum x").is_err());
        assert_eq!(parse_font_features("").unwrap(), vec![]);
    }

    #[test]
    fn truncation() {
        let runs = parse("<b>ab</b>c🇫🇷e\u{301}f").unwrap();
        assert_eq!(
            grapheme_count(&runs),
            6,
            "flag and e+combining accent are one grapheme each"
        );
        let t = truncate_runs(&runs, 4);
        assert_eq!(plain_text(&t), "abc🇫🇷…");
        assert_eq!(t.last().unwrap().attrs, Attrs::default());
        let t = truncate_runs(&runs, 1);
        assert_eq!(
            (plain_text(&t).as_str(), t.len(), t[0].attrs.weight),
            ("a…", 1, Some(700))
        );
        assert_eq!(truncate_runs(&runs, 9), runs);
        // Width = characters; fit in 4 → 3 graphemes + ellipsis.
        let w = |r: &[Run]| plain_text(r).chars().count() as f32;
        assert_eq!(
            plain_text(&ellipsize_to_width(&parse("abcdefgh").unwrap(), 4.0, w)),
            "abc…"
        );
        assert_eq!(
            plain_text(&ellipsize_to_width(&parse("abc").unwrap(), 4.0, w)),
            "abc"
        );
    }

    #[test]
    fn escape_round_trips() {
        for s in [
            "",
            "plain",
            "<b>&amp;</b>",
            "a&b<c>d\"e'f",
            "日本語 🔋 &#x41;",
        ] {
            assert_eq!(plain_text(&parse(&escape(s)).unwrap()), s);
        }
    }

    #[test]
    fn errors() {
        for bad in [
            "<b>x",
            "x</b>",
            "<b>x</i></b>",
            "<blink>x</blink>",
            "<span foo='1'>x</span>",
            "<span color='nope'>x</span>",
            "<span color=red>x</span>",
            "<b",
        ] {
            assert!(parse(bad).is_err(), "{bad} should fail");
        }
        let deep = "<b>".repeat(100) + "x" + &"</b>".repeat(100);
        assert!(parse(&deep).is_err());
        assert!(parse("<b/>x").is_ok(), "self-closing tags apply to nothing");
    }

    #[test]
    fn lines() {
        let runs = parse("a<b>b\nc</b>\n\nd").unwrap();
        let lines = split_lines(&runs);
        let text: Vec<String> = lines
            .iter()
            .map(|l| l.iter().map(|r| r.text.as_str()).collect())
            .collect();
        assert_eq!(text, ["ab", "c", "", "d"]);
        assert_eq!(
            lines[1][0].attrs, runs[1].attrs,
            "bold carries over the break"
        );
        assert_eq!(lines[2].len(), 1, "an empty line keeps a run");
        assert_eq!(split_lines(&parse("x").unwrap()).len(), 1);
    }
}
