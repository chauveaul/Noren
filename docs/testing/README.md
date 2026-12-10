# Tests (NORE-469)

| Layer | Where | Run |
|---|---|---|
| Unit | `#[cfg(test)]` in every crate; the platform-free crates (core, css, config, format, ipc) carry most | `cargo test --workspace --all-features` |
| Coverage | platform-free crates, gated at 85 % lines (91 % at M5) | `scripts/coverage.sh` |
| Snapshots (insta) | computed styles (`noren-css/tests/snapshots.rs`), config → node tree → layout (`noren-core/tests/snapshots.rs`), validation messages (`noren-config/tests/snapshots.rs`) | `cargo test`; review changes with `cargo insta review` |
| Golden images | `tests/golden/<case>/`: real bars drawn offscreen, compared per backing scale | `cargo test -p noren --test golden -- --ignored` (needs a GUI session; `NOREN_GOLDEN_UPDATE=1` re-records) |
| Fake providers | fake makiwm socket (`noren-modules/tests/niri_ipc.rs`), fake `aerospace`/`yabai` CLIs (`fake_wm.rs`), scripted custom modules (`custom_scripts.rs`), C-ABI plugins (`cffi_plugins.rs`) | `cargo test -p noren-modules --all-features` |
| Robustness | mutated configs (`noren-core/tests/robustness.rs`), CSS (`noren-css/tests/robustness.rs`) | `cargo test` |
| Fuzz | `fuzz/`: css_parse, markup_parse, format_parse, config_parse | `cargo +nightly fuzz run <target>`; nightly in CI |
| waybar corpus | 54 pinned public configs | `scripts/fetch-corpus.sh`, then the corpus tests and `scripts/corpus-report.py` ([report](corpus-report.md)) |
| Performance | restyle/layout budgets | `cargo test --release -p noren-core --test perf -- --ignored`; `scripts/perf.sh` for a running bar |
| Edge cases | the manual matrix (sleep, displays, Spaces, locales…) | [edge-cases.md](edge-cases.md) |

Golden-image notes: `renderInContext` doesn't draw box shadows or background blur, so those are
checked by eye (`tests/visual/`). Text antialiasing shifts a little between macOS versions: a
pixel counts as different past 48 per channel, and a case fails past 0.5 % of pixels. On a
failure `target/golden/<case>/` has `actual.png` and `diff.png`.
