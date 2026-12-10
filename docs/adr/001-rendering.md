# ADR-001: Rendering: NSPanel per bar, retained CALayer tree, CoreText

- **Status:** Accepted
- **Date:** 2026-12-10
- **Tasks:** NORE-2, NORE-33..38 (spike: `docs/spikes/render.md`), NORE-26..32 (`docs/spikes/notch.md`)

## Context

A status bar redraws a few short strings once a second and sits idle the rest of the time. It
has to look like native menu bar text, cost close to nothing when idle, and draw GTK-style boxes
(backgrounds, borders, radius, padding, margins) from CSS. waybar gets this from GTK3. On macOS we
draw it ourselves.

## Decision

**Window.** Each bar on each display is a borderless, non-activating `NSPanel`
(`NSWindowStyleMask::NonactivatingPanel`). Its collection behavior is `canJoinAllSpaces |
stationary | ignoresCycle | fullScreenAuxiliary`; `hidesOnDeactivate = false`; it is transparent
(`backgroundColor = clear`, `opaque = false`, no shadow).

- **Call `setFloatingPanel(true)` before `setLevel`.** It resets the level to 3. The notch spike
  hit this bug.
- Window level comes from the `menubar` mode (ADR-008): `overlay` = 24 (the menu bar draws over
  the bar on hover), `replace` and `below` = 25. waybar's `layer` maps onto these (parity.md).
- One panel per (bar config × matching output). Panels are rebuilt on
  `NSApplicationDidChangeScreenParametersNotification`.

**Tree.** The panel's content view hosts a layer-backed view. **Its own layer is never used for
content:** AppKit resets `geometryFlipped` on a view's backing layer. All content goes into a
flipped root sublayer (render spike).

Each node of the waybar widget tree (`window#waybar` → `.modules-*` boxes → groups → module →
label) is one `CALayer`:

- box CSS (`background-color`, `border*`, `border-radius`, `opacity`, `box-shadow`) maps to
  `CALayer` properties
- `background-image` gradients use `CAGradientLayer`
- graphs (`cpu_graph`, `custom-graph`) use `CAShapeLayer`
- `transition` / `:hover` animations use implicit `CABasicAnimation`s, which run on the render
  server and cost nothing in our process

**Text.** CoreText (`CTLine`, with `CTTypesetter` for `max-length` truncation) draws into each
label's layer from the layer delegate's `drawInContext:`:

- `contentsScale` = the screen's backing scale
- smoothing on (`setShouldSmoothFonts`), subpixel positioning on

CATextLayer was rejected: it renders visibly thinner than native menu bar text (no stem darkening).
CoreText into a layer is pixel-identical to `NSTextField`. CoreText also gives the exact metrics the
layout engine needs.

Glyph fallback uses an explicit cascade list (`kCTFontCascadeListAttribute`). The first family
in `font-family` comes first, then the remaining CSS families, then the system font. Nerd Font
PUA glyphs need this; emoji fall back on their own.

**Layout.** `taffy` flexbox. GTK `GtkBox` horizontal maps to `flex-direction: row`, `spacing` to
`gap`, and `expand-*` to `flex-grow`. The center box is centered against the full bar width when
`fixed-center` is set. Notch split (ADR-008) is a layout constraint: left and right segments get
`[0, notch.x − notch-margin]` and `[notch.maxX + notch-margin, width]`, each capped by
`max-segment`.

**Redraw policy.** Only a label whose text, style or size changed calls `setNeedsDisplay`.
Layout is recomputed only when a measured size changes. No timer drives frames: an idle bar
costs no CPU.

**Blur.** `backdrop-filter: blur()` / `-noren-material` put an `NSVisualEffectView`
(`behindWindow` blending) behind the box. `CABackdropLayer` is private and doesn't blur other
windows (spike).

## Alternatives considered

- **GTK3 via Homebrew.** CSS would be compatible for free, but it brings a ~100 MB dependency
  tree, has no layer-shell, the text isn't native, and it's poorly maintained on macOS.
- **WKWebView (Übersicht style).** Real CSS, but 80–150 MB RAM, slow cold start, and a
  JS bridge for every update. Leaving that cost behind is the point of noren.
- **SwiftUI front end with a Rust core.** Two languages and two build systems, and SwiftUI
  gives less control over per-node drawing and metrics than layers do.
- **CATextLayer.** Thinner text (above). It's cheaper only at 60 Hz (3.2% vs 4.4% CPU), which
  a status bar never reaches. At 1 Hz both cost ~0.13%.
- **Metal / wgpu.** Overkill for static text; we'd lose CoreText's native rasterizer and pay for
  a GPU context.

## waybar behaviors we can't match

- No layer-shell: there are no `layer`, `exclusive` or `passthrough` semantics from the
  compositor. Mapped to window levels, struts recipes and `ignoresMouseEvents` (ADR-008).
- GTK theme inheritance (Adwaita defaults) doesn't exist. noren's user-agent stylesheet
  reproduces waybar's look with an empty `style.css` (ADR-002).

## Consequences

- Every visual CSS property needs an explicit mapping to layer properties; unmapped ones warn
  (ADR-002).
- Text measurement is synchronous on the main thread (CoreText is thread-safe, so measuring
  can move to workers if profiling shows a need).
- Energy: the M0 numbers come from `top`, not from Instruments. A real Energy Log trace is part of
  the M5 performance pass.
