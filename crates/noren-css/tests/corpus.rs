//! Parse every stylesheet in the waybar corpus (tests/corpus, NORE-25). Skips when the corpus
//! hasn't been fetched (`scripts/fetch-corpus.sh`).

use std::path::Path;

use noren_css::{Severity, Stylesheet};

/// Errors GTK raises on the same input (its rule or declaration is dropped there too), so
/// they're the expected outcome, with the GTK 3 behaviour.
const GTK_REJECTS: &[(&str, &str)] = &[
    (
        "unsupported selector syntax near Number",
        "`.3` isn't a class: a name can't start with a digit (\"Expected a valid name for class\")",
    ),
    (
        "a gradient needs at least two color stops",
        "gtkcssimagelinear: \"needs at least two color stops\"",
    ),
];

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
            let expected = d.message.starts_with("cannot @import")
                || GTK_REJECTS.iter().any(|(m, _)| d.message.starts_with(m));
            if d.severity == Severity::Error && !expected {
                errors += 1;
            }
            report.push_str(&format!("{}: {d}\n", e.file_name().to_string_lossy()));
        }
    }
    eprintln!("{sheets} stylesheets\n{report}");
    assert!(sheets == 0 || errors == 0, "{errors} errors:\n{report}");
}
