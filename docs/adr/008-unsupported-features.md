# ADR-008: Unsupported waybar features and their macOS substitutes

- **Status:** Accepted
- **Date:** 2026-12-10
- **Tasks:** NORE-9, NORE-32 (notch), NORE-46 (tray), NORE-53 (screen space)
- **Evidence:** `docs/spikes/{notch,render,tray,sensors,screen-space}.md`, `docs/parity.md`

## Context

waybar runs on wlroots-style compositors with layer-shell, D-Bus, sysfs and logind. None of these
exist on macOS. Meanwhile, a MacBook has a notch, a system menu bar that noren must coexist
with, and TCC permissions. This ADR is the single list of differences. The row-level detail
(1,700+ rows) is in `docs/parity.md`, generated from waybar 0.16.0's man pages.

## Decision: the substitutes matrix

| waybar feature | macOS reality | noren does | Parity |
|---|---|---|---|
| layer-shell surface, `layer` | No layer-shell | `NSPanel` at window levels: `top` → 25 (24 in `overlay` mode), `bottom` → desktop level, `overlay` → screen-saver level (ADR-001) | 🔁 |
| `exclusive` (exclusive zone) | No API to shrink other apps' `visibleFrame` | In `overlay`/`replace` mode on a notched screen nothing is needed: `visibleFrame` already excludes the 38 pt strip. Otherwise: makiwm handshake (`SetExclusiveZones`, NORE-432), recipes for yabai `external_bar` and AeroSpace `gaps.outer.top`. No WM means documented overlap (`screen-space.md`) | 🔁 |
| `passthrough` | | `ignoresMouseEvents` | ✅ |
| `output` names (`eDP-1`) | Connectors are not exposed | `NSScreen.localizedName` (= makiwm output names) and "make model serial"; `noren --list-outputs` | 🔁 |
| `mode: hide` + `modifier-reset` | No compositor key events | Global `flagsChanged` monitor (Accessibility) | 🔁 |
| `ipc` (sway bar IPC) | No sway | `noren msg show/hide/toggle/set-mode --bar` (ADR-005) | ❌→🔁 |
| `SIGRTMIN+N` | No real-time signals on Darwin | `noren msg signal N` + `waybar-signal` shim (ADR-005) | 🔁 |
| sway / Hyprland / river / dwl / Wayfire / mango / umbriel / ext-workspaces / wlr-taskbar modules | Wayland compositors | `niri/*` against makiwm (which speaks niri IPC), `aerospace/*`, `yabai/*` (➕) | ❌ + alternative |
| `tray` (StatusNotifierItem over D-Bus) | Status items belong to their apps, AXPosition is read-only | Mirror: enumerate via Accessibility (`AXExtrasMenuBar`), icons cropped from the composite MenuBarAgent window with ScreenCaptureKit, clicks via `AXPress` on a worker thread; system extras hidden by default (`tray.md`) | 🔁 |
| `mpris` (D-Bus) | MediaRemote is private and refuses unentitled callers since 15.4 | MediaRemote through the `/usr/bin/perl` adapter (stream + commands), AppleScript fallback (`sensors.md`) | 🔁 |
| `network` `{essid}` | SSID needs Location authorization; Location may be off system-wide | CoreWLAN when authorized; otherwise `essid-fallback` text or `essid-map` (gateway MAC → name). Never `system_profiler` (4.6 s, redacted) | 🔁 |
| `temperature` (hwmon / thermal zones) | No sysfs | IOHIDEventSystemClient (Apple Silicon) / SMC (Intel); `sensor` glob + `aggregate` (➕) | 🔁 |
| `cpu` frequency | No cpufreq | IOReport residency × pmgr DVFS tables, no sudo; `{e_frequency}`/`{p_frequency}` (➕) | 🔁 |
| `backlight` (sysfs) | | DisplayServices (built-in), DDC/CI via IOAVService (external) | 🔁 |
| `privacy` (PipeWire nodes) | | CoreAudio process list (input running) + CoreMediaIO (camera), deny-list for always-on listeners (CoreSpeech) | 🔁 |
| `wireplumber` / `pulseaudio` / `jack` / `sndio` | | CoreAudio for `pulseaudio`/`wireplumber`; `jack`/`sndio` ❌ | 🔁 / ❌ |
| `gamemode`, `wwan`, `inhibitor` shutdown | No equivalents | ❌ (documented, `custom` suggested) | ❌ |
| `systemd-failed-units` | launchd | Agents/daemons with a non-zero last exit status | 🔁 |
| GTK theme defaults, icon themes | | Embedded user-agent stylesheet; Nerd Fonts / SF Symbols (`sf:` prefix ➕) (ADR-002) | 🔁 |
| `menu-file` (GtkBuilder) | | NSMenu from the XML subset; styling limited to font and color | 🔁 |
| `cffi` modules | They link GTK | Content-returning plugin ABI (ADR-006) | 🔁 |

## Decision: the notch and the system menu bar (NORE-32)

Measured on a 14" M4 at 1800×1169: the notch is `x 790, w 220, h 38`. `visibleFrame` excludes
the 38 pt strip even with auto-hide on. Level 24 is overdrawn by the revealed menu bar, and
level 25 covers it.

New bar keys (➕), with defaults:

