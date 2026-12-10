//! Parse every stylesheet in the waybar corpus (tests/corpus, NORE-25). Skips when the corpus
//! hasn't been fetched (`scripts/fetch-corpus.sh`).

use std::path::Path;

use noren_css::{Severity, Stylesheet};

#[test]
fn corpus_stylesheets_parse_without_errors() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/corpus/files");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        eprintln!("corpus not fetched; skipping (run scripts/fetch-corpus.sh)");
        return;
    };
    let mut report = String::new();
    let mut errors = 0;
    let mut sheets = 0;
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let path = e.path().join("style.css");
        if !path.exists() {
            continue;
        }
        sheets += 1;
        let sheet = Stylesheet::load(&path).unwrap();
        for d in sheet.diagnostics_at_least(Severity::Warning) {
            // Imported theme files (pywal caches, sibling colors.css) aren't part of the corpus.
            if d.severity == Severity::Error && !d.message.starts_with("cannot @import") {
                errors += 1;
            }
            report.push_str(&format!("{}: {d}\n", e.file_name().to_string_lossy()));
        }
    }
    eprintln!("{sheets} stylesheets\n{report}");
    assert!(sheets == 0 || errors == 0, "{errors} errors:\n{report}");
}
