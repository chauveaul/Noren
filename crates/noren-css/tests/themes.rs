//! The bundled themes (themes/*.css, NORE-517) and the default style parse with no warnings:
//! every property and value they use is one noren draws.

use std::path::Path;

use noren_css::{Severity, Stylesheet};

#[test]
fn themes_parse_cleanly() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../themes");
    let mut sheets: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "css"))
        .collect();
    sheets.push(Path::new(env!("CARGO_MANIFEST_DIR")).join("../noren-config/resources/style.css"));
    assert!(sheets.len() >= 8, "{sheets:?}");
    let mut problems = vec![];
    for p in &sheets {
        let sheet = Stylesheet::load(p).unwrap();
        for d in sheet.diagnostics_at_least(Severity::Warning) {
            problems.push(format!("{}: {d}", p.file_name().unwrap().to_string_lossy()));
        }
    }
    assert!(problems.is_empty(), "{problems:#?}");
}
