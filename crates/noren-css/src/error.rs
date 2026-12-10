//! Parse errors and diagnostics.

use std::fmt;
use std::path::PathBuf;

use cssparser::{ParseError, SourceLocation};

/// Our custom parse error: a message plus where it happened.
#[derive(Clone, Debug, PartialEq)]
pub struct CssError {
    pub message: String,
    pub location: SourceLocation,
}

pub type PResult<T> = Result<T, ParseError<CssError>>;

pub(crate) fn custom(location: SourceLocation, message: impl Into<String>) -> ParseError<CssError> {
    ParseError::custom(CssError {
        message: message.into(),
        location,
    })
}

/// Turn a cssparser error into (message, location). Basic errors carry no location of their
/// own; `fallback` is where the failing rule or declaration started.
pub(crate) fn describe(
    err: &ParseError<CssError>,
    fallback: SourceLocation,
) -> (String, SourceLocation) {
    match &err.kind {
        cssparser::ParseErrorKind::Custom(c) => (c.message.clone(), c.location),
        cssparser::ParseErrorKind::Basic(b) => {
            let msg = match b {
                cssparser::BasicParseErrorKind::UnexpectedToken => "unexpected token".to_string(),
                cssparser::BasicParseErrorKind::EndOfInput => "unexpected end of input".to_string(),
                cssparser::BasicParseErrorKind::AtRuleInvalid => "unsupported at-rule".to_string(),
                cssparser::BasicParseErrorKind::AtRuleBodyInvalid => {
                    "invalid at-rule body".to_string()
                }
                cssparser::BasicParseErrorKind::QualifiedRuleInvalid => "invalid rule".to_string(),
                cssparser::BasicParseErrorKind::TooManyNestedBlocks => {
                    "blocks nested too deeply".to_string()
                }
            };
            (msg, fallback)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    /// Valid CSS that noren deliberately ignores (GTK-only properties, etc).
    Info,
    /// Something the user wrote that has no effect.
    Warning,
    /// The rule or declaration was dropped.
    Error,
}

/// One problem found in a stylesheet, with a 1-based `file:line:col`.
#[derive(Clone, Debug, PartialEq)]
pub struct Diagnostic {
    pub severity: Severity,
    pub file: Option<PathBuf>,
    pub line: u32,
    pub column: u32,
    pub message: String,
}

impl Diagnostic {
    pub(crate) fn at(
        severity: Severity,
        file: Option<PathBuf>,
        loc: SourceLocation,
        message: impl Into<String>,
    ) -> Self {
        // cssparser lines are 0-based, columns 1-based.
        Diagnostic {
            severity,
            file,
            line: loc.line + 1,
            column: loc.column,
            message: message.into(),
        }
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sev = match self.severity {
            Severity::Info => "info",
            Severity::Warning => "warning",
            Severity::Error => "error",
        };
        let file = self
            .file
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "<style>".into());
        if self.line == 0 {
            write!(f, "{file}: {sev}: {}", self.message)
        } else {
            write!(
                f,
                "{file}:{}:{}: {sev}: {}",
                self.line, self.column, self.message
            )
        }
    }
}
