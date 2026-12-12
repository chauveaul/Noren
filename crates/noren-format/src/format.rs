//! waybar `format` strings: fmt / `std::format` replacement fields (`{}`, `{0}`, `{name}`,
//! `{name:>3}`, `{used:0.1f}`) plus chrono specs for time arguments (`{:%H:%M}`, `{:L%A}`).
//!
//! A [`FormatString`] is parsed once (at config load) and rendered many times. Rendering
//! follows fmt's rules for fill/align/width/precision/type, including its width estimate (wide
//! CJK and emoji count as two columns) and its shortest float output (`1e+20`, `1.5e-05`).
//!
//! Errors (bad syntax, a missing argument, a spec that doesn't fit the value) make
//! [`FormatString::render`] return the format string itself and log once, where waybar would
//! throw.

use std::borrow::Cow;
use std::fmt::Write as _;
use std::sync::atomic::{AtomicBool, Ordering};

use chrono::format::{Item, StrftimeItems};
use chrono::{DateTime, FixedOffset};

pub use chrono::Locale;

/// Why a format string can't be parsed or rendered.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct FormatError {
    pub message: String,
}

fn fail<T>(message: impl Into<String>) -> Result<T, FormatError> {
    Err(FormatError {
        message: message.into(),
    })
}

/// One argument value.
#[derive(Debug, Clone, PartialEq)]
pub enum Value<'a> {
    Int(i64),
    Float(f64),
    Str(Cow<'a, str>),
    Bool(bool),
    /// A point in time, formatted with chrono specs. `zone` replaces `%Z` (chrono only knows
    /// the numeric offset of a `FixedOffset`).
    Time {
        at: DateTime<FixedOffset>,
        zone: Option<Cow<'a, str>>,
    },
    /// waybar's `pow_format`: a quantity shown with an SI or binary prefix (`1.2MiB`,
    /// `340kb`), with its own spec (`{:>}`, `{:=}`, `{:M}`, `{:Gu}`, `{:#3}`, `{:i}`).
    Pow(Pow),
    /// A `std::chrono::seconds` as fmt prints it: `{}` is `123s`; chrono specs take the
    /// duration's fields (`%H`, `%M`, `%S`, `%T`, `%R`, `%Q` the count, `%q` the unit).
    Duration(i64),
}

/// The value behind [`Value::Pow`].
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Pow {
    pub value: i64,
    pub unit: String,
    /// Powers of 1024 (with `Ki`, `Mi`) rather than 1000.
    pub binary: bool,
    /// No decimal when the value divides evenly.
    pub skip_decimal: bool,
    /// Below this power, no decimal.
    pub min_pow_for_decimal: i32,
}

impl Pow {
    pub fn new(value: i64, unit: &str, binary: bool) -> Self {
        Pow {
            value,
            unit: unit.to_string(),
            binary,
            ..Default::default()
        }
    }
}

impl From<Pow> for Value<'_> {
    fn from(p: Pow) -> Self {
        Value::Pow(p)
    }
}

/// Renders a [`Pow`] with its spec text (what follows `:`), as waybar's formatter does.
pub fn format_pow(p: &Pow, spec: &str) -> Result<String, FormatError> {
    let mut chars = spec.chars().peekable();
    let align = match chars.peek() {
        Some(c @ ('>' | '<' | '=')) => {
            let c = *c;
            chars.next();
            Some(c)
        }
        _ => None,
    };
    let (mut scale, mut unit_pref, mut base_pref, mut force_int, mut width) =
        (None, None, None, false, 0usize);
    let mut digits = String::new();
    for c in chars {
        match c {
            '#' | 'k' | 'M' | 'G' | 'T' | 'P' => scale = Some(c),
            'u' | 'U' => unit_pref = Some(c),
            'b' | 'B' => base_pref = Some(c),
            'i' => force_int = true,
            '0'..='9' => digits.push(c),
            _ => return fail("invalid format spec for a size"),
        }
    }
    if !digits.is_empty() {
        width = digits.parse().unwrap_or(usize::MAX);
        if width > MAX_COUNT {
            return fail("width or precision over 4096");
        }
    }
    const UNITS: [&str; 6] = ["", "k", "M", "G", "T", "P"];
    let binary = match base_pref {
        Some('B') => true,
        Some('b') => false,
        _ => p.binary,
    };
    let base: f64 = if binary { 1024.0 } else { 1000.0 };
    let mut div: i64 = 1;
    let mut fraction = p.value as f64;
    let pow = match scale {
        Some(sc) => {
            let pow = "#kMGTP".find(sc).unwrap_or(0);
            for _ in 0..pow {
                div = div.saturating_mul(base as i64);
            }
            fraction /= div as f64;
            pow
        }
        None => {
            let mut pow = 0;
            while pow + 1 < UNITS.len() && fraction / base >= 1.0 {
                fraction /= base;
                div = div.saturating_mul(base as i64);
                pow += 1;
            }
            pow
        }
    };
    let mut precision = if force_int || (p.skip_decimal && div != 0 && p.value % div == 0) {
        0
    } else {
        1
    };
    if !force_int && scale.is_none() && (pow as i32) < p.min_pow_for_decimal {
        precision = 0;
    }
    let hide_unit = unit_pref == Some('u') || (unit_pref.is_none() && scale.is_some());
    let prefix = if scale.is_some() {
        String::new()
    } else {
        format!("{}{}", UNITS[pow], if binary && pow > 0 { "i" } else { "" })
    };
    let unit = if hide_unit { "" } else { p.unit.as_str() };
    let number_width = 3 + precision + usize::from(precision != 0) + usize::from(binary);
    let prefix_col = if scale.is_some() {
        0
    } else {
        1 + usize::from(binary)
    };
    let max_width = number_width + prefix_col + unit.chars().count();
    let fixed = scale.is_some() && width > 0;
    let mut number = format!("{fraction:.precision$}");
    if fixed && number.len() > width {
        number = "#".repeat(width);
    }
    let padding = if scale.is_none() && pow == 0 {
        if binary {
            "  "
        } else {
            " "
        }
    } else {
        ""
    };
    Ok(match align {
        Some('=') => {
            let w = if fixed { width } else { number_width };
            format!("{number:<w$}{padding}{prefix}{unit}")
        }
        _ => {
            let body = if fixed {
                format!("{number:>width$}{prefix}{unit}")
            } else {
                format!("{number}{prefix}{unit}")
            };
            match align {
                Some('>') => format!("{body:>max_width$}"),
                Some('<') => format!("{body:<max_width$}"),
                _ => body,
            }
        }
    })
}

