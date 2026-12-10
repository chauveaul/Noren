# CSS nodes

noren builds the same CSS node tree that waybar 0.16's GTK 3 widgets expose, so existing
`style.css` selectors match unchanged. This page lists the nodes, IDs, classes and states. The
property reference is [css-properties.md](css-properties.md), and the dialect is
[ADR-002](adr/002-css-dialect.md).

## The bar

```
window#waybar.<position>.<connector>.<Display-Name>.<name>   .notched | .no-notch, .hidden, .mode-<mode>
└─ box.horizontal                               (.vertical for left/right bars)
   ├─ box.modules-left
   │  └─ widget                                 one per module (GtkEventBox), in config order
   │     └─ label#<module>.module.<instance>.<state…>
   ├─ box.modules-center
   └─ box.modules-right
```

- **`<position>`** is `top`, `bottom`, `left` or `right`.
- **`<name>`** is the bar's `name` config key, if set.
- **`<output>`** is the display name noren matches `output` against (see
  [output matching](#display-names)).
- **`#noren`** is an alias of `#waybar`, so `window#noren` and `window#waybar` match the same
  node. Use either one.
- **`widget`** nodes make `.modules-left > widget:first-child > #workspaces` work. They carry
  no classes of their own.

## Module nodes

| Module kind | Node | ID | Classes |
|---|---|---|---|
| Text modules (`clock`, `battery`, `cpu`, …) | `label` | module name with `/` → `-`, e.g. `#clock`, `#custom-media`, `#language` (for `sway/language`) | `.module`, the instance name from `battery#bat2` → `.bat2`, and state classes (below) |
| Icon + text modules | `box` containing `image` and `label` | as above | as above, on the `box` |
| `group/<name>` | `box` | `#<name>` | `.<instance>`, `.empty` when no child is visible; `.drawer` / `.drawer-leader` on drawer children; `.expanded` while open |
| `*/workspaces` | `box#workspaces.module` > `button` > `label` | buttons: `#sway-workspace-<name>` (sway-style) | `.focused`, `.active`, `.visible`, `.urgent`, `.persistent`, `.empty`, `.current_output`, `.workspace-index-<n>` |
| `tray` | `box#tray.module` > `widget` > `image` | | `.passive`, `.active`, `.needs-attention` on the item's `widget` |
| `custom/<name>` | `label` | `#custom-<name>` | `.module`, plus the JSON `class` field (string or array) |

## State classes

Each module adds its state classes on the module node and removes them when the state changes.
The full list per module is in [parity.md](parity.md), under each module's **Style** row:

- the `states` config (`.warning`, `.critical`, or any name you define)
- `battery`: `.charging`, `.discharging`, `.plugged`, `.full`
- `network`: `.wifi`, `.ethernet`, `.disconnected`, `.disabled`, `.linked`
- `pulseaudio`: `.muted`, `.bluetooth`, `.source-muted`
- `idle_inhibitor`: `.activated`, `.deactivated`
- `mpd`: `.playing`, `.paused`, `.stopped`, `.disconnected`

## Pseudo-classes

| Selector | Meaning in noren |
|---|---|
| `:hover` | the pointer is over the node (panel tracking areas, NORE-62) |
| `:active` | mouse button held down on the node |
| `:checked` | toggle state (workspaces buttons in some WMs, `idle_inhibitor` activated) |
| `:focus` | never in practice, because the bar doesn't take keyboard focus |
| `:disabled` | the module is in an error or disabled state |
| `:backdrop` | never, because the bar is never a focused window |
| `:first-child`, `:last-child`, `:only-child`, `:nth-child()`, `:nth-last-child()` | position among element siblings |
| `:not(…)` | compound selectors, comma lists allowed |

Pseudo-classes that never apply to a bar (`:link`, `:visited`, `:selected`, `:indeterminate`,
`:drop`) parse but never match. `::pseudo-elements` and unknown pseudo-classes are errors, and
the rule is dropped, as in GTK.

## Popups

```
tooltip                                  module tooltips (NSPanel-based, NORE-207)
└─ label
menu                                     tray and module menus are NSMenu: only font and color apply
└─ menuitem
```

## Display names

waybar's `output` key and the `<output>` window class use Wayland connector names (`eDP-1`,
`DP-2`). On macOS the class is the localized display name, with spaces replaced by `-`, for
example `window#waybar.Built-in-Retina-Display` and `window#waybar.DELL-U2720Q`. `output`
matching also accepts the connector names that makiwm assigns (NORE-72). To style one display
without depending on the class, use `@noren-display "DELL U2720Q" { … }`.

## Media conditions

| At-rule | Applies when |
|---|---|
| `@media (prefers-color-scheme: dark)` / `light` | the system appearance matches. noren re-evaluates it live |
| `@noren-display "<name or glob>" { … }` | ➕ the bar is on that display |

`style-dark.css` / `style-light.css` next to `style.css` are picked the same way as in waybar
0.16.
