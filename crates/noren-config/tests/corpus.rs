//! Every config in the waybar corpus (tests/corpus) parses. Skipped when the corpus hasn't been
//! fetched (`scripts/fetch-corpus.sh`).

use std::path::Path;

/// Configs that waybar (jsoncpp) rejects too, with the reason.
const BROKEN: &[(&str, &str)] = &[(
    "theopn__haunted-tiles",
    "missing `,` between two members (line 91)",
)];

#[test]
fn corpus_configs_parse() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/corpus/files");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        eprintln!("corpus not fetched; skipping");
        return;
    };
    let mut failures = vec![];
    let mut n = 0;
    for e in entries.flatten() {
        let path = e.path().join("config");
        let Ok(src) = std::fs::read_to_string(&path) else {
            continue;
        };
        n += 1;
        match noren_config::jsonc::parse(&src) {
            Ok((v, trailing)) => {
                assert!(
                    v.is_object() || v.is_array(),
                    "{}: not an object or array",
                    path.display()
                );
                if trailing {
                    eprintln!("{}: trailing data ignored", e.file_name().to_string_lossy());
                }
            }
            Err(err) => {
                let id = e.file_name().to_string_lossy().to_string();
                if !BROKEN.iter().any(|(b, _)| *b == id) {
                    failures.push(format!("{id}: {err}"));
                }
            }
        }
    }
    eprintln!("{n} configs");
    assert!(failures.is_empty(), "{failures:#?}");
}

/// Validation over real configs: no errors, and the warnings are real problems (printed with
/// `--nocapture` for review).
#[test]
fn corpus_configs_validate() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/corpus/files");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return;
    };
    let mut warnings = 0;
    for e in entries.flatten() {
        let Ok(src) = std::fs::read_to_string(e.path().join("config")) else {
            continue;
        };
        let Ok((v, _)) = noren_config::jsonc::parse(&src) else {
            continue;
        };
        let id = e.file_name().to_string_lossy().to_string();
        for d in noren_config::validate(&v, &|k| {
            noren_config::schema::known_module_types().any(|t| t == k)
        }) {
            assert_ne!(d.severity, noren_config::Severity::Error, "{id}: {d}");
            if d.severity == noren_config::Severity::Warning {
                warnings += 1;
                eprintln!("{id}: {d}");
            }
        }
    }
    eprintln!("{warnings} warnings");
}