```jsonc
"menubar": "auto",      // auto | overlay | replace | below. auto = overlay if the menu bar auto-hides, else below
"notch": "split",       // split | ignore. Default: split on screens that report a notch
"notch-margin": 80,     // pt kept free on each side of the notch, for notch overlays (VibeNotch ~74 pt ears)
"max-segment": null,    // optional cap on each half's width, so splits don't sprawl
"notch-center": "right", // hide | left | right: where modules-center goes on a split bar
"notch-fallback-width": 0, // virtual gap on notch-less screens
"dock": "avoid",        // avoid | ignore: keep a bottom/side bar clear of a visible Dock
"fullscreen": "show"    // show | hide over fullscreen Spaces
```

- **`auto`** (default) follows the "Automatically hide and show the menu bar" setting and
  re-resolves when it changes (`AppleInterfaceMenuBarHidingChangedNotification`, NORE-83).
- **`overlay`** (level 24, top strip): fades out and becomes click-through while the system
  menu bar is revealed (top-edge tracking area plus the `Menubar` window), then comes back.
- **`replace`** (level 25): covers the menu bar for good. Opt-in, because app menus are then
  reachable only via Ctrl-F2.
- **`below`** (level 25, under the strip): `notch` is forced to `ignore`.
- **Split layout.** `modules-left` goes in `[0, notch.minX − notch-margin]` and `modules-right`
  in `[notch.maxX + notch-margin, width]`. Each is capped by `max-segment` and anchored to the
  outer edge. `modules-center` has nowhere to go under the notch, so `notch-center`
  (`hide | left | right`, default `right`, NORE-82) moves it to the inner end of a segment and
  logs a one-time hint. Lucas's config drops `modules-center` instead (NORE-418).
- `height: "notch"` (NORE-84) sizes the bar to `safeAreaInsets.top`. That's also the default
  height in `overlay` and `replace` modes on notched screens.
- When modules don't fit a segment, the overflow policy (NORE-86) applies. A segment never
  grows into the `notch-margin` zone.
- **Geometry** comes from `NSScreen.safeAreaInsets.top`, `auxiliaryTopLeftArea` and
  `auxiliaryTopRightArea`. It is recomputed on `NSApplicationDidChangeScreenParametersNotification`
  and `AppleInterfaceMenuBarHidingChangedNotification`.
- Open manual checks (scaling modes, "fullscreen only" auto-hide, Stage Manager, external
  display) are listed in `notch.md` and carried into the M1 bar window tasks.

## Decision: private APIs

Private frameworks and symbols are **`dlopen`/`dlsym`ed at runtime, never linked**. Each use
has a public fallback or a graceful "unavailable" state, so a macOS update degrades one module
instead of crashing the bar.

| Library | Symbols | Used by | If missing |
|---|---|---|---|
| `/usr/lib/libIOReport.dylib` | `IOReportCopyChannelsInGroup`, `IOReportCreateSubscription`, `IOReportCreateSamples(Delta)`, `IOReportState*`, `IOReportChannelGet*` | `cpu` frequency | `{*_frequency}` empty |
| `IOKit` SPI | `IOHIDEventSystemClientCreate/SetMatching/CopyServices`, `IOHIDServiceClientCopyEvent/CopyProperty`, `IOHIDEventGetFloatValue` | `temperature` | module hidden |
| `IOKit` SPI | `IOAVServiceCreateWithService`, `IOAVServiceReadI2C`, `IOAVServiceWriteI2C` | `backlight` (external DDC) | external displays not listed |
| `DisplayServices.framework` | `DisplayServicesGetBrightness/SetBrightness/CanChangeBrightness` | `backlight` (built-in) | `CoreDisplay_Display_GetUserBrightness` read-only |
| `MediaRemote.framework` | `MRMediaRemoteGetNowPlayingInfo`, `…ApplicationPID`, `…ApplicationIsPlaying`, `MRMediaRemoteRegisterForNowPlayingNotifications`, `MRMediaRemoteSendCommand`, `MRMediaRemoteSetElapsedTime` | `mpris` (loaded inside `/usr/bin/perl`, see `sensors.md`) | AppleScript backend (Music, Spotify) |
| `SkyLight.framework` | `SLSMainConnectionID`, `SLSCopyManagedDisplaySpaces` | `macos/spaces`, `workspaces` without a WM | module hidden |

Public but permission-gated: Accessibility (tray, hide mode), Screen Recording (tray icons),
Location (SSID), Bluetooth. `noren doctor` reports each one, and modules that lack their
permission show a `.no-permission` class instead of failing silently.

## Alternatives considered

- **Linking private frameworks.** A missing symbol would make dyld kill the process at launch.
- **Dropping the system menu bar (replace-only).** It breaks app menus for mouse users.
- **Shipping a helper with MediaRemote entitlements.** Apple doesn't grant them to third parties.

## Consequences

- Every ❌ in `docs/parity.md` must have a reason and an alternative. The generator enforces this.
- Every private API use goes in the table above with its fallback. Adding one needs an ADR update.
- M1's bar window tasks implement the keys above: NORE-57 (panel shell, levels, collection
  behavior), NORE-61 (`layer` mapping) and NORE-79..86 (notch geometry, split, margins, center policy).
