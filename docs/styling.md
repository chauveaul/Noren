# Styling

noren styles bars with waybar's dialect of GTK 3 CSS: a waybar `style.css` works unchanged.
This page is the overview; [CSS nodes](css-nodes.md) lists every node, id and class, and
[CSS properties](css-properties.md) every property.

## The node tree

Every bar is the same tree waybar builds. Selectors written for waybar match it:

```text
window#waybar.top.eDP-1                     the bar (position and display name as classes)
└── box.horizontal                          the main box
    ├── box.modules-left
    │   └── widget                          one per module (GtkEventBox)
    │       └── label#clock.module          a label module: id from its name
    ├── box.modules-center
    │   └── widget
    │       └── box#workspaces.horizontal.module      a box module
    │           ├── button.focused#niri-workspace-1
    │           └── button#niri-workspace-2
    └── box.modules-right
        └── widget
            └── box#hw.horizontal                     group/hw
                ├── widget > label#cpu.module
                └── widget > label#memory.module.warning   state classes from `states`
```

Instance names add a class: `battery#bat2` is `label#battery.module.bat2`. Modules add their
state classes (`.charging`, `.muted`, `.warning`) and `window#waybar` gets bar-wide ones
(`.battery-critical`, `.fullscreen`). `noren msg inspect` prints the live tree with sizes.

## What's supported

- Selectors: type, `#id`, `.class`, descendant, `>`, `+`, `~`, `:hover`, `:active`,
  `:focus`, `:first-child`, `:last-child`, `:nth-child()`, `:not()`, `*`.
- Box model: margin, padding, border (per side, radii, styles), `min-width`/`min-height`,
  outline, `box-shadow`, backgrounds (colors, gradients, images, SF Symbols as `sf:<name>`).
- Text: font family, size, weight, style, letter spacing, `font-feature-settings`, color,
  `text-shadow`, Pango markup in formats.
- `@define-color`, `alpha()`, `shade()`, `mix()`, `@import`, transitions and
  `@keyframes` animations (`prefers-reduced-motion` respected).
- Media queries: `prefers-color-scheme`, `prefers-reduced-motion`, `prefers-contrast`,
  `prefers-reduced-transparency`; `@noren-display "<glob>" { … }` for one display.
- macOS extras: `-noren-backdrop-blur` (or `backdrop-filter: blur()`) and `-noren-material`
  for native vibrancy, `-noren-corner-curve: continuous` for Apple's squircle corners.

Anything GTK-only that has no meaning here is accepted and ignored, with a warning from
`noren validate`.

## Debugging a style

```sh
noren msg inspect            # the node tree with ids, classes, states and sizes
noren msg inspect --selectors  # which selectors match nothing (typos, waybar-only nodes)
noren msg debug on           # outline every box (cyan) and leaf (magenta)
noren validate               # unknown properties, bad values, undefined colors
```

Saving the style sheet reloads it; a broken sheet keeps the last good one and shows the error
in the bar.

## Themes

The [Themes](themes.md) page has ready-made style sheets (Catppuccin, Gruvbox, Nord, Tokyo
Night, native vibrancy) to start from.
