//! Stylesheets: rules, `@define-color`, `@import`, `@keyframes`, `@media
//! (prefers-color-scheme)` and the `@noren-display "Name" { … }` extension. Errors never abort
//! the sheet: the offending rule or declaration is dropped and a diagnostic recorded, as GTK does.

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};

use cssparser::{
    AtRuleParser, CowRcStr, DeclarationParser, Delimiter, Parser, ParserState, QualifiedRuleParser,
    RuleBodyItemParser, RuleBodyParser, SourceLocation, StyleSheetParser, Token,
};

use crate::color::{parse_color, ColorExpr};
use crate::error::{custom, describe, CssError, Diagnostic, PResult, Severity};
use crate::properties::{
    parse_property, DeclValue, Declaration, Parsed, Prop, Unsupported, Value, Wide,
};
use crate::selector::{parse_selector_list, Selector};
use crate::theme;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorScheme {
    Light,
    Dark,
}

/// macOS accessibility display settings, for `@media (prefers-reduced-motion)`,
/// `(prefers-contrast)` and `(prefers-reduced-transparency)`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Prefs {
    pub reduced_motion: bool,
    pub more_contrast: bool,
    pub reduced_transparency: bool,
}

/// One accessibility media feature.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pref {
    ReducedMotion,
    MoreContrast,
    ReducedTransparency,
}

impl Prefs {
    pub fn get(&self, p: Pref) -> bool {
        match p {
            Pref::ReducedMotion => self.reduced_motion,
            Pref::MoreContrast => self.more_contrast,
            Pref::ReducedTransparency => self.reduced_transparency,
        }
    }
}

/// A parsed `@media` query: what it needs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Media {
    pub scheme: Option<ColorScheme>,
    /// Each feature with the value it needs (`reduce` → true, `no-preference` → false).
    pub prefs: Vec<(Pref, bool)>,
}

/// When a rule applies, from enclosing `@media` / `@noren-display` blocks.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Condition {
    pub scheme: Option<ColorScheme>,
    pub prefs: Vec<(Pref, bool)>,
    pub display: Option<String>,
}

impl Condition {
    pub fn applies(&self, scheme: ColorScheme, display: Option<&str>) -> bool {
        self.applies_with(scheme, Prefs::default(), display)
    }

    pub fn applies_with(&self, scheme: ColorScheme, prefs: Prefs, display: Option<&str>) -> bool {
        self.scheme.is_none_or(|s| s == scheme)
            && self.prefs.iter().all(|(p, want)| prefs.get(*p) == *want)
            && self
                .display
                .as_deref()
                .is_none_or(|pat| display.is_some_and(|d| glob_match(pat, d)))
    }
}

/// Case-insensitive glob with `*` and `?`, for `@noren-display` and `output` patterns.
pub fn glob_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let t: Vec<char> = text.to_lowercase().chars().collect();
    // Iterative matcher with single-star backtracking: O(p·t), no recursion.
    let (mut pi, mut ti, mut star, mut mark) = (0, 0, None, 0);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ti;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|&c| c == '*')
}

#[derive(Clone, Debug)]
pub struct Rule {
    pub selectors: Vec<Selector>,
    pub declarations: Vec<Declaration>,
    /// `all: …` inside this rule, applied before its other declarations.
    pub all: Option<(Wide, bool)>,
    pub condition: Condition,
    /// Source order across the sheet and its imports.
    pub order: u32,
}

#[derive(Clone, Debug)]
pub struct Keyframe {
    /// 0..=1
    pub offset: f32,
    pub declarations: Vec<Declaration>,
}

/// One selector's matches in a style tree (see [`Stylesheet::coverage`]).
#[derive(Clone, Debug, PartialEq)]
pub struct SelectorCoverage {
    pub selector: String,
    /// Nodes it matches now.
    pub now: usize,
    /// Nodes it matches with `:hover`, `:active`, `:focus`, `:checked` and `:disabled` true.
    pub any_state: usize,
}

/// `noren msg inspect --selectors`: one line per selector (✓ matches now, ~ only on hover or
/// another pointer state, · matches nothing), unmatched ones last.
pub fn coverage_report(cov: &[SelectorCoverage]) -> String {
    let unmatched = cov.iter().filter(|c| c.any_state == 0).count();
    let mut out = format!(
        "{} selector(s): {} match, {} only in a pointer state, {unmatched} match nothing now\n",
        cov.len(),
        cov.iter().filter(|c| c.now > 0).count(),
        cov.iter().filter(|c| c.now == 0 && c.any_state > 0).count(),
    );
    let mut sorted: Vec<&SelectorCoverage> = cov.iter().collect();
    sorted.sort_by_key(|c| (c.any_state == 0, c.now == 0));
    for c in sorted {
        let (mark, n) = match (c.now, c.any_state) {
            (0, 0) => ('·', 0),
            (0, n) => ('~', n),
            (n, _) => ('✓', n),
        };
        out.push_str(&format!("{mark} {n:>3}  {}\n", c.selector));
    }
    out
}

