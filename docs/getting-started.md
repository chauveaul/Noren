# Getting started

## Install

```sh
brew install --cask chauveaul/tap/noren          # stable
brew install --cask chauveaul/tap/noren@beta     # release candidates
```

The cask installs `Noren.app` and links the `noren` command. Other ways:

- **DMG:** download `Noren-<version>.dmg` from the
  [releases](https://github.com/chauveaul/Noren/releases) and drag Noren to Applications.
- **Nix:** `nix run github:chauveaul/Noren`, or in nix-darwin
  `services.noren.enable = true` with `inputs.noren.darwinModules.default` (see `flake.nix`).
- **From source:** `cargo xtask bundle --install` builds `~/Applications/Noren.app`
  (Rust 1.88+ and Xcode's command-line tools).

noren runs on macOS 13 or later (CI tests 14, 15 and 26), Apple Silicon and Intel.

## Keep your permissions across updates

macOS remembers permissions (Accessibility, Screen Recording, Location) by the app's
signature. Make a local signing certificate once, and the cask signs every update with it:

```sh
curl -fsSL https://raw.githubusercontent.com/chauveaul/Noren/main/scripts/signing-cert.sh | sh
brew reinstall --cask noren
```

## First run

```sh
open -a Noren
```

With no config, noren shows its default bar. It reads, in order:

1. `~/.config/noren/config.jsonc` (or `config`, `config.json`) and `style.css` next to it;
2. `~/.config/waybar/config` and `style.css`, so a waybar setup works as is.

`style-dark.css` and `style-light.css` next to the config follow the system appearance. Both
files reload when you save them.

```sh
noren print-default-config > ~/.config/noren/config.jsonc   # start from the default
noren print-default-style  > ~/.config/noren/style.css
noren validate     # check the config and style sheet
noren doctor       # what noren sees: files, permissions, displays, logs
```

Editors complete config keys with the schema: add `"$schema"` pointing at the output of
`noren print-schema > ~/.config/noren/schema.json`.

## Permissions

noren asks for a permission only when a module you configured needs it, and every module
works without it in a reduced form: the tray needs Accessibility, its icons need Screen
Recording, the Wi-Fi name needs Location. `noren permissions` lists what your config needs;
[Permissions](permissions.md) has the details.

## The menu bar and the notch

A top bar shares the screen with macOS's menu bar. The `menubar` option picks how:

| `menubar` | The bar |
|---|---|
| `auto` (default) | `overlay` if the menu bar hides automatically, else `below` |
| `overlay` | sits in the menu bar's strip; the menu bar draws over it when revealed |
| `replace` | covers the menu bar for good |
| `below` | sits under the menu bar |

To give the bar the top of the screen, turn on System Settings → Control Center →
"Automatically hide and show the menu bar". On a notched display, modules flow around the
notch; `modules-center` moves to the side with more room.

## Start at login

```sh
noren login-item enable      # a LaunchAgent that restarts noren if it crashes
noren login-item status
```

## Control it

```sh
noren msg toggle             # hide or show the bars (waybar's SIGUSR1)
noren msg reload             # reload config and style (SIGUSR2)
noren msg list               # modules, what they show, updates per minute
```

[Command line](reference/cli.md) and [IPC](ipc.md) have the rest.

## Update and uninstall

```sh
noren check-update                 # noren never checks on its own
brew upgrade --cask noren
brew uninstall --cask --zap noren  # also removes its LaunchAgent and settings
```
