# Spike: notch geometry and menu bar coexistence (NORE-26)

**Machine:** MacBook Pro 14" M4 (Mac16,1), macOS 27.0 (26A428), built-in display only, scaled to
"More Space" (1800 × 1169 pt @2x). makiwm 0.4.11 and VibeNotch (vibe-rpc) running.
**Prototype:** `spikes/notch` (`cargo run -p spike-notch -- screens` / `-- panel --help-ish flags`).
Screenshots are in `docs/spikes/img/notch-*.png` (top 80 pt of the display, 2x).

## Geometry (NORE-28)

`spike-notch screens` on this machine:

| Value | Reading |
|---|---|
| `frame` | 0, 0, 1800 × 1169 |
| `visibleFrame` | 0, 0, 1800 × 1131 (menu bar auto-hide **on**), 1800 × 1130 (auto-hide **off**) |
| `safeAreaInsets.top` | 38 |
| `auxiliaryTopLeftArea` | x 0, w 790, h 38 |
| `auxiliaryTopRightArea` | x 1010, w 790, h 38 |
| notch = gap between the two | **x 790, w 220, h 38** |

- The notch rect is `auxiliaryTopLeftArea.maxX … auxiliaryTopRightArea.minX`, height
  `safeAreaInsets.top`. Both auxiliary areas are zero-sized on displays without a notch, which is
  the "no notch" signal (external displays, and the notched panel's own "below the notch" modes:
  `1800×1125`, `1512×945`, … in the mode list).
- On a notched display, `visibleFrame` **always** excludes the 38 pt strip, even with the menu
  bar set to auto-hide. So `visibleFrame` cannot tell us whether the menu bar is visible.
- Notch size in points scales with the display mode (the hardware is fixed). From the mode list
  (`1800×1169`, `1512×982` default, `1352×878`, `1147×745`, `1024×665`), it ranges from about
  220 × 38 pt to about 125 × 22 pt. The prototype reads the auxiliary areas at runtime and never
  hard-codes numbers. **Not measured:** the actual readings in each mode, because switching the
  resolution re-tiles every window under makiwm. See "Manual checks".

## Window levels over the menu bar strip (NORE-27)

Each run puts one borderless non-activating `NSPanel` per screen at the top, 38 pt tall, then
lists the windows touching the strip (`spikes/tools/windows.swift`). The menu bar is the
WindowServer window `Menubar`, layer 24 (`kCGMainMenuWindowLevel`).

| Requested level | Where it ended up | Auto-hidden menu bar revealed by hover |
|---|---|---|
| 3 (`NSFloatingWindowLevel`) | **pushed down to y = 38** (AppKit keeps low-level windows out of the menu bar strip) | slides in above the empty strip |
| 24 (`NSMainMenuWindowLevel`) | y = 0 | **ordered above us**, and since the macOS 26+ menu bar has no background, its titles draw *on top of* our text (`notch-lvl24-hover.png`) |
| 25 (`NSStatusWindowLevel`) | y = 0 | **stays under us**: the bar covers it completely (`notch-lvl25-hover.png`) |
| 101 (`NSPopUpMenuWindowLevel`) | y = 0 | stays under us |

Gotcha found on the way: `NSPanel.setFloatingPanel(true)` **resets the level to 3**. Call it
before `setLevel`, or not at all.

## Menu bar auto-hide (NORE-29)

The setting is `NSGlobalDomain _HIHideMenuBar` (1 = "Always" here; no
`AppleMenuBarVisibleInFullscreen` key is written for that choice). Changing it posts the
distributed notification `AppleInterfaceMenuBarHidingChangedNotification`, which noren can observe.
The test set `_HIHideMenuBar = 0` ("Never"), posted the notification, ran the panels, then
restored the original value.

| Setting | Level 24 | Level 25 | `below` mode, level 25 |
|---|---|---|---|
| Always (current) | overlaps the revealed menu bar, garbled text | covers it | n/a |
| Never | equal level: whichever was ordered front last wins, so it flips when the menu bar re-orders | covers the visible menu bar | sits under it at y = 38 (`notch-never-below.png`) |

Only "Always" and "Never" were exercised. "In Full Screen Only" and "On Desktop Only" are listed
under manual checks.

## Spaces, fullscreen, Mission Control, Stage Manager (NORE-30)

- **Fullscreen apps:** a separate process (`spikes/tools/fullscreen.swift`) put a window into its
  own fullscreen Space. The bar at level 25 stayed visible there **with and without**
  `fullScreenAuxiliary` (`notch-otherapp-fullscreen-*.png`). On a notched display the
  fullscreen window starts below the notch strip, so the bar covers no app content in overlay
  mode. Recommendation: still set `fullScreenAuxiliary` (documented requirement), and add a
  `fullscreen: "show" | "hide"` option, since many people want the bar out of the way in fullscreen.