#[derive(Clone, Debug, Default)]
pub struct Stylesheet {
    pub rules: Vec<Rule>,
    /// `@define-color`s; the last definition of a name wins.
    pub defines: HashMap<String, ColorExpr>,
    pub keyframes: HashMap<String, Vec<Keyframe>>,
    pub diagnostics: Vec<Diagnostic>,
    /// Every file read (the sheet and its imports), for reload watching.
    pub files: Vec<PathBuf>,
    pub has_sibling_combinators: bool,
}

impl Stylesheet {
    /// Parse CSS text. `@import`s are read from disk relative to `file`.
    pub fn parse(css: &str, file: Option<&Path>) -> Stylesheet {
        Self::parse_with(css, file, &mut |p: &Path| std::fs::read_to_string(p))
    }

    /// Read and parse a stylesheet file.
    pub fn load(path: &Path) -> io::Result<Stylesheet> {
        let css = std::fs::read_to_string(path)?;
        Ok(Self::parse(&css, Some(path)))
    }

    /// Parse with a custom file loader (tests, in-memory sheets).
    pub fn parse_with(
        css: &str,
        file: Option<&Path>,
        loader: &mut dyn FnMut(&Path) -> io::Result<String>,
    ) -> Stylesheet {
        let mut sheet = Stylesheet::default();
        if let Some(f) = file {
            sheet.files.push(f.to_path_buf());
        }
        let mut cx = Context {
            sheet: &mut sheet,
            loader,
            file: file.map(Path::to_path_buf),
            import_stack: file.map(|f| vec![normalize(f)]).unwrap_or_default(),
            condition: Condition::default(),
            order: 0,
        };
        cx.parse_text(css);
        sheet.check_color_references();
        sheet.has_sibling_combinators = sheet
            .rules
            .iter()
            .flat_map(|r| &r.selectors)
            .any(Selector::has_sibling_combinator);
        sheet
    }

    /// Selector coverage against a style tree (NORE-425): every distinct selector in source
    /// order, with how many nodes it matches now and in some pointer state. A selector that
    /// matches nothing either waits for a state class (`.critical`, `.urgent`) or names nodes
    /// noren doesn't have.
    pub fn coverage(&self, tree: &crate::StyleTree) -> Vec<SelectorCoverage> {
        let nodes = tree.preorder();
        let mut out: Vec<SelectorCoverage> = vec![];
        for sel in self.rules.iter().flat_map(|r| &r.selectors) {
            let text = sel.to_string();
            if out.iter().any(|c| c.selector == text) {
                continue;
            }
            out.push(SelectorCoverage {
                now: nodes.iter().filter(|&&n| sel.matches(tree, n)).count(),
                any_state: nodes
                    .iter()
                    .filter(|&&n| sel.matches_in_any_state(tree, n))
                    .count(),
                selector: text,
            });
        }
        out
    }

    /// Whether any rule's selector names one of these element names (`menu`, `menuitem`):
    /// a style written for GTK's menus, so noren draws them itself (NORE-252).
    pub fn mentions_element(&self, names: &[&str]) -> bool {
        self.rules
            .iter()
            .flat_map(|r| &r.selectors)
            .flat_map(|s| &s.parts)
            .any(|(c, _)| c.name.as_deref().is_some_and(|n| names.contains(&n)))
    }

    /// Every distinct `font-family` list (from `font-family` and `font`), in source order, for
    /// `noren doctor`'s font check (NORE-427).
    pub fn font_families(&self) -> Vec<Vec<String>> {
        let mut out: Vec<Vec<String>> = vec![];
        let decls = self.rules.iter().flat_map(|r| &r.declarations).chain(
            self.keyframes
                .values()
                .flatten()
                .flat_map(|k| &k.declarations),
        );
        for d in decls {
            if let (Prop::FontFamily, DeclValue::Value(Value::Families(f))) = (&d.prop, &d.value) {
                if !out.contains(f) {
                    out.push(f.clone());
                }
            }
        }
        out
    }

