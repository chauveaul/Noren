//! `noren migrate` fixtures (NORE-515): Lucas's NixOS waybar config (docs/parity/reference)
//! as a snapshot, and every config in the waybar corpus (when fetched): the result parses and
//! no compositor module with a macOS counterpart is left.

use std::path::Path;

use noren_config::migrate::{migrate, report, MODULES};

#[test]
fn lucas_nixos_config() {
    let src = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../docs/parity/reference/waybar-config.jsonc"),
    )
    .unwrap();
    let notched = migrate(&src, true);
    insta::assert_snapshot!(
        "nixos_notched",
        format!("{}\n---\n{}", notched.text, report(&notched.changes))
    );
    let flat = migrate(&src, false);
    assert!(flat.text.contains(r#""modules-center": ["niri/window"]"#));
}

#[test]
fn corpus_migrates_cleanly() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/corpus/files");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        eprintln!("corpus not fetched; skipping");
        return;
    };
    let mut n = 0;
    let mut changed = 0;
    for e in entries.flatten() {
        let Ok(src) = std::fs::read_to_string(e.path().join("config")) else {
            continue;
        };
        if noren_config::jsonc::parse(&src).is_err() {
            continue; // broken upstream (see corpus.rs)
        }
        n += 1;
        for notch in [false, true] {
            let m = migrate(&src, notch);
            let id = e.file_name().to_string_lossy().to_string();
            noren_config::jsonc::parse(&m.text)
                .unwrap_or_else(|err| panic!("{id} (notch {notch}): {err}"));
            for (from, to, _) in MODULES {
                if to.is_some() {
                    assert!(
                        !m.text.contains(&format!("\"{from}\"")),
                        "{id}: {from} left"
                    );
                }
            }
            if !notch
                && m.changes
                    .iter()
                    .any(|c| c.kind == noren_config::migrate::Kind::Changed)
            {
                changed += 1;
            }
        }
    }
    eprintln!("{n} configs, {changed} changed");
}