macro_rules! int_from {
    ($($t:ty),*) => {$(
        impl From<$t> for Value<'_> {
            fn from(v: $t) -> Self {
                Value::Int(v as i64)
            }
        }
    )*};
}
int_from!(i8, i16, i32, i64, u8, u16, u32);

impl From<u64> for Value<'_> {
    fn from(v: u64) -> Self {
        Value::Int(i64::try_from(v).unwrap_or(i64::MAX))
    }
}
impl From<usize> for Value<'_> {
    fn from(v: usize) -> Self {
        Value::Int(i64::try_from(v).unwrap_or(i64::MAX))
    }
}
impl From<f64> for Value<'_> {
    fn from(v: f64) -> Self {
        Value::Float(v)
    }
}
impl From<f32> for Value<'_> {
    fn from(v: f32) -> Self {
        Value::Float(f64::from(v))
    }
}
impl From<bool> for Value<'_> {
    fn from(v: bool) -> Self {
        Value::Bool(v)
    }
}
impl<'a> From<&'a str> for Value<'a> {
    fn from(v: &'a str) -> Self {
        Value::Str(Cow::Borrowed(v))
    }
}
impl From<String> for Value<'_> {
    fn from(v: String) -> Self {
        Value::Str(Cow::Owned(v))
    }
}
impl<'a> From<Cow<'a, str>> for Value<'a> {
    fn from(v: Cow<'a, str>) -> Self {
        Value::Str(v)
    }
}
impl From<DateTime<FixedOffset>> for Value<'_> {
    fn from(at: DateTime<FixedOffset>) -> Self {
        Value::Time { at, zone: None }
    }
}

/// The arguments of one render, in order. Named arguments are positional too, as in fmt:
/// `{0}` is the first argument whether or not it has a name.
#[derive(Debug, Clone, Default)]
pub struct Args<'a> {
    values: Vec<(Option<&'a str>, Value<'a>)>,
    locale: Option<Locale>,
}

impl<'a> Args<'a> {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a named argument.
    pub fn arg(mut self, name: &'a str, value: impl Into<Value<'a>>) -> Self {
        self.push(name, value);
        self
    }

    /// Adds an unnamed argument, reachable only by position.
    pub fn positional(mut self, value: impl Into<Value<'a>>) -> Self {
        self.values.push((None, value.into()));
        self
    }

    pub fn push(&mut self, name: &'a str, value: impl Into<Value<'a>>) {
        self.values.push((Some(name), value.into()));
    }

    /// The locale used by chrono specs with the `L` flag (`{:L%A}`). Without one they use the
    /// C locale, like waybar does without `locale`.
    pub fn locale(mut self, locale: Option<Locale>) -> Self {
        self.locale = locale;
        self
    }

    fn get(&self, r: &ArgRef) -> Result<&Value<'a>, FormatError> {
        match r {
            ArgRef::Index(i) => match self.values.get(*i) {
                Some((_, v)) => Ok(v),
                None => fail(format!("argument {i} not found")),
            },
            ArgRef::Name(n) => match self.values.iter().find(|(k, _)| *k == Some(&**n)) {
                Some((_, v)) => Ok(v),
                None => fail(format!("argument '{n}' not found")),
            },
        }
    }
}

/// Turns a POSIX locale name (`fr_FR.UTF-8`, `de_DE@euro`) into a chrono locale. `C`, `POSIX`
/// and unknown names give `None`.
pub fn locale_from_posix(name: &str) -> Option<Locale> {
    let base = name.split(['.', '@']).next()?.trim();
    if base.is_empty() || base == "C" || base == "POSIX" {
        return None;
    }
    Locale::try_from(base).ok()
}

#[derive(Debug, Clone, PartialEq)]
enum ArgRef {
    Index(usize),
    Name(Box<str>),
}

