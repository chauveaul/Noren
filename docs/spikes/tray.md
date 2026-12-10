# Spike: system tray (menu bar extras) on macOS (NORE-39)

**Machine:** MacBook Pro 14" M4, macOS 27.0, menu bar set to auto-hide "Always", 22 status items
from 15 apps. **Prototype:** `spikes/tray` (`cargo run -p spike-tray -- list | capture <dir> |
press <bundle-id> [n] [shot.png]`) plus `spikes/tools/sck-capture.swift` (ScreenCaptureKit).
Screenshots: `docs/spikes/img/tray-*.png`.

## Enumerating items (NORE-40)

- For every running app: `AXUIElementCreateApplication(pid)` → `AXExtrasMenuBar` →
  `AXChildren`. Each child is an `AXMenuBarItem` (subrole `AXMenuExtra`) with `AXPosition` and
  `AXSize`. Third-party apps rarely set `AXTitle`, `AXDescription` or `AXIdentifier` (only jcode,
  Karabiner and one Raycast item do), so the stable key is **bundle id + index**.
- **macOS 26+ change:** the system items (Now Playing, Sound, Wi-Fi, Battery, Control Center,
  Clock) now belong to **`com.apple.MenuBarAgent`**, not Control Center or SystemUIServer, and are
  wrapped in an `AXGroup` with subrole `AXHostingView` (SwiftUI). The real `AXMenuBarItem` is the
  group's child, and it carries a proper identifier (`com.apple.menuextra.wifi`, `…sound`,
  `…battery`, `…controlcenter`, `…clock`, `…now-playing`) and a live description
  ("Wi-Fi, connected, 2 bars"). The spike unwraps these groups.
- MenuBarAgent also exposes an `AXButton` "Show Hidden Menu Bar Items": macOS 26+'s built-in
  Bartender-style hiding. Hidden items keep valid AX elements, but their frames are stacked
  behind that chevron (x ≈ 1018–1070 here).
- **Cost:** a full scan of about 120 apps takes **0.9–1.0 s** with a 0.25 s per-app messaging
  timeout, because most apps have no extras and some answer slowly. So the scan runs on a worker
  thread. It rescans an app on `NSWorkspaceDidLaunchApplication`/`…Terminate` and otherwise
  only re-reads known apps, which is cheap.
- `AXPosition` is **not settable** on any item, so items can't be moved through Accessibility.

## Icons (NORE-41)

- Status items are **not separate windows anymore**. `CGWindowList` shows only 3 layer-25 windows
  for 22 items, and none of them matches an item frame.
- Each app owns full-width (1800 × 39) layer-0 windows that hold its *app menus*, not its status
  items. MenuBarAgent owns several layer-24 windows. One of them is the **composited menu bar
  (app menus and every status item)**, rendered even while the menu bar is auto-hidden and
  off-screen (`tray-composite-menubar.png`). The others hold partial or stale copies
  (`tray-single-item-window.png`), so they aren't usable per item.
- `CGWindowListCreateImage` is **obsoleted in the macOS 15 SDK**. Swift won't compile it, and
  calling the symbol from Rust is unsupported. Use **ScreenCaptureKit**:
  `SCShareableContent` (30 ms) → `SCContentFilter(desktopIndependentWindow:)` →
  `SCScreenshotManager.captureImage`. That takes **13–60 ms per capture** and works with the window
  off-screen.
- **Chosen icon path:** capture the composite MenuBarAgent window once per refresh and crop every
  item by its AX frame (`tray-icons-sheet.png`: all visible items come out cleanly).
- Light vs dark (`tray-light-vs-dark.png`): on the notched built-in display the menu bar
  background stays black and icons stay white in both appearances. On a notch-less display, the
  macOS 26+ menu bar tints with the wallpaper, so noren must not assume a background. It turns each
  crop into a **template**: alpha = luminance distance from the sampled background colour, tinted
  with the CSS `color` of `#tray > button`. Coloured icons (badges) keep their colour where the
  saturation is above a threshold. Inspired by how Ice and SketchyBar's `alias` work.
- Hidden items aren't drawn in the composite (they collapse behind the chevron). To show them,
  noren either asks the user to un-hide them in System Settings → Menu Bar, or briefly presses
  "Show Hidden Menu Bar Items", captures, and collapses. The first is the default; the second is an
  option because it flickers the real menu bar.
