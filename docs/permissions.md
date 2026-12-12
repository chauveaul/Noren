# Permissions (NORE-109)

macOS gates some of what a status bar shows behind privacy permissions (TCC). noren asks
only when a configured module needs one, and keeps working, degraded, without it.

| Permission | Modules | Without it | Settings pane |
|---|---|---|---|
| Accessibility | `tray` (list and click menu-bar extras), `macos/window` (focused window title) | tray: a ⚠︎ with `.no-permission` whose click opens the pane; window: the app's name | Privacy & Security → Accessibility |
| Screen Recording | `tray` with `icons` (default) | item names instead of icons | Privacy & Security → Screen & System Audio Recording |
| System Audio Recording | `cava` | hidden | Privacy & Security → Screen & System Audio Recording |
| Location | `network` (Wi-Fi name) | `essid-fallback` (or the `essid-map` name), `.essid-unavailable.no-permission` | Privacy & Security → Location Services |
| Bluetooth | `bluetooth`, `upower` (peripheral batteries) | bluetooth: no controller; upower: Magic devices only | Privacy & Security → Bluetooth |

- `noren permissions` lists what your config needs and each permission's state; `noren
  permissions open <accessibility|screen-recording|system-audio|location|bluetooth>` opens the
  pane. `noren doctor` includes the same report: `✗` when a module can't work, `!` when it
  degrades.
- Location, Bluetooth and System Audio need the usage strings in `Noren.app`'s Info.plist
  (`scripts/bundle.sh`); a bare `noren` binary is denied without a prompt. A link to the app's
  binary (Homebrew's `noren`) counts as the app: noren runs itself again from inside
  `Noren.app`. Accessibility and
  Screen Recording are granted to whatever process runs noren (Terminal when run from it).
- macOS ties grants to the bundle id and signature: sign with `scripts/signing-cert.sh` so
  they survive rebuilds.
- The registry lives in `noren_core::permissions` (platform-free, unit-tested); state queries in
  `noren_macos::permissions`. A module that starts needing a permission adds a row there and
  here.
