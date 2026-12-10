# Spike: CALayer + CoreText rendering quality and cost (NORE-33)

**Machine:** MacBook Pro 14" M4, macOS 27.0, built-in display at 2x. Fonts: SF (system) and
Hack Nerd Font. **Prototype:** `spikes/render` (`cargo run -p spike-render -- compare|bench|blur`).
Screenshots: `docs/spikes/img/render-*.png`.

## Text path: CATextLayer vs CoreText into the layer (NORE-34)

`spike-render compare` draws the same string (`SF 13` plus Nerd Font icons and emoji) five ways,
on the bare transparent window (left) and on an 85% dark slab (right). See
`render-compare.png`.

| Path | Result |
|---|---|
| `CATextLayer` with an `NSAttributedString` | Correct glyphs and fallback, but **visibly thinner** than AppKit text on both backgrounds. CATextLayer draws without font smoothing ("stem darkening"), and the menu bar and `NSTextField` use smoothing. |
| CoreText (`CTLineDraw`) into a bitmap, `setShouldSmoothFonts(true)` + subpixel positioning | **Pixel-identical weight to `NSTextField`** (checked at 4x zoom). This is what native menu bar text looks like. |
| `NSTextField` (AppKit reference) | Reference. Heavier than CATextLayer, the same as CoreText with smoothing. |

On transparency: since macOS 10.14 there is no subpixel (LCD) anti-aliasing at all, so the old
"font smoothing breaks on a transparent background" problem is now just the smoothing/dilation
difference above. It is controlled per context, so it works on a clear window.

**Decision (goes into ADR-001):** text is drawn with CoreText (`CTLine`, later `CTTypesetter`
for truncation) into each text node's own layer, with smoothing on. Two options:
`CALayer` with a delegate `drawInContext:` (`contentsScale` set, `needsDisplayOnBoundsChange`),
or a `CGImage` as `contents`. The delegate form is preferred because it avoids allocating an image
per update (see the cost numbers). CoreText also gives the exact metrics (`typographicBounds`)
that taffy needs to measure text nodes, which CATextLayer doesn't expose.

## Nerd Font and emoji fallback (NORE-35)

- Without a cascade list, the Nerd Font private-use glyphs (U+F017, U+F1EB, U+F240, U+E795,
  U+F179) render as **`?` boxes** in SF. System fallback doesn't search user-installed fonts for
  the private-use area.
- With an explicit cascade list on the primary font
  (`NSFontDescriptor.fontDescriptorByAddingAttributes([.cascadeList: [Hack Nerd Font]])`, or
  `kCTFontCascadeListAttribute` in CoreText), every icon renders on both paths.
- Emoji (🔋 ✅) fall back to Apple Color Emoji automatically, with or without the list.

**Decision:** the CSS `font-family` list becomes the cascade list, in order. When
none of the listed families covers the private-use area, append the first installed `* Nerd Font`
family found via `NSFontManager.availableFontFamilies`, so waybar configs that rely on
system-wide fontconfig fallback still show their icons. This is logged once at debug level.
Unresolvable glyphs are logged once per glyph.

## Retina and contentsScale (NORE-36)

- A layer at `contentsScale = 1` on a 2x display is visibly soft (rows "contentsScale 1" and
  "CoreText bitmap @1x" in `render-compare.png`).
- **Rule:** every content-bearing layer gets `contentsScale = window.backingScaleFactor`. On
  `NSWindowDidChangeBackingPropertiesNotification` (fires when a window moves to a display with
  another scale), noren walks the tree, updates `contentsScale` and calls `setNeedsDisplay` on
  text and image layers. Plain color/border layers don't care.
- **Not tested on hardware:** no 1x external display was attached. Moving a panel between 1x and 2x
  displays is a manual check. The handling is the standard AppKit pattern and the notification is
  documented.
- Geometry gotcha: AppKit owns a layer-backed view's own layer and resets its `geometryFlipped`.
  In the spike, rows set on `view.layer()` came out bottom-up. Put a flipped root sublayer under
  the view's layer, as makiwm's `OverlayWindow` does.

## Cost of label updates (NORE-37)

One label on a level-25 panel, updated with a timestamp. 20 s per run, release build, measured
with `getrusage` (our process), `ps cputime` deltas (WindowServer) and `top` POWER (energy impact):

| Path | Rate | noren CPU | `top` POWER | WindowServer CPU over the run |
|---|---|---|---|---|
| CATextLayer | 1 Hz | 0.13% of a core | 0.0 | 47.1% |
| CATextLayer | 60 Hz | 3.15% | 3.1 | 47.2% |
| CoreText → new CGImage each update | 1 Hz | 0.14% | 0.0 | 46.1% |
| CoreText → new CGImage each update | 60 Hz | 4.41% | 4.0 | 47.6% |
| (no spike running) | | | | 48.2% |

- WindowServer on this machine already sits at about 48% with nothing from us running (other
  overlays, makiwm, a video). Our contribution is inside that noise, so it is **not resolvable
  with this method**. A clean measurement would need an idle machine and
  `xctrace record --template "Activity Monitor"`, or `powermetrics` (which needs sudo).
- At 1 Hz, which is every clock, CPU and memory module, either path costs nothing measurable, and
  there are no idle wake-ups beyond the timer.
- At 60 Hz (only for things like cava visualizers or animated sliders) the naive CoreText path
  costs a third more than CATextLayer, because it allocates a bitmap and a layer per frame. The
  delegate-drawn layer recommended above reuses its backing store, which closes most of that gap.
  To confirm in M1's renderer benchmark.
- Implication for the scheduler (ADR-003): coalesce updates to at most one Core Animation
  transaction per display refresh, and never redraw a label whose text didn't change.

**Not done:** an Instruments Energy Log trace. `xctrace` is installed, but the numbers are
dominated by WindowServer's baseline on a busy desktop, so this was deferred to the M5
performance epic, where a reproducible idle-machine benchmark belongs.

## Blur behind rounded slabs (NORE-38)

`spike-render blur` puts three rounded slabs over a high-contrast striped window from another
level (`render-blur.png`):

| Approach | Blurs other windows? | Rounded? | Notes |
|---|---|---|---|
| `NSVisualEffectView` (`.hudWindow`, `.behindWindow`, `.active`) with `layer.cornerRadius` + `masksToBounds` | **Yes**, stripes fully diffused | Yes | Public API. Material controls tint and saturation. |
| `CABackdropLayer` (private) + `CAFilter gaussianBlur`, `windowServerAware = true` | **No**, stripes stay crisp | Yes | Only samples content inside its own window, so it's useless for a bar over the desktop. |
| Plain 55% slab | n/a | Yes | Baseline. |

**Decision:** blur is opt-in through a noren CSS extension (`backdrop-filter: blur(Npx)` on a
module or group box, see ADR-002). It is implemented with one `NSVisualEffectView` per blurred
box, rounded with `border-radius`. The blur radius isn't adjustable through public API; the
material is chosen by `-noren-material` (default `hud`). The private
`CGSSetWindowBackgroundBlurRadius` blurs a whole rectangular window and was not pursued.