    /// Diagnostics at or above a severity.
    pub fn diagnostics_at_least(&self, s: Severity) -> impl Iterator<Item = &Diagnostic> {
        self.diagnostics.iter().filter(move |d| d.severity >= s)
    }

    fn check_color_references(&mut self) {
        let mut missing: HashSet<String> = HashSet::new();
        let mut check = |c: &ColorExpr, defines: &HashMap<String, ColorExpr>| {
            let mut names = vec![];
            c.referenced_names(&mut names);
            for n in names {
                if !defines.contains_key(n) && !theme::is_theme_color(n) {
                    missing.insert(n.to_string());
                }
            }
        };
        for c in self.defines.values() {
            check(c, &self.defines);
        }
        for r in &self.rules {
            for d in &r.declarations {
                if let DeclValue::Value(v) = &d.value {
                    for c in value_colors(v) {
                        check(c, &self.defines);
                    }
                }
            }
        }
        let mut missing: Vec<_> = missing.into_iter().collect();
        missing.sort();
        for n in missing {
            self.diagnostics.push(Diagnostic {
                severity: Severity::Warning,
                file: self.files.first().cloned(),
                line: 0,
                column: 0,
                message: format!("color `@{n}` is used but never defined with @define-color"),
            });
        }
    }
}

/// Every color expression inside a value.
pub(crate) fn value_colors(v: &Value) -> Vec<&ColorExpr> {
    use crate::values::{Gradient, Image};
    let mut out = vec![];
    match v {
        Value::Color(c) => out.push(c),
        Value::OptColor(Some(c)) => out.push(c),
        Value::Shadows(s) => out.extend(s.iter().map(|s| &s.color)),
        Value::Images(imgs) => {
            for i in imgs {
                if let Image::Gradient(
                    Gradient::Linear { stops, .. } | Gradient::Radial { stops, .. },
                ) = i
                {
                    out.extend(stops.iter().map(|s| &s.color));
                }
            }
        }
        _ => {}
    }
    out
}

fn normalize(p: &Path) -> PathBuf {
    p.canonicalize().unwrap_or_else(|_| p.to_path_buf())
}

fn expand_home(s: &str) -> PathBuf {
    if let Some(rest) = s.strip_prefix("~/") {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join(rest);
        }
    }
    PathBuf::from(s)
}

struct Context<'a> {
    sheet: &'a mut Stylesheet,
    loader: &'a mut dyn FnMut(&Path) -> io::Result<String>,
    file: Option<PathBuf>,
    import_stack: Vec<PathBuf>,
    condition: Condition,
    order: u32,
}

impl Context<'_> {
    fn diag(&mut self, severity: Severity, loc: SourceLocation, msg: impl Into<String>) {
        self.sheet
            .diagnostics
            .push(Diagnostic::at(severity, self.file.clone(), loc, msg));
    }

    fn parse_text(&mut self, css: &str) {
        let mut parser = Parser::new(css);
        let mut errors = vec![];
        for result in StyleSheetParser::new(&mut parser, &mut TopLevel { cx: self }) {
            if let Err((e, slice, eloc)) = result {
                let (msg, loc) = describe(&e, eloc);
                let snippet: String = slice.trim().chars().take(60).collect();
                errors.push((loc, format!("{msg}; ignoring `{snippet}`")));
            }
        }
        for (loc, msg) in errors {
            self.diag(Severity::Error, loc, msg);
        }
    }

    fn import(&mut self, target: &str, loc: SourceLocation) {
        let target = target.strip_prefix("file://").unwrap_or(target);
        let mut path = expand_home(target);
        if path.is_relative() {
            if let Some(dir) = self.file.as_ref().and_then(|f| f.parent()) {
                path = dir.join(path);
            }
        }
        let key = normalize(&path);
        if self.import_stack.contains(&key) {
            self.diag(
                Severity::Error,
                loc,
                format!("@import cycle: {} imports itself", path.display()),
            );
            return;
        }
        match (self.loader)(&path) {
            Ok(text) => {
                self.sheet.files.push(path.clone());
                let saved_file = self.file.replace(path);
                self.import_stack.push(key);
                self.parse_text(&text);
                self.import_stack.pop();
                self.file = saved_file;
            }
            Err(e) => self.diag(
                Severity::Error,
                loc,
                format!("cannot @import {}: {e}", path.display()),
            ),
        }
    }

    /// Parse a `{ decl; decl }` block into declarations, recording diagnostics.
    fn parse_declarations(
        &mut self,
        input: &mut Parser<'_>,
    ) -> (Vec<Declaration>, Option<(Wide, bool)>) {
        let mut decls = vec![];
        let mut all = None;
        let mut errors = vec![];
        let mut unsupported = vec![];
        for item in RuleBodyParser::new(input, &mut DeclParser) {
            match item {
                Ok(DeclOutcome::Decls(d)) => decls.extend(d),
                Ok(DeclOutcome::All(w, imp)) => all = Some((w, imp)),
                Ok(DeclOutcome::Unsupported(name, kind, loc)) => {
                    unsupported.push((name, kind, loc))
                }
                Err((e, slice, eloc)) => {
                    let (msg, loc) = describe(&e, eloc);
                    let snippet: String = slice.trim().chars().take(60).collect();
                    errors.push((loc, format!("{msg}; ignoring `{snippet}`")));
                }
            }
        }
        for (loc, msg) in errors {
            self.diag(Severity::Error, loc, msg);
        }
        for (name, kind, loc) in unsupported {
            match kind {
                Unsupported::Silent => self.diag(
                    Severity::Info,
                    loc,
                    format!("`{name}` has no effect in noren"),
                ),
                Unsupported::NotGtk => self.diag(
                    Severity::Warning,
                    loc,
                    format!("`{name}` is not supported (GTK 3 and waybar ignore it too)"),
                ),
                Unsupported::Unknown => {
                    self.diag(Severity::Warning, loc, format!("unknown property `{name}`"))
                }
            }
        }
        (decls, all)
    }
}

