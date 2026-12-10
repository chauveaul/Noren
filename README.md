# noren

A status bar for macOS that reads **waybar's config and style sheet**. Point it at your existing
`~/.config/waybar/config.jsonc` and `style.css`, and it draws the same bar natively, with AppKit
and Core Animation, at a fraction of a WebView's memory.

> **Status: pre-alpha (milestone M0, foundations and spikes).** Nothing draws a bar yet. The
> architecture decisions are in [`docs/adr/`](docs/adr/) and the waybar feature matrix is in
> [`docs/parity.md`](docs/parity.md).

## Goals

- **waybar-compatible.** Same JSONC schema, same module names and options, same CSS node tree
  (`window#waybar`, `#workspaces button.focused`, `#battery.critical`…). See the
  [parity matrix](docs/parity.md) for what maps 1:1, what uses a macOS substitute, and what is
  impossible.
- **Native and light.** One borderless `NSPanel` per bar, a retained `CALayer` tree, CoreText for
  text. Idle cost is close to zero.
- **Notch-aware.** Splits around the camera housing on notched MacBooks, and can sit over, below,
  or in place of the system menu bar.
- **Works with tiling WMs.** makiwm (native `niri/*` modules), AeroSpace and yabai.

## Building

```sh
cargo build --release
./target/release/noren --list-modules
```

Requires macOS 14+ and Rust (pinned in `rust-toolchain.toml`; MSRV 1.88). Module groups are cargo
features, so `cargo build --no-default-features --features clock,system,wm-makiwm` makes a smaller
binary.

## Configuration

noren looks for `config`/`config.jsonc` and `style.css` in `~/.config/noren/`, then falls back to
`~/.config/waybar/` (then `$XDG_CONFIG_DIRS`). `-c` and `-s` override both, as in waybar.

```sh
noren msg reload      # same as pkill -USR2 waybar
noren msg toggle      # same as pkill -USR1 waybar
noren msg signal 8    # replaces pkill -RTMIN+8 waybar (macOS has no real-time signals)
```

## Documentation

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
