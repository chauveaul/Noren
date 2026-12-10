# noren: notes for coding agents

noren is a waybar-compatible status bar for macOS written in Rust (AppKit `NSPanel` + `CALayer`
tree + CoreText). Read `CONTRIBUTING.md` for the crate map and conventions, and `docs/adr/` before
changing architecture.

## Ground rules

- Keep platform-free logic (CSS, config, format strings, IPC, layout model) out of
  `noren-macos`/`noren-render`, and unit-test it.
- AppKit/Core Animation calls happen on the main thread only (`MainThreadMarker`). Workers talk to
  the UI through the update channel (ADR-003).
- `objc2` family at the same versions as makiwm (`objc2 0.6`, `objc2-* 0.3`). Use
  `define_class!` for subclasses.
- Private frameworks are `dlopen`ed at runtime and listed in ADR-008. Never link them.
- waybar compatibility is the product: config keys, module names, CSS IDs/classes and their
  states must match waybar 0.16.0 (see `docs/parity.md`). Don't rename waybar things.
- Any change to parity updates `docs/parity.md`.

## Commands

```sh
cargo fmt --all
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features
cargo run -p noren -- --list-modules
cargo run -p spike-notch           # M0 prototypes live in spikes/, see docs/spikes/
```

## Project tracking

Work is tracked in OctopusMap (project "Noren", keys `NORE-n`). Put the key in commit subjects.