enum Prelude {
    DefineColor(String, ColorExpr),
    Import(String),
    Keyframes(String),
    Media(Option<Media>),
    Display(String),
}

struct TopLevel<'a, 'b> {
    cx: &'a mut Context<'b>,
}

impl<'i> AtRuleParser<'i> for TopLevel<'_, '_> {
    type Prelude = (Prelude, SourceLocation);
    type AtRule = ();
    type Error = CssError;

    fn parse_prelude(
        &mut self,
        name: CowRcStr<'i>,
        input: &mut Parser<'i>,
    ) -> PResult<Self::Prelude> {
        let location = input.current_source_location();
        let prelude = match name.to_ascii_lowercase().as_str() {
            "define-color" => {
                let n = input.expect_ident()?.to_string();
                let c = parse_color(input)?;
                Prelude::DefineColor(n, c)
            }
            "import" => {
                let url = input.expect_url_or_string()?.to_string();
                // Media queries on @import are accepted and ignored.
                while input.next().is_ok() {}
                Prelude::Import(url)
            }
            "keyframes" | "-webkit-keyframes" | "-gtk-keyframes" => {
                Prelude::Keyframes(input.expect_ident_or_string()?.to_string())
            }
            "media" => Prelude::Media(parse_media(input)?),
            "noren-display" => Prelude::Display(input.expect_ident_or_string()?.to_string()),
            other => {
                while input.next().is_ok() {}
                return Err(custom(location, format!("unsupported at-rule `@{other}`")));
            }
        };
        Ok((prelude, location))
    }

    fn rule_without_block(
        &mut self,
        prelude: Self::Prelude,
        _start: &ParserState,
    ) -> Result<(), ()> {
        match prelude {
            (Prelude::DefineColor(name, color), _) => {
                self.cx.sheet.defines.insert(name, color);
                Ok(())
            }
            (Prelude::Import(url), loc) => {
                self.cx.import(&url, loc);
                Ok(())
            }
            _ => Err(()),
        }
    }

    fn parse_block(
        &mut self,
        prelude: Self::Prelude,
        _start: &ParserState,
        input: &mut Parser<'i>,
    ) -> PResult<()> {
        let (prelude, loc) = prelude;
        match prelude {
            Prelude::Keyframes(name) => {
                let frames = parse_keyframes(self.cx, input);
                self.cx.sheet.keyframes.insert(name, frames);
                Ok(())
            }
            Prelude::Media(media) => {
                let saved = self.cx.condition.clone();
                match media {
                    Some(m) => {
                        if m.scheme.is_some() {
                            self.cx.condition.scheme = m.scheme;
                        }
                        self.cx.condition.prefs.extend(m.prefs);
                    }
                    None => {
                        // A media query we can't evaluate: skip its rules.
                        self.cx.diag(
                            Severity::Warning,
                            loc,
                            "only `@media` with `prefers-color-scheme`, `prefers-reduced-motion`, `prefers-contrast` or `prefers-reduced-transparency` is supported; skipping block",
                        );
                        while input.next().is_ok() {}
                        return Ok(());
                    }
                }
                self.nested_rules(input);
                self.cx.condition = saved;
                Ok(())
            }
            Prelude::Display(name) => {
                let saved = self.cx.condition.clone();
                self.cx.condition.display = Some(name);
                self.nested_rules(input);
                self.cx.condition = saved;
                Ok(())
            }
            Prelude::DefineColor(..) | Prelude::Import(_) => Err(custom(loc, "unexpected block")),
        }
    }
}

