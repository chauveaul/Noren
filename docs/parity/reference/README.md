# waybar reference (NORE-164)

Lucas's waybar 0.16 on NixOS (Hyprland), captured 2026-12-10, for side-by-side checks against
noren running the ported config (NORE-417, NORE-423).

| File | What |
|---|---|
| `nixos-waybar-bar.png` | The bar strip (2576×96 px) at Hyprland's 1.75 scale, not 2×: islands 58 px tall for a 34 pt bar. The screen's edge is at (6, 3); rows 0–2 and 93–95 are neighbouring pixels. Workspaces, window title, volume, network, clock, tray |
| `waybar-config.jsonc` | The config that produced it |
| `waybar-style.css` | Its style sheet (monochrome islands) |

Only the bar is kept: the rest of the screenshot was the desktop and isn't needed for
comparison.

## Visual diff (NORE-426)

`scripts/visual-diff/run.sh` draws noren with `waybar-style.css` and the capture's text (a fake
makiwm supplies workspaces 1–2 and "zsh"), scales it to 1.75 and diffs each island. On
2026-12-11:

| Region | Pixels off (>24/255) | of which text | geometry and fills |
|---|---|---|---|
| whole bar | 2.94% | 2.32% | 0.62% |
| left island | 7.53% | 5.24% | 2.29% |
| center island | 6.20% | 3.72% | 2.48% |
| right island (to the clock) | 8.95% | 7.61% | 1.34% |

Found and fixed in the engine: Adwaita gives buttons `min-width: 16px` (and `min-height: 24px`,
`padding: 4px 9px`) on the content box, so waybar's workspace buttons are 34 pt wide where noren
drew 26. What's left: the left and center islands are about 4 pt wider in noren, and text
advances differ by about half a point per module (CoreText vs Pango). A capture at an
integer scale (`grim -s 2`) would make a tighter check possible.
