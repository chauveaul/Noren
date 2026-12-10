# ADR-002: CSS dialect: GTK3 CSS subset with waybar selector compatibility

- **Status:** Accepted
- **Date:** 2026-12-10
- **Tasks:** NORE-3

## Context

waybar users' `style.css` is GTK3 CSS: node names (`window`, `box`, `label`, `button`,
`tooltip`, `menu`), IDs from module names (`#clock`, `#custom-spotify`), state classes
(`.charging`, `.warning`, `.focused`), `@define-color`, `alpha()`/`shade()`/`mix()`, and
`-gtk-*` properties. The corpus (`tests/corpus/`, 29 stylesheets) is the acceptance set.

## Decision

**Parser.** `cssparser` tokenizes and `selectors` matches (the Servo crates, MPL-2.0, which is
allowed in `deny.toml`). The engine lives in `noren-css`, platform-free and unit-tested. It
produces computed styles per node; `noren-render` maps them to layers (ADR-001).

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
- **Handwritten matcher.** `selectors` is battle-tested and does specificity correctly.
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
