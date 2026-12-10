//! waybar config parsing with jsoncpp's leniency (ADR-004): `//` and `/* */` comments,
//! trailing commas, and anything after the first complete value is ignored (some configs in
//! the corpus end with a stray `}` or a second object).

use serde::Deserialize;
use serde_json::Value;

/// A config syntax error with a 1-based position.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error("{line}:{column}: {message}")]
pub struct JsoncError {
    pub line: usize,
    pub column: usize,
    pub message: String,
}

/// Replace comments with spaces (newlines kept, so serde's positions stay right) and drop
/// commas that are followed only by whitespace/comments and a closing bracket.
fn strip(src: &str) -> String {
    let b = src.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(b.len());
    let mut i = 0;
    // Index in `out` of the last comma outside strings, while only blanks followed it.
    let mut pending_comma: Option<usize> = None;
    while i < b.len() {
        match b[i] {
            b'"' => {
                pending_comma = None;
                out.push(b'"');
                i += 1;
                while i < b.len() {
                    // jsoncpp accepts `\xNN`; waybar rewrites it to `\u00NN` first.
                    if b[i] == b'\\' && b.get(i + 1) == Some(&b'x') {
                        out.extend_from_slice(b"\\u00");
                        i += 2;
                        continue;
                    }
                    out.push(b[i]);
                    if b[i] == b'\\' && i + 1 < b.len() {
                        out.push(b[i + 1]);
                        i += 2;
                        continue;
                    }
                    i += 1;
                    if b[i - 1] == b'"' {
                        break;
                    }
                }
            }
            b'/' if b.get(i + 1) == Some(&b'/') => {
                while i < b.len() && b[i] != b'\n' {
                    out.push(b' ');
                    i += 1;
                }
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                out.extend_from_slice(b"  ");
                i += 2;
                while i < b.len() && !(b[i] == b'*' && b.get(i + 1) == Some(&b'/')) {
                    out.push(if b[i] == b'\n' { b'\n' } else { b' ' });
                    i += 1;
                }
                if i < b.len() {
                    out.extend_from_slice(b"  ");
                    i += 2;
                }
            }
            b',' => {
                pending_comma = Some(out.len());
                out.push(b',');
                i += 1;
            }
            c @ (b']' | b'}') => {
                if let Some(at) = pending_comma.take() {
                    out[at] = b' ';
                }
                out.push(c);
                i += 1;
            }
            c => {
                if !c.is_ascii_whitespace() {
                    pending_comma = None;
                }
                out.push(c);
                i += 1;
            }
        }
    }
    // Only ASCII bytes were replaced, so this stays valid UTF-8.
    String::from_utf8(out).unwrap_or_default()
}

/// Parse a waybar config: a JSON value with comments and trailing commas. Trailing data after
/// the first value is ignored, as jsoncpp does; `trailing` reports whether there was any.
pub fn parse(src: &str) -> Result<(Value, bool), JsoncError> {
    let clean = strip(src.strip_prefix('\u{feff}').unwrap_or(src));
    let mut de = serde_json::Deserializer::from_str(&clean);
    let value = Value::deserialize(&mut de).map_err(|e| JsoncError {
        line: e.line(),
        column: e.column(),
        message: e.to_string(),
    })?;
    let trailing = de.end().is_err();
    Ok((value, trailing))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn comments_and_trailing_commas() {
        let src = r#"{
            // a comment with "quotes" and a , comma
            "layer": "top", /* block
               comment */ "height": 30,
            "url": "http://example.com/a//b", "s": "a /* not */ b",
            "modules-left": ["a", "b",],
            "esc": "say \"hi\", ok",
        }"#;
        let (v, trailing) = parse(src).unwrap();
        assert!(!trailing);
        assert_eq!(
            v,
            json!({"layer": "top", "height": 30, "url": "http://example.com/a//b", "s": "a /* not */ b",
                   "modules-left": ["a", "b"], "esc": "say \"hi\", ok"})
        );
    }

    #[test]
    fn trailing_data_and_errors() {
        let (v, trailing) = parse("{\"a\": 1}\n}\n").unwrap();
        assert_eq!(v, json!({"a": 1}));
        assert!(trailing);
        let e = parse("{\n  \"a\": 1\n  \"b\": 2\n}").unwrap_err();
        assert_eq!(e.line, 3, "{e}");
        assert!(
            parse("[1, 2, , 3]").is_err(),
            "a lone comma isn't a trailing comma"
        );
        assert_eq!(parse("\u{feff}[1,]").unwrap().0, json!([1]));
        assert_eq!(
            parse(r#"["\x1b[1m", "a\\x"]"#).unwrap().0,
            json!(["\u{1b}[1m", "a\\x"])
        );
    }
}
