# Roadmap

What's planned after 1.0, roughly in order. Nothing here is promised; the
[issues](https://github.com/chauveaul/Noren/issues) and
[Discussions](https://github.com/chauveaul/Noren/discussions) decide the order.

## Next

- **Notarized releases.** The pipeline is built (Developer ID signing, notarization,
  stapling); it needs the Apple Developer account. Then the DMG opens without a warning and the
  local signing certificate becomes optional.
- **External monitor brightness.** `backlight` over DDC/CI for monitors macOS doesn't drive
  itself.
- **Styled popovers.** Menus and the calendar drawn with your CSS instead of native menus.
- **Stage Manager**, checked and adjusted.

## Later

- **Event-driven modules** where macOS allows it: Bluetooth connections, the privacy
  indicators, window titles. Fewer wakeups, faster updates ([performance](performance.md)).
- **jiff for the clock's formatting**, replacing chrono (unmaintained, RUSTSEC-2026-0543;
  noren only uses it for locale-aware `strftime`).
- **Group drawers:** `always-visible-class` and the `.drawer-leader` node.
- **More languages** for noren's own messages (English and French today): contributions
  welcome, one `.ftl` file each.
- **A Swift/C plugin SDK** with examples, on top of the C ABI.
- **Sharing:** `noren msg screenshot` already draws a bar; a gallery of user themes could
  come from it.

## Not planned

- Wayland compositor modules on macOS (`sway/*`, `hyprland/*`): `noren migrate` maps them.
- In-app auto-updates: Homebrew and nix handle updates (ADR-009).
- A GUI settings app: the config is the interface, as in waybar.