#[derive(Debug, Clone, PartialEq, Default)]
enum Count {
    #[default]
    Unset,
    Fixed(usize),
    Arg(ArgRef),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Align {
    Left,
    Right,
    Center,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sign {
    Minus,
    Plus,
    Space,
}

#[derive(Debug, Clone, PartialEq)]
struct Spec {
    fill: char,
    align: Option<Align>,
    sign: Option<Sign>,
    alt: bool,
    zero: bool,
    width: Count,
    precision: Count,
    locale: bool,
    ty: Option<char>,
    /// Set for chrono specs (`%H:%M`), with `%E`/`%O` modifiers already removed.
    chrono: Option<Box<str>>,
    /// The spec as written, for [`Value::Pow`], which has its own grammar.
    raw: Box<str>,
    /// The spec only makes sense for a size (`{:Mu}`).
    size_only: bool,
}

impl Default for Spec {
    fn default() -> Self {
        Spec {
            fill: ' ',
            align: None,
            sign: None,
            alt: false,
            zero: false,
            width: Count::Unset,
            precision: Count::Unset,
            locale: false,
            ty: None,
            chrono: None,
            raw: "".into(),
            size_only: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Piece {
    Lit(Box<str>),
    Field { arg: ArgRef, spec: Spec },
}

/// What a replacement field refers to, for callers that only compute the arguments a format
/// uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Placeholder<'s> {
    pub name: Option<&'s str>,
    pub index: Option<usize>,
    /// The presentation type (`d`, `f`, `x`, ...), if one is given.
    pub ty: Option<char>,
    /// Whether the spec is a chrono spec, which needs a time argument.
    pub chrono: bool,
}

/// A parsed format string.
#[derive(Debug, Default)]
pub struct FormatString {
    src: String,
    pieces: Vec<Piece>,
    error: Option<FormatError>,
    warned: AtomicBool,
}

impl Clone for FormatString {
    fn clone(&self) -> Self {
        FormatString {
            src: self.src.clone(),
            pieces: self.pieces.clone(),
            error: self.error.clone(),
            warned: AtomicBool::new(self.warned.load(Ordering::Relaxed)),
        }
    }
}

impl PartialEq for FormatString {
    fn eq(&self, other: &Self) -> bool {
        self.src == other.src
    }
}

impl FormatString {
    /// Parses `src`, failing on a syntax error.
    pub fn parse(src: &str) -> Result<Self, FormatError> {
        Ok(FormatString {
            src: src.to_owned(),
            pieces: Parser::new(src).run()?,
            error: None,
            warned: AtomicBool::new(false),
        })
    }

    /// Parses `src`, keeping a syntax error for later: such a string renders as itself.
    pub fn new(src: &str) -> Self {
        match Parser::new(src).run() {
            Ok(pieces) => FormatString {
                src: src.to_owned(),
                pieces,
                error: None,
                warned: AtomicBool::new(false),
            },
            Err(e) => FormatString {
                src: src.to_owned(),
                pieces: Vec::new(),
                error: Some(e),
                warned: AtomicBool::new(false),
            },
        }
    }

    /// The format string as written in the config.
    pub fn source(&self) -> &str {
        &self.src
    }

    pub fn is_empty(&self) -> bool {
        self.src.is_empty()
    }

    /// The syntax error found when parsing, if any.
    pub fn error(&self) -> Option<&FormatError> {
        self.error.as_ref()
    }

    /// The replacement fields, in order.
    pub fn placeholders(&self) -> impl Iterator<Item = Placeholder<'_>> {
        self.pieces.iter().filter_map(|p| match p {
            Piece::Lit(_) => None,
            Piece::Field { arg, spec } => Some(Placeholder {
                name: match arg {
                    ArgRef::Name(n) => Some(&**n),
                    ArgRef::Index(_) => None,
                },
                index: match arg {
                    ArgRef::Index(i) => Some(*i),
                    ArgRef::Name(_) => None,
                },
                ty: spec.ty,
                chrono: spec.chrono.is_some(),
            }),
        })
    }

    /// Whether a field (or a nested width/precision) refers to the named argument.
    pub fn uses(&self, name: &str) -> bool {
        let is = |r: &ArgRef| matches!(r, ArgRef::Name(n) if &**n == name);
        let in_count = |c: &Count| matches!(c, Count::Arg(r) if is(r));
        self.pieces.iter().any(|p| match p {
            Piece::Lit(_) => false,
            Piece::Field { arg, spec } => {
                is(arg) || in_count(&spec.width) || in_count(&spec.precision)
            }
        })
    }

    /// Renders with `args`, reporting any error.
    pub fn try_render(&self, args: &Args) -> Result<String, FormatError> {
        if let Some(e) = &self.error {
            return Err(e.clone());
        }
        let mut out = String::with_capacity(self.src.len() + 16);
        for p in &self.pieces {
            match p {
                Piece::Lit(s) => out.push_str(s),
                Piece::Field { arg, spec } => {
                    let v = args.get(arg)?;
                    let width = count(&spec.width, args)?;
                    let precision = count(&spec.precision, args)?;
                    format_value(&mut out, v, spec, width, precision, args.locale)?;
                }
            }
        }
        Ok(out)
    }

    /// Renders with `args`. On error, returns the format string itself and logs the error
    /// the first time it happens for this string.
    pub fn render(&self, args: &Args) -> String {
        match self.try_render(args) {
            Ok(s) => s,
            Err(e) => {
                if !self.warned.swap(true, Ordering::Relaxed) {
                    tracing::warn!(format = %self.src, "{e}; showing the format string as text");
                }
                self.src.clone()
            }
        }
    }
}

/// The largest width or precision a field may ask for. fmt has no limit, but a bar label never
/// needs more, and `{:55555557555556}` would otherwise try to allocate terabytes of padding.
const MAX_COUNT: usize = 4096;

fn count(c: &Count, args: &Args) -> Result<Option<usize>, FormatError> {
    let n = match c {
        Count::Unset => return Ok(None),
        Count::Fixed(n) => *n,
        Count::Arg(r) => match args.get(r)? {
            Value::Int(n) => match usize::try_from(*n) {
                Ok(n) => n,
                Err(_) => return fail("negative width or precision"),
            },
            _ => return fail("width or precision argument is not an integer"),
        },
    };
    if n > MAX_COUNT {
        return fail("width or precision over 4096");
    }
    Ok(Some(n))
}

// ---------------------------------------------------------------------------------------------
// Parsing

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Indexing {
    Unknown,
    Auto,
    Manual,
}

struct Parser<'s> {
    src: &'s str,
    pos: usize,
    next_auto: usize,
    indexing: Indexing,
}

fn align_of(c: char) -> Option<Align> {
    match c {
        '<' => Some(Align::Left),
        '>' => Some(Align::Right),
        '^' => Some(Align::Center),
        _ => None,
    }
}

fn is_ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

/// fmt's name characters, plus `-` for waybar's documented `{native-path}` (upower), which
/// fmt itself can't parse.
fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-'
}

impl<'s> Parser<'s> {
    fn new(src: &'s str) -> Self {
        Parser {
            src,
            pos: 0,
            next_auto: 0,
            indexing: Indexing::Unknown,
        }
    }