impl TopLevel<'_, '_> {
    fn nested_rules(&mut self, input: &mut Parser<'_>) {
        let mut errors = vec![];
        for r in RuleBodyParser::new(input, self) {
            if let Err((e, slice, eloc)) = r {
                let (msg, loc) = describe(&e, eloc);
                let snippet: String = slice.trim().chars().take(60).collect();
                errors.push((loc, format!("{msg}; ignoring `{snippet}`")));
            }
        }
        for (loc, msg) in errors {
            self.cx.diag(Severity::Error, loc, msg);
        }
    }
}

impl<'i> QualifiedRuleParser<'i> for TopLevel<'_, '_> {
    type Prelude = Vec<Selector>;
    type QualifiedRule = ();
    type Error = CssError;

    fn parse_prelude(&mut self, input: &mut Parser<'i>) -> PResult<Vec<Selector>> {
        parse_selector_list(input)
    }

    fn parse_block(
        &mut self,
        selectors: Vec<Selector>,
        _start: &ParserState,
        input: &mut Parser<'i>,
    ) -> PResult<()> {
        let (declarations, all) = self.cx.parse_declarations(input);
        let order = self.cx.order;
        self.cx.order += 1;
        self.cx.sheet.rules.push(Rule {
            selectors,
            declarations,
            all,
            condition: self.cx.condition.clone(),
            order,
        });
        Ok(())
    }
}

impl<'i> DeclarationParser<'i> for TopLevel<'_, '_> {
    type Declaration = ();
    type Error = CssError;
}

impl<'i> RuleBodyItemParser<'i, (), CssError> for TopLevel<'_, '_> {
    fn parse_declarations(&self) -> bool {
        false
    }
    fn parse_qualified(&self) -> bool {
        true
    }
}

fn parse_media<'i>(input: &mut Parser<'i>) -> PResult<Option<Media>> {
    let mut media = Media::default();
    let mut ok = true;
    while !input.is_exhausted() {
        match input.next()?.clone() {
            Token::ParenthesisBlock => {
                let parsed = input.parse_nested_block(|i| -> PResult<Option<Media>> {
                    let feature = i.expect_ident()?.to_ascii_lowercase();
                    let mut m = Media::default();
                    if i.expect_colon().is_err() {
                        while i.next().is_ok() {}
                        return Ok(None);
                    }
                    let value = i.expect_ident()?.to_ascii_lowercase();
                    let pref = |p: Pref, on: &str| match value.as_str() {
                        v if v == on => Some((p, true)),
                        "no-preference" => Some((p, false)),
                        _ => None,
                    };
                    match feature.as_str() {
                        "prefers-color-scheme" => {
                            m.scheme = match value.as_str() {
                                "dark" => Some(ColorScheme::Dark),
                                "light" => Some(ColorScheme::Light),
                                _ => return Ok(None),
                            }
                        }
                        "prefers-reduced-motion" => {
                            m.prefs.extend(pref(Pref::ReducedMotion, "reduce"))
                        }
                        "prefers-contrast" => m.prefs.extend(pref(Pref::MoreContrast, "more")),
                        "prefers-reduced-transparency" => {
                            m.prefs.extend(pref(Pref::ReducedTransparency, "reduce"))
                        }
                        _ => return Ok(None),
                    }
                    if m.scheme.is_none() && m.prefs.is_empty() {
                        return Ok(None);
                    }
                    Ok(Some(m))
                })?;
                match parsed {
                    Some(m) => {
                        media.scheme = m.scheme.or(media.scheme);
                        media.prefs.extend(m.prefs);
                    }
                    None => ok = false,
                }
            }
            Token::Ident(ref i)
                if matches!(
                    i.to_ascii_lowercase().as_str(),
                    "screen" | "all" | "and" | "only"
                ) => {}
            _ => ok = false,
        }
    }
    Ok(
        if ok && (media.scheme.is_some() || !media.prefs.is_empty()) {
            Some(media)
        } else {
            None
        },
    )
}

