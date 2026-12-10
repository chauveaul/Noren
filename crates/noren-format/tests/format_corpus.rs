//! Every format string in the waybar config corpus (tests/corpus) parses, and renders once
//! each placeholder gets a value of a fitting type. Skipped when the corpus hasn't been
//! fetched (`scripts/fetch-corpus.sh`).

use std::path::Path;

use chrono::{FixedOffset, TimeZone};
use noren_format::{Args, FormatString, Value};
use serde_json::Value as Json;

/// Format strings that waybar rejects too, with the reason.
const BROKEN: &[(&str, &str)] = &[];

fn is_format_key(key: &str) -> bool {
    (key.starts_with("format") || key.starts_with("tooltip-format"))
        && key != "format-icons"
        && !key.ends_with("-click")
}

fn collect(v: &Json, inside_format: bool, out: &mut Vec<String>) {
    match v {
        Json::String(s) if inside_format => out.push(s.clone()),
        Json::Object(m) => {
            for (k, v) in m {
                collect(v, inside_format || is_format_key(k), out);
            }
        }
        Json::Array(a) if !inside_format => {
            for v in a {
                collect(v, false, out);
            }
        }
        _ => {}
    }
}

/// One value per placeholder, typed from its spec, so rendering exercises the spec.
fn args_for(f: &FormatString) -> Args<'_> {
    let at = FixedOffset::east_opt(0)
        .unwrap()
        .with_ymd_and_hms(2026, 1, 2, 3, 4, 5)
        .unwrap();
    let value = |ty: Option<char>, chrono: bool| -> Value<'static> {
        match (ty, chrono) {
            (_, true) => Value::from(at),
            (Some('e' | 'E' | 'f' | 'F' | 'g' | 'G'), _) => Value::Float(1.25),
            (Some('d' | 'x' | 'X' | 'o' | 'b' | 'B' | 'c'), _) => Value::Int(65),
            _ => Value::Str("x".into()),
        }
    };
    let mut positional: Vec<Value> = vec![];
    for p in f.placeholders() {
        if let (None, Some(i)) = (p.name, p.index) {
            if positional.len() <= i {
                positional.resize(i + 1, Value::Str("x".into()));
            }
            positional[i] = value(p.ty, p.chrono);
        }
    }
    // Positional arguments come first so `{0}` finds them.
    let mut all = Args::new();
    for v in positional {
        all = all.positional(v);
    }
    for p in f.placeholders() {
        if let Some(n) = p.name {
            all.push(n, value(p.ty, p.chrono));
        }
    }
    all
}

#[test]
fn corpus_formats_parse_and_render() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/corpus/files");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        eprintln!("corpus not fetched; skipping");
        return;
    };
    let mut formats = vec![];
    for e in entries.flatten() {
        let Ok(src) = std::fs::read_to_string(e.path().join("config")) else {
            continue;
        };
        if let Ok((v, _)) = noren_config::jsonc::parse(&src) {
            collect(&v, false, &mut formats);
        }
    }
    formats.sort();
    formats.dedup();
    let mut failures = vec![];
    for s in &formats {
        if BROKEN.iter().any(|(b, _)| b == s) {
            continue;
        }
        match FormatString::parse(s) {
            Err(e) => failures.push(format!("{s:?}: {e}")),
            Ok(f) => {
                if let Err(e) = f.try_render(&args_for(&f)) {
                    failures.push(format!("{s:?}: render: {e}"));
                }
            }
        }
    }
    eprintln!("{} format strings", formats.len());
    assert!(failures.is_empty(), "{failures:#?}");
}