    fn peek(&self) -> Option<char> {
        self.src[self.pos..].chars().next()
    }

    fn peek2(&self) -> Option<char> {
        let mut it = self.src[self.pos..].chars();
        it.next();
        it.next()
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.pos += c.len_utf8();
        Some(c)
    }

    fn error<T>(&self, what: &str) -> Result<T, FormatError> {
        fail(format!("{what} at byte {}", self.pos))
    }

    fn run(mut self) -> Result<Vec<Piece>, FormatError> {
        let mut pieces = Vec::new();
        let mut lit = String::new();
        while let Some(c) = self.peek() {
            match c {
                '{' if self.peek2() == Some('{') => {
                    lit.push('{');
                    self.pos += 2;
                }
                '}' if self.peek2() == Some('}') => {
                    lit.push('}');
                    self.pos += 2;
                }
                '}' => return self.error("unmatched '}'"),
                '{' => {
                    self.pos += 1;
                    if !lit.is_empty() {
                        pieces.push(Piece::Lit(std::mem::take(&mut lit).into()));
                    }
                    pieces.push(self.field()?);
                }
                c => {
                    lit.push(c);
                    self.pos += c.len_utf8();
                }
            }
        }
        if !lit.is_empty() {
            pieces.push(Piece::Lit(lit.into()));
        }
        Ok(pieces)
    }

    fn auto(&mut self) -> Result<ArgRef, FormatError> {
        if self.indexing == Indexing::Manual {
            return self.error("cannot switch from manual to automatic argument indexing");
        }
        self.indexing = Indexing::Auto;
        self.next_auto += 1;
        Ok(ArgRef::Index(self.next_auto - 1))
    }

    fn manual(&mut self, i: usize) -> Result<ArgRef, FormatError> {
        if self.indexing == Indexing::Auto {
            return self.error("cannot switch from automatic to manual argument indexing");
        }
        self.indexing = Indexing::Manual;
        Ok(ArgRef::Index(i))
    }

    /// An argument id up to (not including) the `:` or `}` that ends it.
    fn arg_id(&mut self) -> Result<ArgRef, FormatError> {
        match self.peek() {
            Some(':' | '}') => self.auto(),
            Some(c) if c.is_ascii_digit() => {
                let start = self.pos;
                if c == '0' {
                    self.pos += 1;
                } else {
                    while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                        self.pos += 1;
                    }
                }
                if !matches!(self.peek(), Some(':' | '}')) {
                    return self.error("invalid argument id");
                }
                match self.src[start..self.pos].parse() {
                    Ok(i) => self.manual(i),
                    Err(_) => self.error("argument index too large"),
                }
            }
            Some(c) if is_ident_start(c) => {
                let start = self.pos;
                while self.peek().is_some_and(is_ident) {
                    self.pos += 1;
                }
                if !matches!(self.peek(), Some(':' | '}')) {
                    return self.error("invalid argument name");
                }
                Ok(ArgRef::Name(self.src[start..self.pos].into()))
            }
            Some(_) => self.error("invalid argument id"),
            None => self.error("unterminated replacement field"),
        }
    }

    /// A replacement field, after its `{`.
    fn field(&mut self) -> Result<Piece, FormatError> {
        let arg = self.arg_id()?;
        let spec = if self.peek() == Some(':') {
            self.pos += 1;
            self.spec()?
        } else {
            Spec::default()
        };
        if self.bump() != Some('}') {
            return self.error("unterminated replacement field");
        }
        Ok(Piece::Field { arg, spec })
    }