fn parse_keyframes(cx: &mut Context<'_>, input: &mut Parser<'_>) -> Vec<Keyframe> {
    let mut frames = vec![];
    let mut errors = vec![];
    for r in RuleBodyParser::new(
        input,
        &mut KeyframesParser {
            cx: &mut *cx,
            out: &mut frames,
        },
    ) {
        if let Err((e, slice, eloc)) = r {
            let (msg, loc) = describe(&e, eloc);
            errors.push((loc, format!("{msg}; ignoring keyframe `{}`", slice.trim())));
        }
    }
    for (loc, msg) in errors {
        cx.diag(Severity::Error, loc, msg);
    }
    frames.sort_by(|a, b| a.offset.total_cmp(&b.offset));
    frames
}

struct KeyframesParser<'a, 'b> {
    cx: &'a mut Context<'b>,
    out: &'a mut Vec<Keyframe>,
}

impl<'i> QualifiedRuleParser<'i> for KeyframesParser<'_, '_> {
    type Prelude = Vec<f32>;
    type QualifiedRule = ();
    type Error = CssError;

    fn parse_prelude(&mut self, input: &mut Parser<'i>) -> PResult<Vec<f32>> {
        input.parse_comma_separated(|i| {
            let location = i.current_source_location();
            match i.next()?.clone() {
                Token::Ident(ref s) if s.eq_ignore_ascii_case("from") => Ok(0.0),
                Token::Ident(ref s) if s.eq_ignore_ascii_case("to") => Ok(1.0),
                Token::Percentage { unit_value, .. } => Ok(unit_value.clamp(0.0, 1.0)),
                t => Err(custom(
                    location,
                    format!("expected a keyframe offset, found {t:?}"),
                )),
            }
        })
    }

    fn parse_block(
        &mut self,
        offsets: Vec<f32>,
        _start: &ParserState,
        input: &mut Parser<'i>,
    ) -> PResult<()> {
        let (declarations, _) = self.cx.parse_declarations(input);
        for offset in offsets {
            self.out.push(Keyframe {
                offset,
                declarations: declarations.clone(),
            });
        }
        Ok(())
    }
}

impl<'i> AtRuleParser<'i> for KeyframesParser<'_, '_> {
    type Prelude = ();
    type AtRule = ();
    type Error = CssError;
}

impl<'i> DeclarationParser<'i> for KeyframesParser<'_, '_> {
    type Declaration = ();
    type Error = CssError;
}

impl<'i> RuleBodyItemParser<'i, (), CssError> for KeyframesParser<'_, '_> {
    fn parse_declarations(&self) -> bool {
        false
    }
    fn parse_qualified(&self) -> bool {
        true
    }
}

enum DeclOutcome {
    Decls(Vec<Declaration>),
    All(Wide, bool),
    Unsupported(String, Unsupported, SourceLocation),
}

struct DeclParser;

impl<'i> DeclarationParser<'i> for DeclParser {
    type Declaration = DeclOutcome;
    type Error = CssError;

    fn parse_value(
        &mut self,
        name: CowRcStr<'i>,
        input: &mut Parser<'i>,
        start: &ParserState,
    ) -> PResult<DeclOutcome> {
        let lname = name.to_ascii_lowercase();
        let parsed = input.parse_until_before(Delimiter::Bang, |i| {
            let p = parse_property(&lname, i)?;
            i.expect_exhausted()?;
            Ok(p)
        })?;
        let important = input.try_parse(cssparser::parse_important).is_ok();
        input.expect_exhausted()?;
        Ok(match parsed {
            Parsed::Longhands(l) => DeclOutcome::Decls(
                l.into_iter()
                    .map(|(prop, value)| Declaration {
                        prop,
                        value,
                        important,
                    })
                    .collect(),
            ),
            Parsed::All(w) => DeclOutcome::All(w, important),
            Parsed::Unsupported(kind) => {
                DeclOutcome::Unsupported(lname, kind, start.source_location())
            }
        })
    }
}

impl<'i> AtRuleParser<'i> for DeclParser {
    type Prelude = ();
    type AtRule = DeclOutcome;
    type Error = CssError;
}

impl<'i> QualifiedRuleParser<'i> for DeclParser {
    type Prelude = ();
    type QualifiedRule = DeclOutcome;
    type Error = CssError;
}

impl<'i> RuleBodyItemParser<'i, DeclOutcome, CssError> for DeclParser {
    fn parse_declarations(&self) -> bool {
        true
    }
    fn parse_qualified(&self) -> bool {
        false
    }
}