- Refresh: recapture when `AXValueChanged`/`AXLayoutChanged`/`AXTitleChanged` fire on an item
  (an `AXObserver` per app), plus a slow 5 s safety poll. Never at the frame rate.

## Opening menus (NORE-42)

- `AXPress` on an item opens its real menu **at the item's real position** in the system menu bar
  (`tray-press-uebersicht.png`). macOS also **reveals the auto-hidden menu bar** while the menu is
  open.
- `AXPress` **blocks for the whole messaging timeout and returns `kAXErrorCannotComplete`
  (-25204)**, because the target app enters its menu-tracking loop and stops answering until the
  menu closes. The menu still opens. So the call must run off the main thread, with a short
  timeout, and the error ignored.
- `AXShowMenu` is offered too and behaves the same. System items accept both.
- **Repositioning the menu under noren's icon isn't possible.** `AXPosition` is read-only, and
  status items no longer have their own windows that could be moved (Ice's technique on older
  macOS). Moving items with synthetic ⌘-drags is invasive and fragile. **Decision: accept the
  system position.** Clicking a tray icon in noren opens the app's menu under the item's real
  spot. In noren's `overlay` mode that spot is right above our bar, which reads naturally.

## Auto-hidden menu bar and the notch (NORE-43)

- With the menu bar hidden, enumeration and capture both work: the elements stay alive, and the
  composite window is off-screen but still rendered.
- Items **hidden behind macOS's chevron** still respond to `AXPress`, and their menu opens at
  the collapsed position, right of the notch (`tray-press-hidden-karabiner.png`).
- Items that don't fit to the right of the notch are what macOS collapses on a notched
  display. Same treatment as above.

## Control Center and system items (NORE-44)

| Item | AX identifier | Press opens | Mirror in noren? |
|---|---|---|---|
| Wi-Fi | `com.apple.menuextra.wifi` | Wi-Fi menu | Use the native `network` module. Mirror is optional. |
| Sound | `com.apple.menuextra.sound` | volume menu | `pulseaudio`-equivalent module instead |
| Battery | `com.apple.menuextra.battery` | battery menu | `battery` module instead |
| Control Center | `com.apple.menuextra.controlcenter` | Control Center | **Yes**: no module equivalent |
| Clock | `com.apple.menuextra.clock` | Notification Center/widgets | **Yes**, as the `on-click` target of the `clock` module |
| Now Playing | `com.apple.menuextra.now-playing` | media controls | `mpris` module instead |
| Show Hidden Menu Bar Items | (button, no id) | expands hidden items | Internal use only |

The `tray` module skips MenuBarAgent items by default, since the native modules cover them. A
`show-system-items: [...]` option opts specific identifiers back in. The `clock` and a new
`controlcenter` action can call `AXPress` on those identifiers, which waybar users would otherwise
miss entirely.

## Permissions and design (NORE-45)

| Feature | Permission | Without it |
|---|---|---|
| Enumerate items, open menus (`AXPress`) | **Accessibility** (`AXIsProcessTrusted`) | `tray` shows nothing, and logs once with a link to the settings pane |
| Item icons | **Screen Recording** (ScreenCaptureKit) | `tray` falls back to text labels (app name, or `AXDescription`) |

- Both are prompted lazily, only when a `tray` module is configured, and with
  `kAXTrustedCheckOptionPrompt` and `CGRequestScreenCaptureAccess`. noren must be a signed `.app`
  with a stable bundle id (ADR-007), or the grants reset on every rebuild.
- macOS 15+ shows a recurring "… is capturing your screen" reminder for apps using Screen
  Recording. ScreenCaptureKit's per-window screenshots are subject to it, so the docs say so, and
  `"icons": false` turns capture off.
- **Design:** a `tray` worker thread owns AX (scan, observers) and ScreenCaptureKit (one composite
  capture, debounced to 250 ms). It sends `TrayItems { key, label, icon, frame }` to the main
  thread over the update channel (ADR-003). A click on the noren button runs
  `AXPress` on the worker. Right click sends `AXShowMenu`. Middle click is reserved
  (waybar's tray has no middle-click action either).