    fn digits(&mut self) -> Result<Option<usize>, FormatError> {
        let start = self.pos;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.pos += 1;
        }
        if start == self.pos {
            return Ok(None);
        }
        match self.src[start..self.pos].parse() {
            Ok(n) => Ok(Some(n)),
            Err(_) => self.error("number too large"),
        }
    }

    /// A width or precision: digits, or a nested `{}` / `{n}` / `{name}`.
    fn count(&mut self) -> Result<Count, FormatError> {
        if self.peek() == Some('{') {
            self.pos += 1;
            let r = self.arg_id()?;
            if self.bump() != Some('}') {
                return self.error("invalid nested replacement field");
            }
            return Ok(Count::Arg(r));
        }
        Ok(self.digits()?.map_or(Count::Unset, Count::Fixed))
    }

    /// The format spec after `:`, up to (not including) the closing `}`.
    fn spec(&mut self) -> Result<Spec, FormatError> {
        let start = self.pos;
        let rest = &self.src[start..];
        let raw = &rest[..rest.find('}').unwrap_or(rest.len())];
        match self.std_spec() {
            Ok(mut spec) => {
                spec.raw = raw.into();
                Ok(spec)
            }
            // waybar's size formatter has its own spec grammar.
            Err(_) if is_pow_spec(raw) => {
                self.pos = start + raw.len();
                Ok(Spec {
                    raw: raw.into(),
                    size_only: true,
                    ..Spec::default()
                })
            }
            Err(e) => Err(e),
        }
    }

    fn std_spec(&mut self) -> Result<Spec, FormatError> {
        let mut spec = Spec::default();
        // A chrono spec is anything with a `%` conversion before the closing brace.
        let rest = &self.src[self.pos..];
        let end = rest.find('}').unwrap_or(rest.len());
        let chrono = rest[..end].contains('%');

        if let (Some(f), Some(a)) = (self.peek(), self.peek2().and_then(align_of)) {
            if f != '{' && f != '}' {
                spec.fill = f;
                spec.align = Some(a);
                self.bump();
                self.bump();
            }
        }
        if spec.align.is_none() {
            if let Some(a) = self.peek().and_then(align_of) {
                spec.align = Some(a);
                self.pos += 1;
            }
        }
        if !chrono {
            spec.sign = match self.peek() {
                Some('+') => Some(Sign::Plus),
                Some('-') => Some(Sign::Minus),
                Some(' ') => Some(Sign::Space),
                _ => None,
            };
            if spec.sign.is_some() {
                self.pos += 1;
            }
            if self.peek() == Some('#') {
                spec.alt = true;
                self.pos += 1;
            }
            if self.peek() == Some('0') {
                spec.zero = true;
                self.pos += 1;
            }
        }
        spec.width = self.count()?;
        if self.peek() == Some('.') {
            self.pos += 1;
            spec.precision = self.count()?;
            if spec.precision == Count::Unset {
                return self.error("missing precision");
            }
        }
        if self.peek() == Some('L') {
            spec.locale = true;
            self.pos += 1;
        }
        if chrono {
            let rest = &self.src[self.pos..];
            let end = rest.find('}').unwrap_or(rest.len());
            let body = &rest[..end];
            if !body.starts_with('%') {
                return self.error("invalid chrono spec");
            }
            let body = strip_modifiers(body);
            if StrftimeItems::new(&body).any(|i| matches!(i, Item::Error)) {
                return self.error("invalid chrono spec");
            }
            spec.chrono = Some(body.into());
            self.pos += end;
            return Ok(spec);
        }
        match self.peek() {
            Some('}') | None => {}
            Some(c) if "aAbBcdeEfFgGosxX".contains(c) => {
                spec.ty = Some(c);
                self.pos += 1;
            }
            Some(_) => return self.error("invalid format spec"),
        }
        if self.peek() != Some('}') {
            return self.error("invalid format spec");
        }
        Ok(spec)
    }
}

fn is_pow_spec(s: &str) -> bool {
    let body = s.strip_prefix(['>', '<', '=']).unwrap_or(s);
    body.chars().all(|c| "#kMGTPuUbBi0123456789".contains(c))
}

