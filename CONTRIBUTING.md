# Contributing to noren

Thanks for helping. Bugs and waybar differences go in
[issues](https://github.com/chauveaul/Noren/issues) (there are templates), questions and bar
screenshots in [Discussions](https://github.com/chauveaul/Noren/discussions). Everyone here
follows the [code of conduct](CODE_OF_CONDUCT.md); security problems go through
[SECURITY.md](SECURITY.md), not public issues.

## How it fits together

```mermaid
flowchart LR
  subgraph workers["tokio workers (noren-modules)"]
    M1[clock] & M2[battery] & M3[niri/workspaces] & M4[custom scripts]
  end
  P[providers: IOKit, CoreAudio,<br/>makiwm socket, AX…] --> workers
  workers -- "Content (text, classes, tooltip)" --> S[(update channel<br/>coalesced per run-loop turn)]
  subgraph main["main thread (noren)"]
    S --> H[host: apply to bars]
    C[config.jsonc<br/>noren-config] --> B[bar model + node tree<br/>noren-core]
    CSS[style.css<br/>noren-css] --> ST[restyle dirty nodes]
    H --> ST --> L[taffy layout<br/>noren-core] --> R[CALayer tree + CoreText<br/>noren-render] --> W[NSPanel per bar per display<br/>noren-macos]
    B --> ST
  end
  IPC[noren msg<br/>noren-ipc socket] --> H
  W -- clicks, scrolls --> H -- Command --> workers
```

Modules never touch AppKit: they publish `Content` and receive `Command`s (clicks, scrolls,
`noren msg` actions). The main thread owns every window and layer (ADR-001, ADR-003).

## Adding a module

Start from `crates/noren-modules/src/template.rs` (it's compiled with the tests, so it's always
current) and follow [docs/dev/modules.md](docs/dev/modules.md): copy it, register it in
`lib.rs`, add its parity rows in `scripts/waybar-inventory.py`, regenerate the docs
(`python3 scripts/gen-docs.py`), and write a short note in `docs/modules/notes/<name>.md` if
macOS changes how it behaves.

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
- **Commits:** the subject names its tracking key, e.g. `NORE-80: add JSONC include
  resolution`; the changelog is built from it (`cliff.toml`) and CI checks it
  (`scripts/check-commit-keys.sh`; `ln -s ../../scripts/commit-msg .git/hooks/commit-msg`
  checks locally). Contributors without a key can name the issue instead, `fix the tray (#42)`, accepted
  in pull requests and gets a key when merged.

## Logging

`noren -l debug`, or `NOREN_LOG=noren_css=trace,info noren` for per-crate filters (`RUST_LOG`
works too). waybar's level names are accepted: `trace debug info warning error critical off`.

## Releasing

Bump `version` in `Cargo.toml`, commit, and push a tag `v<version>` (`v1.2.3-rc.1` for a
release candidate). The release workflow builds the universal app, signs and notarizes it when
the Apple secrets are set, publishes the zip and the DMG with the changelog section
(`git cliff --latest`), and opens the Homebrew tap pull request. The checklist is
[docs/release-checklist.md](docs/release-checklist.md). Locally: `cargo xtask dist --universal`.
