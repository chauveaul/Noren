macOS has no StatusNotifierItem protocol: the tray shows other apps' **menu-bar extras**,
listed through Accessibility and drawn from a ScreenCaptureKit capture of the menu bar.
Clicking an item opens that app's menu under its real spot in the menu bar.

- It needs Accessibility (to list and click items) and, for icons, Screen Recording. Without
  Accessibility the tray shows a ⚠︎ that opens the right System Settings pane.
- The "⋯" button lists every item, to show, hide or open each one; your picks are kept in
  `~/Library/Application Support/noren/tray.json`.
- Icons are recaptured every `icon-interval` seconds (10) or when an item moves.
