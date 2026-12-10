# Contributing to noren

## Layout

| Crate | What lives there | Platform code? |
|---|---|---|
| `crates/noren` | Binary: CLI (clap), logging, app lifecycle, `noren msg` | yes |
| `crates/noren-core` | Bar model, display geometry, `output` matching, taffy layout, module trait, scheduler | no |
| `crates/noren-css` | GTK-CSS dialect: parser, selectors, cascade, computed styles | no |
| `crates/noren-config` | Config/style discovery, JSONC, includes, validation | no |
| `crates/noren-format` | `format` strings and Pango markup | no |
| `crates/noren-render` | CALayer + CoreText renderer (layout is computed in noren-core) | yes |
| `crates/noren-macos` | Safe wrappers over AppKit, IOKit, CoreAudio, CoreWLAN, AX, private frameworks | yes |
| `crates/noren-modules` | All modules, one cargo feature per group | yes |
| `crates/noren-ipc` | Socket protocol shared by the bar and `noren msg` | no |
| `spikes/*` | M0 throwaway prototypes. Not built by default, not held to the same bar | yes |

Rule of thumb: if it can be tested without a window server, it goes in a crate without platform
code, and it gets unit tests.

## Before you push

```sh
cargo fmt --all
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features
```

`scripts/pre-commit` runs the first two on staged Rust changes (`ln -s ../../scripts/pre-commit
.git/hooks/pre-commit`). CI also runs the tests on macOS 14, 15 and 26, each module group on its
own, an MSRV check (1.88), the performance budgets, golden images, coverage, the waybar corpus,
`cargo deny check all`, `cargo audit` and `cargo machete`; fuzzing runs nightly. The test layers
and how to run each are in [docs/testing/README.md](docs/testing/README.md).

## Conventions

- **Same lint set as makiwm** (`[workspace.lints]`), so code moves between the repos cleanly.
- **`unsafe`:** every block gets a `// SAFETY:` comment. Keep Objective-C and C calls inside
  `noren-macos` behind safe functions.
- **Threads:** AppKit and Core Animation only on the main thread. Module work runs on tokio
  workers and sends updates over a channel (ADR-003).
- **Private APIs** (MediaRemote, DisplayServices, IOHIDEventSystemClient, IOReport, CoreDisplay):
  load them at runtime with `dlopen`, never link them, and degrade cleanly if a symbol is missing.
  List each one in ADR-008.
- **Parity:** a change that affects waybar compatibility updates `docs/parity.md` in the same PR.
  The matrix is generated: edit the classification tables in `scripts/waybar-inventory.py` and
  re-run it against a waybar 0.16.0 checkout (`python3 scripts/waybar-inventory.py /path/to/Waybar`).
- **Decisions** that are hard to reverse get an ADR in `docs/adr/` (copy `000-template.md`).
- **Commits:** imperative subject, reference the task key, e.g. `Add JSONC include resolution (NORE-80)`.

## Logging

`noren -l debug`, or `NOREN_LOG=noren_css=trace,info noren` for per-crate filters (`RUST_LOG`
works too). waybar's level names are accepted: `trace debug info warning error critical off`.
