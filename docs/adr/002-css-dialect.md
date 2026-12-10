# ADR-002: CSS dialect: GTK3 CSS subset with waybar selector compatibility

- **Status:** Accepted, amended 2026-12-10 (see [Amendment 1](#amendment-1-implementation-m1))
- **Date:** 2026-12-10
- **Tasks:** NORE-3; amendment: NORE-116, NORE-124, NORE-132, NORE-140, NORE-150

## Context

waybar users' `style.css` is GTK3 CSS: node names (`window`, `box`, `label`, `button`,
`tooltip`, `menu`), IDs from module names (`#clock`, `#custom-spotify`), state classes
(`.charging`, `.warning`, `.focused`), `@define-color`, `alpha()`/`shade()`/`mix()`, and
`-gtk-*` properties. The corpus (`tests/corpus/`, 29 stylesheets) is the acceptance set.

## Decision

**Parser.** `cssparser` tokenizes (the Servo crate, MPL-2.0, which is allowed in `deny.toml`).
Selector matching is handwritten; see Amendment 1. The engine lives in `noren-css`,
platform-free and unit-tested. It produces computed styles per node; `noren-render` maps them
to layers (ADR-001).

**Tree and selectors.** noren builds the same node tree waybar's GTK tree exposes to CSS:

```
window#waybar.<position>.<name>.<output>   (classes: .hidden, .empty, .<module>-<state>)
└ box.modules-left / .modules-center / .modules-right
  └ widget (eventbox) → box#<group> / label#<module>.<instance>.module.<state…>
                         button (workspaces, taskbar, tray items) > label
tooltip > label ; menu > menuitem
```

Supported:
- type, `#id` and `.class` selectors
- descendant and `>` combinators; `+` and `~`
- `:hover`, `:first-child`, `:last-child`, `:nth-child()`, `:not()`
- `*`
- `@import`, `@define-color` and `@name` color references

**Properties (mapped).**
- `background`, `background-color`, `background-image` (linear/radial gradients, `url()`)
- `color`, `opacity`
- `border*`, `border-radius`, `outline*`
- `box-shadow`, `text-shadow`
- `padding*`, `margin*`, `min-width`, `min-height`
- `font`, `font-family`, `font-size`, `font-weight`, `font-style`, `font-feature-settings`
- `letter-spacing`
- `transition*`, `animation*` with `@keyframes`
- color functions: `alpha()`, `shade()`, `mix()`, `lighter()`, `darker()`, `rgba()`, `hsl()`

**Accepted and ignored, with a warning on first use:**
- `-gtk-icon-*`
- `-gtk-outline-*`, apart from `-gtk-outline-radius`, which maps to `outline`'s radius
- `all: unset` is honored: it resets to the user-agent sheet

**User-agent stylesheet.** It is embedded and reproduces what Adwaita gives waybar with an empty
style (label font, button padding, tooltip look), so unmodified waybar stylesheets look the same.

**noren extensions.** All prefixed or standard CSS that GTK3 lacks:
- `backdrop-filter: blur(Npx)` → `NSVisualEffectView` behind the box
- `-noren-material: menu | popover | hud | sidebar | titlebar | …` → the `NSVisualEffectView`
  material
- `-noren-corner-curve: continuous` → `CALayer.cornerCurve`

**Appearance.** `style-light.css` / `style-dark.css` are picked by the system appearance, as in
waybar 0.16. The choice is re-evaluated on change.

## Alternatives considered

- **lightningcss.** It's a great parser, but it targets web CSS: GTK-only syntax
  (`@define-color`, `shade()`) would need forking.
- **Handwritten matcher.** First rejected because `selectors` is battle-tested and does
  specificity correctly. Adopted in Amendment 1.
- **Translating CSS into a Rust theme struct.** We'd lose cascading and `:hover` semantics.

## waybar behaviors we can't match

- Arbitrary GTK widget theming (`scrollbar`, `entry`…) has no nodes in noren's tree, so those
  rules never match.
- `-gtk-icon-theme` / icon theme lookups: macOS has no freedesktop icon themes. Icons come
  from Nerd Fonts, SF Symbols (`format-icons` values like `sf:battery.100`, a ➕ extension) or
  files.
- `menu`/`menuitem` styling is limited to font and color (NSMenu).

## Consequences

- Each mapped property needs a golden test against corpus stylesheets (M1/M2).
- Warnings are collected per file and line, and `noren doctor` lists them.

## Amendment 1: implementation (M1)

**Selector matching is handwritten, not the `selectors` crate.** `selectors` 0.2x+ is built
around Stylo: its `Element` trait has ~40 methods, and it pulls in Stylo's
`SelectorImpl`/`ToCss`/precomputed-hash machinery. It also expects pseudo-classes and
pseudo-elements to be defined the web way. GTK 3 selectors are a small, closed set: type, `#id`,
`.class`, `*`, the four combinators, state pseudo-classes, the structural pseudo-classes and
`:not()`. `noren-css/src/selector.rs` implements that set in ~400 lines:

- Specificity is (ids, classes + pseudo-classes, types), packed into a `u32`.
- The selectors from `:not()` count toward specificity, as in GTK and CSS 4.
- Matching is right-to-left with backtracking for descendant combinators.
- Rules are bucketed by their key selector (id, then class, then type, then universal), so a
  node only tests rules that could match it (NORE-131).
- Sibling combinators (`+`, `~`) mark the sheet sibling-sensitive. Then a class change on a node
  also restyles its later siblings.

**Spec decisions made while implementing:**

- **`#noren`** is parsed as `#waybar` (NORE-130). It is a parse-time alias, so the rule index
  needs nothing special.
- **`-noren-backdrop-blur: <length>`** is the canonical extension property. `backdrop-filter:
  blur(<length>)` (and `-webkit-` prefixed) is accepted as its standard spelling. The two
  conflicting plan documents (NORE-140 and this ADR) are both honored.
- **`-noren-cursor`** sets the pointer over a node. Plain `cursor` stays a warning, because GTK 3
  rejects it and existing waybar sheets that set it expect it to do nothing.
- **`-gtk-outline-radius`** is accepted and ignored (an `info` diagnostic), not mapped. The
  outline follows the border radius.
- **`@media (prefers-color-scheme: dark|light)`** is supported in addition to `style-dark.css`
  / `style-light.css`.
- **`@noren-display "<glob>" { … }`** scopes rules to one display. Matching is
  case-insensitive with `*` and `?`.
- **Defaults.** Missing `@define-color` names resolve against the GTK theme colors
  (`@theme_bg_color`, `@borders`, …) and fall back to Adwaita's values. `noren-macos` maps
  these to system colors. A name defined nowhere is a warning, and the declaration is dropped
  at computed-value time, as in GTK.
- **Units.** `px` is a macOS point. `pt` is 4/3 px (GTK assumes 96 dpi). The `medium` font
  size is 13 px, the macOS menu bar font size, not GTK's 10 pt.

**Diagnostics.** Every problem gets `file:line:col` and a severity:

- `info`: valid GTK CSS that noren ignores.
- `warning`: has no effect: web-only properties, unknown properties, undefined colors.
- `error`: the rule or declaration was dropped (syntax).

All 29 corpus stylesheets parse with zero errors, apart from `@import`s of files that aren't in
the corpus (pywal caches and sibling theme files). The property list is
[css-properties.md](../css-properties.md), generated from the code, and the node tree is
[css-nodes.md](../css-nodes.md).
