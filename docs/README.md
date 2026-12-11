# noren

![A noren bar](recipes/scripts.png)

noren is a status bar for macOS that reads [waybar](https://github.com/Alexays/Waybar)'s config
and style sheet. Bring your `config.jsonc` and `style.css` from Linux, and the same modules,
CSS ids, classes and states work. Where Linux and macOS differ (the tray, Wi-Fi, audio,
window managers), noren uses the Mac's own APIs and says so in the
[parity matrix](parity.md).

- **Native:** one `NSPanel` per bar per display, a Core Animation layer tree, CoreText. Idle
  CPU stays under 1% ([performance](performance.md)).
- **Mac-aware:** the notch, the menu bar (overlay, replace or sit below it), fullscreen
  apps, Spaces, light and dark mode, Accessibility display settings, multiple displays.
- **Window managers:** makiwm over its niri-compatible IPC, AeroSpace, yabai, or plain macOS
  Spaces, all rendered by waybar's `niri/workspaces` and `niri/window`
  ([guide](window-managers.md)).
- **Scriptable:** waybar's `custom` modules, `noren msg` over a socket, and C-ABI plugins.

Start with [Getting started](getting-started.md). If you're coming from waybar,
[Coming from waybar](migrating.md) converts your config.