/// Drops the `E`/`O` modifiers (`%Ey`, `%OH`): they only change output in locales with
/// alternative numerals, which chrono doesn't have.
fn strip_modifiers(spec: &str) -> String {
    let mut out = String::with_capacity(spec.len());
    let mut it = spec.chars().peekable();
    while let Some(c) = it.next() {
        out.push(c);
        if c != '%' {
            continue;
        }
        match it.peek() {
            Some('%') => out.push(it.next().unwrap_or('%')),
            Some('E' | 'O') => {
                it.next();
            }
            _ => {}
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Rendering

/// fmt's display-width estimate: one column per code point, two for wide CJK and the emoji
/// blocks. Nerd Font icons (private use area) count as one.
fn char_width(c: char) -> usize {
    let cp = c as u32;
    let wide = cp >= 0x1100
        && (cp <= 0x115f
            || cp == 0x2329
            || cp == 0x232a
            || ((0x2e80..=0xa4cf).contains(&cp) && cp != 0x303f)
            || (0xac00..=0xd7a3).contains(&cp)
            || (0xf900..=0xfaff).contains(&cp)
            || (0xfe10..=0xfe19).contains(&cp)
            || (0xfe30..=0xfe6f).contains(&cp)
            || (0xff00..=0xff60).contains(&cp)
            || (0xffe0..=0xffe6).contains(&cp)
            || (0x20000..=0x2fffd).contains(&cp)
            || (0x30000..=0x3fffd).contains(&cp)
            || (0x1f300..=0x1f64f).contains(&cp)
            || (0x1f900..=0x1f9ff).contains(&cp));
    1 + usize::from(wide)
}

/// The width fmt gives `s` when padding it.
pub fn display_width(s: &str) -> usize {
    s.chars().map(char_width).sum()
}

fn pad(out: &mut String, body: &str, spec: &Spec, width: Option<usize>, default: Align) {
    let have = display_width(body);
    let want = width.unwrap_or(0);
    if want <= have {
        out.push_str(body);
        return;
    }
    let n = want - have;
    let (left, right) = match spec.align.unwrap_or(default) {
        Align::Left => (0, n),
        Align::Right => (n, 0),
        Align::Center => (n / 2, n - n / 2),
    };
    out.extend(std::iter::repeat_n(spec.fill, left));
    out.push_str(body);
    out.extend(std::iter::repeat_n(spec.fill, right));
}

fn format_value(
    out: &mut String,
    v: &Value,
    spec: &Spec,
    width: Option<usize>,
    precision: Option<usize>,
    locale: Option<Locale>,
) -> Result<(), FormatError> {
    if let Value::Pow(p) = v {
        out.push_str(&format_pow(p, &spec.raw)?);
        return Ok(());
    }
    if spec.size_only {
        return fail("size spec on an argument that is not a size");
    }
    if let (Some(cf), Value::Duration(secs)) = (&spec.chrono, v) {
        let body = format_duration(*secs, cf);
        pad(out, &body, spec, width, Align::Left);
        return Ok(());
    }
    if let Some(cf) = &spec.chrono {
        let Value::Time { at, zone } = v else {
            return fail("chrono spec on an argument that is not a time");
        };
        let locale = if spec.locale { locale } else { None };
        let body = format_time(at, zone.as_deref(), cf, locale);
        pad(out, &body, spec, width, Align::Left);
        return Ok(());
    }
    match v {
        Value::Str(s) => format_str(out, s, spec, width, precision),
        Value::Bool(b) => match spec.ty {
            None | Some('s') => format_str(
                out,
                if *b { "true" } else { "false" },
                spec,
                width,
                precision,
            ),
            Some(_) => format_int(out, i64::from(*b), spec, width, precision),
        },
        Value::Int(n) => format_int(out, *n, spec, width, precision),
        Value::Float(f) => format_float(out, *f, spec, width, precision),
        Value::Pow(_) => unreachable!("handled above"),
        Value::Duration(secs) => format_str(out, &format!("{secs}s"), spec, width, precision),
        Value::Time { at, zone } => {
            if spec.sign.is_some() || spec.alt || spec.zero || spec.ty.is_some() {
                return fail("invalid format spec for a time");
            }
            let locale = if spec.locale { locale } else { None };
            let body = format_time(at, zone.as_deref(), "%F %T", locale);
            pad(out, &body, spec, width, Align::Left);
            Ok(())
        }
    }
}

/// fmt's chrono formatting of a duration in seconds.
fn format_duration(secs: i64, spec: &str) -> String {
    let neg = secs < 0;
    let s = secs.unsigned_abs();
    let (h, m, sec) = (s / 3600 % 24, s / 60 % 60, s % 60);
    let mut out = String::new();
    if neg {
        out.push('-');
    }
    let mut it = spec.chars();
    while let Some(c) = it.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('H') => out.push_str(&format!("{h:02}")),
            Some('I') => out.push_str(&format!("{:02}", if h % 12 == 0 { 12 } else { h % 12 })),
            Some('M') => out.push_str(&format!("{m:02}")),
            Some('S') => out.push_str(&format!("{sec:02}")),
            Some('T') => out.push_str(&format!("{h:02}:{m:02}:{sec:02}")),
            Some('R') => out.push_str(&format!("{h:02}:{m:02}")),
            Some('Q') => out.push_str(&s.to_string()),
            Some('q') => out.push('s'),
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('%') => out.push('%'),
            Some(o) => {
                out.push('%');
                out.push(o);
            }
            None => out.push('%'),
        }
    }
    out
}

fn format_time(
    at: &DateTime<FixedOffset>,
    zone: Option<&str>,
    spec: &str,
    locale: Option<Locale>,
) -> String {
    let spec: Cow<str> = match zone {
        Some(zone) if spec.contains("%Z") => {
            let mut s = String::with_capacity(spec.len() + zone.len());
            let mut it = spec.chars().peekable();
            while let Some(c) = it.next() {
                if c != '%' {
                    s.push(c);
                    continue;
                }
                match it.next() {
                    Some('Z') => s.push_str(&zone.replace('%', "%%")),
                    Some(n) => {
                        s.push('%');
                        s.push(n);
                    }
                    None => s.push('%'),
                }
            }
            Cow::Owned(s)
        }
        _ => Cow::Borrowed(spec),
    };
    let mut out = String::new();
    // The spec was validated at parse time, so writing can't fail.
    let _ = match locale {
        Some(l) => write!(out, "{}", at.format_localized(&spec, l)),
        None => write!(out, "{}", at.format(&spec)),
    };
    out
}

fn format_str(
    out: &mut String,
    s: &str,
    spec: &Spec,
    width: Option<usize>,
    precision: Option<usize>,
) -> Result<(), FormatError> {
    if spec.sign.is_some() || spec.alt || spec.zero {
        return fail("format spec needs a numeric argument");
    }
    if !matches!(spec.ty, None | Some('s')) {
        return fail("invalid presentation type for a string");
    }
    let s = match precision {
        Some(p) => match s.char_indices().nth(p) {
            Some((i, _)) => &s[..i],
            None => s,
        },
        None => s,
    };
    pad(out, s, spec, width, Align::Left);
    Ok(())
}

fn sign_prefix(negative: bool, sign: Option<Sign>) -> &'static str {
    match (negative, sign) {
        (true, _) => "-",
        (false, Some(Sign::Plus)) => "+",
        (false, Some(Sign::Space)) => " ",
        _ => "",
    }
}

/// Pads a number: with `0` and no explicit alignment, zeros go between sign/prefix and digits.
fn pad_number(out: &mut String, prefix: &str, digits: &str, spec: &Spec, width: Option<usize>) {
    if spec.zero && spec.align.is_none() {
        let have = prefix.len() + digits.len();
        let want = width.unwrap_or(0);
        out.push_str(prefix);
        out.extend(std::iter::repeat_n('0', want.saturating_sub(have)));
        out.push_str(digits);
        return;
    }
    let body = format!("{prefix}{digits}");
    pad(out, &body, spec, width, Align::Right);
}