- **Mission Control:** the bar stays drawn on top at levels 25 and 101, and appears in every
  Space thumbnail (`notch-mission-control-lvl*.png`), the same as the system menu bar.
- **Spaces:** `canJoinAllSpaces | stationary` keeps one window on every Space, with no
  animation when switching. makiwm's virtual workspaces don't affect it.
- **Stage Manager:** checked later (NORE-98, macOS 27 with makiwm). The strip stays off-screen
  while full-width windows cover the left edge and slides in when the pointer reaches it. Its
  windows start at y 154 and sit at level 19, under the bar (level 24, 46 pt tall), so they never
  meet. The bar's frame, the reserved space and makiwm's window sizes didn't change, and turning
  it off put every window back.

## Scaling modes and external displays (NORE-31)

- Scaled modes: see Geometry. Everything derives from `NSScreen` at runtime. The bar must
  re-layout on `NSApplicationDidChangeScreenParametersNotification`, which fires on a mode
  change, a display arrangement change and hot-plug.
- External display without a notch: none attached during the spike. The same "no notch" path is
  exercised by the notched panel's `×1125` modes (zero auxiliary areas), so `notch: split` falls
  back to one full-width bar there. VibeNotch draws a *fake* 190 pt notch at the top center of the
  main screen when no screen has a notch, so `notch-margin` should also apply to an optional
  `notch-fallback-width` on notch-less screens (default 0 = no gap).

## Breathing room for notch overlays (VibeNotch)

The user runs **VibeNotch** (from vibe-rpc), a notch overlay at level 27 (`mainMenu + 3`).

- At rest ("live" mode) it is the notch plus a 74 pt "ear" on each side, so it spans
  **716 … 1084 pt** here.
- Its alert and expanded panels drop down over the bar (up to 460 pt and 660 pt wide). At level 27
  they draw above a bar at 24 or 25, which is what we want.

Splitting exactly at the notch edges (`notch-margin 0`, `notch-margin0.png`) puts the segments
right against VibeNotch's ears. So segments stop `notch-margin` points short of the notch:

- `notch-margin: 80` (74 pt ear + 6 pt air) leaves a clear gutter (`notch-margin80.png`).
- `max-segment` additionally caps each segment's width, so the halves become islands that hug
  the notch instead of running to the screen edges (`notch-margin80-max520.png`).

## Recommendations (for ADR-008 and the M1 bar window tasks)

Config, under each bar:

```jsonc
"menubar": "overlay",       // "overlay" | "replace" | "below"
"notch": "split",           // "split" | "ignore"
"notch-margin": 80,         // pt kept free on each side of the notch (notch overlays such as VibeNotch)
"max-segment": null,        // optional cap on each split half's width
"fullscreen": "show"        // "show" | "hide"
```

| Mode | Level | Frame | Behavior |
|---|---|---|---|
| `overlay` (default when auto-hide is on) | 24 | top strip, height = `safeAreaInsets.top` (or the menu bar height) | Yields to the system menu bar: a 1–2 pt tracking area at the top edge (plus the `Menubar` window appearing in the window list) fades the bar out and makes it click-through while the menu bar is revealed, then fades back in. This avoids the garbled overlap seen at level 24. |
| `replace` | 25 | top strip | Covers the menu bar for good. App menus are then reachable only from the keyboard (Ctrl-F2), so this is opt-in. |
| `below` (default when auto-hide is off) | 25 | directly under the menu bar (`frame.maxY − strip − height`) | `notch` is forced to `ignore`, because there's no notch below the strip. |

- Default `notch: split` on screens that report a notch, `ignore` elsewhere.
- Default `notch-margin: 80`. Notch overlays (VibeNotch, NotchNook, boring.notch) are common on
  notched Macs and use ears of about 70–80 pt. Users without one can set it to 8.
- Never call `setFloatingPanel(true)` after `setLevel`.
- Collection behavior: `canJoinAllSpaces | stationary | fullScreenAuxiliary | ignoresCycle`.
- Observe `AppleInterfaceMenuBarHidingChangedNotification` and
  `NSApplicationDidChangeScreenParametersNotification`, and recompute everything on either.
- Expect other top-of-screen bars (this machine also runs Übersicht's simple-bar, see
  `notch-lvl3.png`). noren doesn't try to detect them.

## Manual checks still open

These need hands-on testing because automating them would rearrange the user's windows:

1. Read the notch rect in `1512×982` (default) and `1147×745`, and in the `×1125` "below notch"
   mode (`spike-notch screens`).
2. "In Full Screen Only" and "On Desktop Only" auto-hide settings, with levels 24 and 25.
3. Stage Manager on: bar visibility and click-through over the strip. Done in NORE-98: no overlap.
4. A notch-less external display: one full-width bar, the correct `notch-fallback-width`, and the
   bar moving when the display is unplugged.