/// Convenience for tests and tools: the properties a rule sets, by name.
pub fn declared_props(rule: &Rule) -> Vec<Prop> {
    rule.declarations.iter().map(|d| d.prop).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn coverage_counts_matches_now_and_in_pointer_states() {
        let sheet = super::Stylesheet::parse(
            "#clock, #clock:hover { color: red }\n\
             box  >  label#clock.module:hover { color: red }\n\
             #battery.critical:not(.charging) { color: red }\n\
             @media (prefers-color-scheme: light) { #clock { color: blue } }",
            None,
        );
        let mut tree = crate::StyleTree::new();
        let root = tree.add_root("box");
        let clock = tree.append(root, "label");
        tree.set_id(clock, Some("clock"));
        tree.add_class(clock, "module");
        let cov = sheet.coverage(&tree);
        let got: Vec<(&str, usize, usize)> = cov
            .iter()
            .map(|c| (c.selector.as_str(), c.now, c.any_state))
            .collect();
        assert_eq!(
            got,
            [
                ("#clock", 1, 1),
                ("#clock:hover", 0, 1),
                ("box > label#clock.module:hover", 0, 1),
                ("#battery.critical:not(.charging)", 0, 0),
            ]
        );
        let report = super::coverage_report(&cov);
        assert!(report.starts_with(
            "4 selector(s): 1 match, 2 only in a pointer state, 1 match nothing now\n"
        ));
        assert!(
            report.ends_with("·   0  #battery.critical:not(.charging)\n"),
            "{report}"
        );
    }

    #[test]
    fn mentions_element_sees_any_compound() {
        let menu = super::Stylesheet::parse(
            "#clock, window.popup menuitem:hover label { color: red }",
            None,
        );
        assert!(menu.mentions_element(&["menu", "menuitem"]));
        let plain = super::Stylesheet::parse("#clock, .menu-like, #menu { color: red }", None);
        assert!(!plain.mentions_element(&["menu", "menuitem"]));
    }

    #[test]
    fn font_families_are_listed_once() {
        let sheet = super::Stylesheet::parse(
            "* { font-family: \"JetBrainsMono Nerd Font\", monospace; }\n\
             #clock { font: bold 12px \"SF Pro\"; }\n\
             @media (prefers-color-scheme: light) { * { font-family: \"JetBrainsMono Nerd Font\", monospace } }",
            None,
        );
        assert_eq!(
            sheet.font_families(),
            vec![
                vec![
                    "JetBrainsMono Nerd Font".to_string(),
                    "monospace".to_string()
                ],
                vec!["SF Pro".to_string()],
            ]
        );
    }

    #[test]
    fn accessibility_media_queries() {
        let sheet = Stylesheet::parse(
            "@media (prefers-reduced-motion: reduce) { #a { color: red } }\n\
             @media (prefers-contrast: more) and (prefers-color-scheme: dark) { #b { color: red } }\n\
             @media (prefers-reduced-transparency: no-preference) { #c { color: red } }\n\
             @media (hover: hover) { #d { color: red } }",
            None,
        );
        let cond = |id: &str| {
            sheet
                .rules
                .iter()
                .find(|r| format!("{:?}", r.selectors).contains(id))
                .map(|r| r.condition.clone())
        };
        let on = Prefs {
            reduced_motion: true,
            more_contrast: true,
            reduced_transparency: true,
        };
        let a = cond("\"a\"").unwrap();
        assert!(a.applies_with(ColorScheme::Dark, on, None));
        assert!(!a.applies_with(ColorScheme::Dark, Prefs::default(), None));
        let b = cond("\"b\"").unwrap();
        assert!(b.applies_with(ColorScheme::Dark, on, None));
        assert!(!b.applies_with(ColorScheme::Light, on, None));
        let c = cond("\"c\"").unwrap();
        assert!(c.applies_with(ColorScheme::Dark, Prefs::default(), None));
        assert!(!c.applies_with(ColorScheme::Dark, on, None));
        assert!(
            cond("\"d\"").is_none(),
            "unsupported features skip the block"
        );
        assert!(!sheet.diagnostics.is_empty());
    }

    use super::*;

    #[test]
    fn display_globs() {
        assert!(glob_match("DELL*", "DELL U2720Q"));
        assert!(glob_match("*retina*", "Built-in Retina Display"));
        assert!(glob_match("LG ?K", "LG 5K"));
        assert!(!glob_match("DELL", "DELL U2720Q"));
        assert!(glob_match("*", ""));
        assert!(!glob_match("a*b*c", "abca"));
    }

    fn parse(css: &str) -> Stylesheet {
        Stylesheet::parse_with(css, Some(Path::new("/t/style.css")), &mut |p| match p
            .to_str()
            .unwrap()
        {
            "/t/colors.css" => {
                Ok("@define-color accent #89b4fa; #clock { color: @accent; }".into())
            }
            "/t/loop.css" => Ok("@import \"loop.css\";".into()),
            _ => Err(io::Error::new(io::ErrorKind::NotFound, "nope")),
        })
    }

    fn errors(s: &Stylesheet) -> Vec<String> {
        s.diagnostics_at_least(Severity::Warning)
            .map(|d| d.to_string())
            .collect()
    }

    #[test]
    fn rules_and_declarations() {
        let s = parse(
            "* { border: none; font-family: \"Hack Nerd Font\"; }\n\
             window#waybar { background: rgba(0,0,0,.8); color: #fff !important; }\n\
             #battery.charging, #battery.plugged { color: #a6e3a1; }",
        );
        assert!(errors(&s).is_empty(), "{:?}", errors(&s));
        assert_eq!(s.rules.len(), 3);
        assert_eq!(s.rules[2].selectors.len(), 2);
        assert!(s.rules[1]
            .declarations
            .iter()
            .any(|d| d.prop == Prop::Color && d.important));
        assert_eq!(s.rules[2].order, 2);
    }

    #[test]
    fn recovery_and_locations() {
        let s = parse("#a { color: red; width: 10px; colr: blue; margin: banana; padding: 2px }\n#b::after { color: red }\n#c { color: blue }");
        let e = errors(&s);
        assert_eq!(s.rules.len(), 2, "#b rule dropped");
        assert!(
            e.iter().any(|m| m.contains("`width` is not supported")),
            "{e:?}"
        );
        assert!(
            e.iter().any(|m| m.contains("unknown property `colr`")),
            "{e:?}"
        );
        assert!(
            e.iter()
                .any(|m| m.starts_with("/t/style.css:1:") && m.contains("margin")),
            "{e:?}"
        );
        assert!(
            e.iter()
                .any(|m| m.starts_with("/t/style.css:2:") && m.contains("pseudo-elements")),
            "{e:?}"
        );
        // The valid declarations around the bad ones survive.
        assert_eq!(
            declared_props(&s.rules[0]),
            vec![
                Prop::Color,
                Prop::PaddingTop,
                Prop::PaddingRight,
                Prop::PaddingBottom,
                Prop::PaddingLeft
            ]
        );
    }

    #[test]
    fn at_rules() {
        let s = parse(
            "@define-color bg #1e1e2e;\n@import url(\"colors.css\");\n@import \"missing.css\";\n@import \"loop.css\";\n\
             @keyframes blink { from { opacity: 1 } 50%, to { opacity: 0 } }\n\
             @media (prefers-color-scheme: light) { window#waybar { background: @bg; } }\n\
             @media print { #x { color: red } }\n\
             @noren-display \"Built-in Retina Display\" { #clock { font-size: 12px } }\n\
             @font-face { font-family: x }\n\
             #y { color: @nope; }",
        );
        assert!(s.defines.contains_key("bg") && s.defines.contains_key("accent"));
        assert_eq!(s.files.len(), 3, "{:?}", s.files);
        assert_eq!(s.keyframes["blink"].len(), 3);
        assert_eq!(s.keyframes["blink"][1].offset, 0.5);
        let light = s
            .rules
            .iter()
            .find(|r| r.condition.scheme == Some(ColorScheme::Light))
            .unwrap();
        assert!(light.condition.applies(ColorScheme::Light, None));
        assert!(!light.condition.applies(ColorScheme::Dark, None));
        assert!(s
            .rules
            .iter()
            .any(|r| r.condition.display.as_deref() == Some("Built-in Retina Display")));
        assert!(!s
            .rules
            .iter()
            .any(|r| r.selectors[0].parts[0].0.ids == ["x"]));
        let e = errors(&s);
        assert!(
            e.iter()
                .any(|m| m.contains("cannot @import /t/missing.css")),
            "{e:?}"
        );
        assert!(e.iter().any(|m| m.contains("@import cycle")), "{e:?}");
        assert!(e.iter().any(|m| m.contains("@font-face")), "{e:?}");
        assert!(
            e.iter()
                .any(|m| m.contains("`@nope` is used but never defined")),
            "{e:?}"
        );
        assert!(!e.iter().any(|m| m.contains("@bg")), "{e:?}");
    }

    #[test]
    fn wide_and_all() {
        let s = parse("label { all: unset; color: inherit }");
        assert_eq!(s.rules[0].all, Some((Wide::Unset, false)));
        assert_eq!(
            s.rules[0].declarations[0].value,
            DeclValue::Wide(Wide::Inherit)
        );
    }
}
