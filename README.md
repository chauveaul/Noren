# noren

![noren cycling through its themes](docs/assets/hero.gif)

A status bar for macOS that reads **waybar's config and style sheet**. Point it at your
`~/.config/waybar/config.jsonc` and `style.css`, and it draws the same bar natively, with AppKit
and Core Animation, in under 1% CPU.

```sh
brew install --cask chauveaul/tap/noren
noren migrate          # optional: convert a Linux waybar config (sway/Hyprland modules, pactl…)
open -a Noren
```

> **Status: release candidate.** Everything below works and is tested; 1.0 follows a beta
> period. [Getting started](docs/getting-started.md) · [Docs site](https://chauveaul.github.io/Noren/) ·
> [Demo video](docs/assets/demo.mp4) · [Themes](docs/themes.md)

## What it does

- **waybar-compatible.** Same JSONC schema, module names and options, same CSS node tree
  (`window#waybar`, `#workspaces button.focused`, `#battery.critical`…), same `custom` script
  protocol. 54 real-world configs are tested on every change.
- **Native and light.** One `NSPanel` per bar per display, a retained `CALayer` tree, CoreText.
  Under 1% CPU and ~20–30 MB; it sleeps while the screen is locked.
- **Mac-aware.** Flows around the notch; sits over, below, or in place of the menu bar; hides
  over fullscreen apps; follows light/dark, Reduce Motion, Increase Contrast; VoiceOver can read
  and click every module.
- **Window managers.** makiwm, AeroSpace, yabai or plain Spaces, all through waybar's
  `niri/workspaces` and `niri/window`.
- **Yours to script.** `custom` modules, `noren msg` over a socket, C-ABI plugins, 8 bundled
  themes (`noren theme list`) and [recipes](docs/recipes.md).

## waybar parity

| Area | Modules | How |
|---|---|---|
| Clock, system and power | 18 | IOKit, IOReport, SMC/HID sensors, DisplayServices, launchd |
| Network and Bluetooth | 2 | SystemConfiguration, CoreWLAN, IOBluetooth |
| Audio and media | 7 | CoreAudio (incl. a process tap for `cava`), Now Playing for `mpris`, `mpd` |
| Window managers | 4 | makiwm's niri IPC, AeroSpace, yabai, Spaces; `wlr/taskbar` from the window list |
| Tray, menus, scripting | 8 | menu-bar extras via Accessibility + ScreenCaptureKit, native menus, plugins |
| Linux compositors | 31 ❌ | `sway/*`, `hyprland/*`, `river/*`… have no macOS meaning: `noren migrate` maps them to `niri/*` |

Every option, placeholder and CSS selector is classified in the
[parity matrix](docs/parity.md): 813 work the same, 356 through a macOS substitute, 54 are noren
extensions, and each of the 609 that can't exist on macOS says why and what to use instead.

## Building

```sh
cargo build --release
cargo xtask bundle --install     # ~/Applications/Noren.app (universal: --universal)
```

Requires macOS 13+ and Rust (pinned in `rust-toolchain.toml`; MSRV 1.88). Module groups are cargo
features, so `cargo build --no-default-features --features clock,system,wm-makiwm` makes a smaller
binary.

## Configuration

noren looks for `config.jsonc` (or `config`) and `style.css` in `~/.config/noren/`, then falls back
to `~/.config/waybar/`. `-c` and `-s` override both, as in waybar.

```sh
noren msg reload      # same as pkill -USR2 waybar
noren msg toggle      # same as pkill -USR1 waybar
noren msg signal 8    # replaces pkill -RTMIN+8 waybar (macOS has no real-time signals)
noren doctor          # what noren sees: files, permissions, displays, logs
```

## Documentation

- [Getting started](docs/getting-started.md), [coming from waybar](docs/migrating.md),
  [themes](docs/themes.md), [FAQ](docs/faq.md)
- [Recipes](docs/recipes.md): ready-made scripts (weather, VPN, git, pomodoro, Focus, Time
  Machine, makiwm…)
- [Permissions](docs/permissions.md), [security](docs/security.md),
  [performance](docs/performance.md), [IPC](docs/ipc.md)
- [Architecture decision records](docs/adr/)
- [waybar parity matrix](docs/parity.md)
- [Tests](docs/testing/README.md) and the [waybar corpus report](docs/testing/corpus-report.md)
- [Spike reports](docs/spikes/)
- [Contributing](CONTRIBUTING.md)

## License

MIT, like waybar. See [LICENSE](LICENSE) and [ADR index](docs/adr/README.md#license) for why.
