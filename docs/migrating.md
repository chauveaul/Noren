# Coming from waybar

noren reads waybar's config and CSS as they are, so a Linux setup starts working right away.
What doesn't carry over are the parts tied to Linux: compositor modules (`sway/*`,
`hyprland/*`, `river/*`…) and the Linux commands in `on-click` and `exec`. `noren migrate`
converts those.

```sh
noren migrate --diff          # see what it would change in ~/.config/waybar/config
noren migrate                 # write ~/.config/noren/config.jsonc (and copy style.css)
noren validate && open -a Noren
```

It edits the text, so your comments and layout stay, and it prints each change with its line,
plus the things it left for you:

```text
changed    11  `hyprland/workspaces` → `niri/workspaces`: follows makiwm, AeroSpace, yabai or Spaces
check      11  `hyprland/submap` isn't available on macOS (…); remove it
changed    40  `pavucontrol` → `noren audio menu`: pick the output from a menu
changed    41  `wpctl set-volume @DEFAULT_AUDIO_SINK@ 5%+` → `noren audio volume +5%`: volume via CoreAudio
changed    12  this Mac has a notch: moved modules-center ("niri/window") to the start of modules-right
```

Options: `SRC` (another config), `-o FILE`, `--dry-run` (print the result), `--diff`,
`--force` (replace an existing noren config), `--notch` / `--no-notch` (the notch is detected
from this Mac's built-in display).

Over the 54 public configs noren tests against, migration takes the share of modules that run
on macOS from 85% to 97% ([corpus report](testing/corpus-report.md)).

## What it changes

**Modules.** Workspaces of every compositor become `niri/workspaces`, windows `niri/window`,
keyboard layouts `niri/language`. On macOS those three follow makiwm, AeroSpace, yabai or
plain Spaces ([Window managers](window-managers.md)), with waybar's options and CSS
(`button.focused`, `.active`, `.urgent`). Instance names stay: `hyprland/window#title` becomes
`niri/window#title`, and its CSS id is still `#window`.

Modules with no macOS counterpart (`sway/mode`, `hyprland/submap`, `sway/scratchpad`,
`gamemode`, `jack`…) are reported for you to remove; noren skips them with a warning meanwhile.

**Commands.**

| Linux | macOS |
|---|---|
| `pactl set-sink-volume @DEFAULT_SINK@ +5%`, `wpctl set-volume … 5%+`, `pamixer -i 5` | `noren audio volume +5%` |
| `pactl set-sink-mute … toggle`, `wpctl set-mute … toggle`, `pamixer -t` | `noren audio mute toggle` |
| `pavucontrol`, `helvum` | `noren audio menu` |
| `brightnessctl set 5%+`, `light -A 5` | `noren brightness +5%` |
| `blueman-manager` | Bluetooth settings |
| `nmtui`, `nm-connection-editor` | Network settings |
| `systemctl suspend` | `pmset sleepnow` |
| `swaylock`, `hyprlock`, `loginctl lock-session` | `pmset displaysleepnow` |
| `xdg-open` | `open` |

Commands it can't translate are reported: compositor CLIs (`swaymsg`, `hyprctl`: use
`makiwm msg`, `aerospace` or `yabai -m`), `notify-send`, `playerctl`, `wlogout`, and scripts
reading `/sys` or `/proc`.

**Bar options.** `ipc`, `gtk-layer-shell` and `passthrough` are commented out with the
reason. `exclusive` stays: with makiwm it keeps windows out of the bar's strip.

**The notch.** On a Mac with a notch, a top bar's `modules-center` would sit beside it. The
migration moves those modules to the start of `modules-right`, so you choose where they go
rather than noren at runtime.

## After migrating

- **Scripts.** Custom modules' scripts run as they are, through your login shell's `PATH`.
  Linux-only tools inside them need macOS equivalents; [Recipes](recipes.md) has macOS
  versions of the common ones (weather, VPN, containers, Focus…).
- **Fonts.** Install the fonts your style sheet names (Nerd Fonts:
  `brew install --cask font-jetbrains-mono-nerd-font`).
- **Outputs.** `output` names like `eDP-1` and `DP-1` work: noren names displays the way
  Linux does (or as makiwm reports them). `noren doctor` lists them.
- **The menu bar.** Decide how the bar shares the top of the screen
  ([Getting started](getting-started.md#the-menu-bar-and-the-notch)).
- **Permissions.** `noren permissions` lists what your modules need.

Anything else that differs is in the [parity matrix](parity.md) and
[known limits](known-limits.md).
