# ADR-004: Config: waybar's JSONC schema 1:1

- **Status:** Accepted
- **Date:** 2026-12-10
- **Tasks:** NORE-5 (implemented in `crates/noren-config/src/paths.rs`)

## Context

Compatibility is the product: a waybar user should be able to point noren at their existing
`config` and `style.css`.

## Decision

**Schema.** Exactly waybar 0.16.0's (`docs/parity.md`). The config is an object (one bar) or an
array (several bars). Every key keeps its waybar name and type, including inconsistencies
(`start_hidden`, `reload_style_on_change`, cava's `snake_case` keys). noren extensions are new
keys, never renames (ADR-008 lists them). Unknown keys warn and are ignored.

**Syntax.** We match jsoncpp's `CharReaderBuilder` defaults, which waybar uses:
- `//` and `/* */` comments
- trailing commas
- **trailing data after the root value is ignored** (a real corpus config depends on this)
- duplicate keys: the last one wins
- `\x` escapes are rewritten to `\u00` before parsing, as waybar does

`include` (string or array) merges files with waybar's precedence rules.

**Search order** (first hit wins; implemented and tested):

1. `-c/--config` and `-s/--style` (and `$NOREN_CONFIG`)
2. For each base directory `$XDG_CONFIG_HOME` (or `~/.config`), each of `$XDG_CONFIG_DIRS`
   (or `/etc/xdg`), then `/opt/homebrew/etc/xdg`:
   `noren/config.jsonc`, `noren/config`, then `waybar/config.jsonc`, `waybar/config`
3. Style: the same directories, `style-{light,dark}.css` before `style.css` (ADR-002)

The `noren/` directory wins, so a user can fork their waybar config for macOS without touching
the Linux one. Falling back to `waybar/` means dotfiles shared across machines just work.

**Reload.** The resolved config, its includes, the style sheet and its `@import`s are watched
(mtime polling every 400 ms, which survives editors that save by rename; FSEvents was more
moving parts for no gain at this file count). Changes apply when `reload_style_on_change` is
set (the bundled default config sets it) or on `noren msg reload` / SIGUSR2, as in waybar;
otherwise noren logs once that a reload is pending. A config that fails to parse or validate
keeps the last good one running and shows an error strip (`label#noren-error.error`).

## Alternatives considered

- **TOML/KDL.** That breaks the core promise.
- **Strict JSON with comments only (json5/serde_jsonc).** It rejects real configs that
  jsoncpp accepts (trailing data, `\x`).

## waybar behaviors we can't match

- `output` names: sway connector names (`eDP-1`, `HDMI-A-1`) don't exist on macOS. We match
  `NSScreen.localizedName` and "make model serial" instead. `noren --list-outputs` prints
  them (ADR-008).
- `~/waybar/<file>` (a non-XDG fallback waybar still has) is supported for style only, to match
  waybar(5).

## Consequences

- The config crate needs its own lenient JSONC reader (or a pre-pass), with the corpus as its
  test suite.
- `noren validate` reports file:line for every warning.
