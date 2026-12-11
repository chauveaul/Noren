# Architecture decision records

One file per decision, numbered, never renumbered. Start from `000-template.md`. Changing a decision
means a new ADR that marks the old one **Superseded by ADR-NNN**. Don't rewrite history.

| ADR | Decision | Status |
|---|---|---|
| [001](001-rendering.md) | One `NSPanel` per bar per display, a retained `CALayer` tree, CoreText text, taffy layout | Accepted |
| [002](002-css-dialect.md) | GTK3 CSS subset parsed with `cssparser` and a handwritten GTK selector matcher, waybar selector compatibility, `-noren-*` extensions | Accepted (amended) |
| [003](003-threading.md) | AppKit on the main thread, module workers on tokio, one coalesced update channel | Accepted |
| [004](004-config.md) | waybar's JSONC schema 1:1, `~/.config/noren` with `~/.config/waybar` fallback | Accepted |
| [005](005-ipc.md) | Unix socket, JSON lines, `noren msg`; SIGUSR1/SIGUSR2 kept; `signal N` replaces SIGRTMIN+N | Accepted |
| [006](006-plugin-abi.md) | C ABI plugins that return content, not widgets | Accepted |
| [007](007-distribution.md) | Signed and notarized `.app` (LSUIElement), Homebrew cask in `chauveaul/tap` | Accepted |
| [008](008-unsupported-features.md) | What waybar does that macOS can't, and the substitute for each (incl. notch modes, private APIs) | Accepted |
| [009](009-updates.md) | Updates through Homebrew and nix; no background checks; explicit `noren check-update` | Accepted |

## Project-level decisions recorded here

**License: MIT (NORE-12).** noren is MIT so it can be packaged and embedded freely. Two
constraints follow, and `deny.toml` enforces both:

- No GPL dependencies. makiwm is GPL-3.0 and its `niri-ipc` crate is GPL-3.0, so noren talks
  to makiwm with its own small serde types for the niri JSON-lines protocol. That's a protocol,
  not code (ADR-005, `docs/spikes/screen-space.md`). `gtk`/`gtk4` are banned too.
- No waybar code is copied. waybar is MIT, but we reimplement from the man pages and
  behavior. Where noren matches waybar output byte for byte (format strings, CSS classes),
  that's the interface, not the implementation.

Evidence for these decisions: the M0 spike reports in `docs/spikes/` (notch, render, tray,
sensors, screen-space) and the parity matrix in `docs/parity.md`.