fn format_int(
    out: &mut String,
    n: i64,
    spec: &Spec,
    width: Option<usize>,
    precision: Option<usize>,
) -> Result<(), FormatError> {
    if precision.is_some() {
        return fail("precision not allowed for an integer");
    }
    let ty = spec.ty.unwrap_or('d');
    if ty == 'c' {
        if spec.sign.is_some() || spec.alt || spec.zero {
            return fail("invalid format spec for a character");
        }
        let c = u32::try_from(n)
            .ok()
            .and_then(char::from_u32)
            .ok_or_else(|| FormatError {
                message: format!("{n} is not a character"),
            })?;
        pad(out, c.encode_utf8(&mut [0; 4]), spec, width, Align::Left);
        return Ok(());
    }
    let mag = i128::from(n).unsigned_abs();
    let (digits, alt) = match ty {
        'd' => (mag.to_string(), ""),
        'x' => (format!("{mag:x}"), "0x"),
        'X' => (format!("{mag:X}"), "0X"),
        'o' => (format!("{mag:o}"), if mag == 0 { "" } else { "0" }),
        'b' => (format!("{mag:b}"), "0b"),
        'B' => (format!("{mag:b}"), "0B"),
        _ => return fail("invalid presentation type for an integer"),
    };
    let mut prefix = sign_prefix(n < 0, spec.sign).to_owned();
    if spec.alt {
        prefix.push_str(alt);
    }
    pad_number(out, &prefix, &digits, spec, width);
    Ok(())
}

/// `1.5e-5` (Rust) → `1.5e-05` (fmt / printf).
fn fix_exponent(s: &str) -> String {
    let Some((mant, exp)) = s.split_once('e') else {
        return s.to_owned();
    };
    let exp: i32 = exp.parse().unwrap_or(0);
    let sign = if exp < 0 { '-' } else { '+' };
    format!("{mant}e{sign}{:02}", exp.unsigned_abs())
}

fn exponent_of(s: &str) -> i32 {
    s.split_once('e')
        .and_then(|(_, e)| e.parse().ok())
        .unwrap_or(0)
}

fn strip_zeros(s: &str) -> &str {
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.')
    } else {
        s
    }
}

/// fmt's default: the shortest digits that round-trip, in exponent form outside 1e-4..1e16.
fn shortest(a: f64) -> String {
    if a == 0.0 {
        return "0".into();
    }
    let e = format!("{a:e}");
    let x = exponent_of(&e);
    if !(-4..16).contains(&x) {
        fix_exponent(&e)
    } else {
        format!("{a}")
    }
}

/// `%g` with `p` significant digits.
fn general(a: f64, p: usize, alt: bool) -> String {
    let p = p.max(1);
    let e = format!("{:.*e}", p - 1, a);
    let x = if a == 0.0 { 0 } else { exponent_of(&e) };
    if x >= -4 && x < p as i32 {
        let s = format!("{:.*}", (p as i32 - 1 - x) as usize, a);
        if alt {
            s
        } else {
            strip_zeros(&s).to_owned()
        }
    } else {
        let (mant, _) = e.split_once('e').unwrap_or((&e, "0"));
        let mant = if alt { mant } else { strip_zeros(mant) };
        fix_exponent(&format!("{mant}e{x}"))
    }
}

fn format_float(
    out: &mut String,
    f: f64,
    spec: &Spec,
    width: Option<usize>,
    precision: Option<usize>,
) -> Result<(), FormatError> {
    let ty = spec.ty;
    if !matches!(ty, None | Some('e' | 'E' | 'f' | 'F' | 'g' | 'G')) {
        return fail("invalid presentation type for a floating-point number");
    }
    let negative = f.is_sign_negative() && !f.is_nan();
    let prefix = sign_prefix(negative, spec.sign);
    let upper = matches!(ty, Some('E' | 'F' | 'G'));
    if !f.is_finite() {
        let body = if f.is_nan() { "nan" } else { "inf" };
        let body = if upper {
            body.to_uppercase()
        } else {
            body.to_owned()
        };
        let plain = Spec {
            zero: false,
            ..spec.clone()
        };
        pad_number(out, prefix, &body, &plain, width);
        return Ok(());
    }
    let a = f.abs();
    let mut body = match (ty, precision) {
        (None, None) => shortest(a),
        (None, Some(p)) | (Some('g' | 'G'), Some(p)) => general(a, p, spec.alt),
        (Some('g' | 'G'), None) => general(a, 6, spec.alt),
        (Some('e' | 'E'), p) => fix_exponent(&format!("{:.*e}", p.unwrap_or(6), a)),
        (_, p) => format!("{:.*}", p.unwrap_or(6), a),
    };
    if spec.alt && !body.contains('.') {
        match body.find('e') {
            Some(i) => body.insert(i, '.'),
            None => body.push('.'),
        }
    }
    if upper {
        body.make_ascii_uppercase();
    }
    pad_number(out, prefix, &body, spec, width);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_like_fmt_chrono() {
        let args = Args::new().arg("t", Value::Duration(3725));
        assert_eq!(FormatString::new("{t}").render(&args), "3725s");
        assert_eq!(FormatString::new("{t:%M:%S}").render(&args), "02:05");
        assert_eq!(FormatString::new("{t:%H:%M:%S}").render(&args), "01:02:05");
        assert_eq!(FormatString::new("{t:%T}").render(&args), "01:02:05");
    }

    // Found by the format_parse fuzz target: a huge width allocated terabytes of padding.
    #[test]
    fn huge_widths_fail_instead_of_allocating() {
        let args = Args::new().positional(3).arg("w", 1i64 << 40);
        for src in [
            "{:55555557555556}",
            "{:.55555557555556}",
            "{:{w}}",
            "{0:>{w}}",
        ] {
            let f = FormatString::new(src);
            assert!(f.try_render(&args).is_err(), "{src}");
            assert_eq!(f.render(&args), src);
        }
        let size = Pow::new(1536, "B", true);
        assert!(format_pow(&size, ">8kiB").is_ok());
        assert!(format_pow(&size, ">99999999999kiB").is_err());
        assert_eq!(FormatString::new("{:>4096}").render(&args).len(), 4096);
    }

    #[test]
    fn hyphenated_names_render() {
        let f = FormatString::new("{native-path} {x:->4}");
        let args = Args::new().arg("native-path", "BAT0").arg("x", 7i64);
        assert_eq!(f.render(&args), "BAT0 ---7");
    }

    // waybar's test/utils/format.cpp, case for case.
    #[test]
    fn pow_format_matches_waybar() {
        let a = |spec: &str| {
            FormatString::parse(&format!("{{:{spec}}}"))
                .unwrap()
                .render(&Args::new().positional(Pow::new(1536, "B", true)))
        };
        let b = |spec: &str| {
            FormatString::parse(&format!("{{:{spec}}}"))
                .unwrap()
                .render(&Args::new().positional(Pow::new(1_500_000, "b/s", false)))
        };
        let plain = |p: Pow| FormatString::new("{}").render(&Args::new().positional(p));
        assert_eq!(plain(Pow::new(1536, "B", true)), "1.5kiB");
        assert_eq!(plain(Pow::new(1_500_000, "b/s", false)), "1.5Mb/s");
        assert_eq!(plain(Pow::new(500, "B", false)), "500.0B");
        for (spec, want) in [
            ("u", "1.5ki"),
            ("U", "1.5kiB"),
            ("i", "2kiB"),
            ("iu", "2ki"),
            ("#", "1536.0"),
            ("#U", "1536.0B"),
            ("#i", "1536"),
            ("k", "1.5"),
            ("kU", "1.5B"),
            ("ki", "2"),
            ("M", "0.0"),
            ("MU", "0.0B"),
            ("b", "1.5kB"),
            ("bu", "1.5k"),
            ("b#", "1536.0"),
            ("=3#", "###"),
            ("=6#", "1536.0"),
            ("=3#U", "###B"),
            ("=6#U", "1536.0B"),
            ("=#3", "###"),
            (">u", "   1.5ki"),
            (">", "   1.5kiB"),
            ("<", "1.5kiB   "),
            ("=", "1.5   kiB"),
            (">9", "   1.5kiB"),
        ] {
            assert_eq!(a(spec), want, "{{:{spec}}} of 1536 B");
        }
        for (spec, want) in [
            ("u", "1.5M"),
            ("U", "1.5Mb/s"),
            ("i", "2Mb/s"),
            ("#", "1500000.0"),
            ("#U", "1500000.0b/s"),
            ("k", "1500.0"),
            ("kU", "1500.0b/s"),
            ("ki", "1500"),
            ("G", "0.0"),
            ("B", "1.4Mib/s"),
            ("Bu", "1.4Mi"),
            ("Bk", "1464.8"),
            ("BkU", "1464.8b/s"),
            ("=4k#", "####"),
            ("=6kiU", "1500  b/s"),
            (">ki", "1500"),
        ] {
            assert_eq!(b(spec), want, "{{:{spec}}} of 1.5 Mb/s");
        }
        // A size spec on anything else is an error, not a crash.
        assert!(FormatString::parse("{:Mu}")
            .unwrap()
            .try_render(&Args::new().positional(3))
            .is_err());
    }

    #[test]
    fn modifiers_are_dropped() {
        assert_eq!(strip_modifiers("%OH:%EY %%O"), "%H:%Y %%O");
    }

    #[test]
    fn widths() {
        assert_eq!(display_width("abc"), 3);
        assert_eq!(display_width("日本"), 4);
        assert_eq!(display_width("🔋\u{f240}"), 3);
    }

    #[test]
    fn general_format() {
        assert_eq!(general(16.0, 1, false), "2e+01");
        assert_eq!(general(3.14259, 3, false), "3.14");
        assert_eq!(general(16.0, 6, true), "16.0000");
        assert_eq!(general(0.0, 6, false), "0");
        assert_eq!(general(1e20, 6, false), "1e+20");
        assert_eq!(general(0.0001, 6, false), "0.0001");
    }

    #[test]
    fn shortest_format() {
        assert_eq!(shortest(1e16), "1e+16");
        assert_eq!(shortest(1234567890123456.0), "1234567890123456");
        assert_eq!(shortest(0.0001), "0.0001");
        assert_eq!(shortest(0.00001), "1e-05");
    }

    #[test]
    fn placeholders_and_uses() {
        let f = FormatString::parse("{icon} {capacity:{w}}% {:%H} {0}").unwrap_err();
        assert!(f.message.contains("manual"), "{f}");
        let f = FormatString::parse("{icon} {capacity:>{w}.{p}f}% {:%H}").unwrap();
        let p: Vec<_> = f.placeholders().collect();
        assert_eq!(p.len(), 3);
        assert_eq!(p[0].name, Some("icon"));
        assert_eq!(p[1].ty, Some('f'));
        assert!(p[2].chrono);
        assert_eq!(p[2].index, Some(0));
        assert!(f.uses("w") && f.uses("p") && f.uses("icon") && !f.uses("volume"));
    }

    #[test]
    fn errors_render_the_source_once() {
        let f = FormatString::new("{capacity");
        assert!(f.error().is_some());
        assert_eq!(f.render(&Args::new()), "{capacity");
        let f = FormatString::new("{nope}%");
        assert!(f.error().is_none());
        assert_eq!(f.render(&Args::new()), "{nope}%");
        assert!(f.warned.load(Ordering::Relaxed));
    }

    #[test]
    fn locales() {
        assert!(locale_from_posix("fr_FR.UTF-8").is_some());
        assert!(locale_from_posix("de_DE@euro").is_some());
        assert!(locale_from_posix("C").is_none());
        assert!(locale_from_posix("POSIX").is_none());
        assert!(locale_from_posix("xx_YY").is_none());
    }
}
