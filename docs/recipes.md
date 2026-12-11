# Recipes (NORE-412)

Ready-made `custom` modules and config patterns. The scripts are in
[`examples/scripts/`](https://github.com/chauveaul/Noren/tree/main/examples/scripts): POSIX `sh` with macOS's own tools, each printing
one line of waybar JSON (`text`, `tooltip`, `class`, `alt`, sometimes `percentage`). They print
nothing when what they watch isn't there, which hides the module. Copy the ones you want, and
`_lib.sh` with them:

```sh
mkdir -p ~/.config/noren/scripts
cp examples/scripts/_lib.sh examples/scripts/weather.sh ~/.config/noren/scripts/
```

Each script's header has the config block to paste; the ones below are the same. Style them by
the classes listed, as in the screenshots (Catppuccin Mocha colors, JetBrainsMono Nerd Font).

## Everyday scripts

![weather, VPN, containers, git and pomodoro modules](recipes/scripts.png)

| Script | Shows | Classes | Needs |
|---|---|---|---|
| `weather.sh [place]` | icon and temperature; place, conditions, humidity and wind in the tooltip | `.weather` | network (wttr.in) |
| `vpn.sh` | the connected VPN's name; `vpn.sh toggle [name]` connects or disconnects | `.connected`, `.disconnected` | a VPN in System Settings (Tailscale, WireGuard, IKEv2…) |
| `containers.sh` | running containers; their names in the tooltip | `.running`, `.idle` | Docker Desktop, OrbStack, Colima or Podman |
| `git.sh <repo>` | branch, changed files, commits ahead/behind | `.clean`, `.dirty`, `.ahead`, `.behind` | git |
| `pomodoro.sh` | 25/5 minute timer; click to start or pause, right-click to reset | `.work`, `.break`, `.paused`, `.idle` | nothing (`POMODORO_WORK`/`POMODORO_BREAK` change the lengths, in seconds) |

```jsonc
"custom/weather": {
  "exec": "~/.config/noren/scripts/weather.sh Paris", "return-type": "json",
  "interval": 900, "on-click": "open https://wttr.in/Paris"
},
"custom/vpn": {
  "exec": "~/.config/noren/scripts/vpn.sh", "return-type": "json", "interval": 5,
  "format": "{icon} {}", "format-icons": {"connected": "󰖂", "disconnected": "󰖂"},
  "on-click": "~/.config/noren/scripts/vpn.sh toggle"
},
"custom/containers": {
  "exec": "~/.config/noren/scripts/containers.sh", "return-type": "json", "interval": 10,
  "format": "󰡨 {}"
},
"custom/git": {
  "exec": "~/.config/noren/scripts/git.sh ~/Documents/noren", "return-type": "json",
  "interval": 10, "format": "󰘬 {}"
},
"custom/pomodoro": {
  "exec": "~/.config/noren/scripts/pomodoro.sh", "return-type": "json", "interval": 1,
  "format": "{icon} {}",
  "format-icons": {"work": "󰔟", "break": "󰅶", "paused": "󰏤", "idle": "󰔛"},
  "on-click": "~/.config/noren/scripts/pomodoro.sh toggle",
  "on-click-right": "~/.config/noren/scripts/pomodoro.sh reset"
}
```

A custom module re-runs its script after a click (waybar's `exec-on-event`), so toggles show
at once. Scripts that should update the moment something happens elsewhere can call
`noren msg update custom/vpn` (or `noren msg signal N` with `"signal": N`).

## macOS

![Focus, Homebrew and Time Machine modules](recipes/macos.png)

| Script | Shows | Classes | Needs |
|---|---|---|---|
| `focus.sh` | the active Focus (Do Not Disturb, Work, Sleep…); hidden when none | `.do-not-disturb`, `.work`, `.sleep`, `.personal`, … | **Full Disk Access** for Noren.app: macOS keeps Focus state in `~/Library/DoNotDisturb` |
| `brew-outdated.sh` | how many Homebrew packages are outdated, the list in the tooltip; hidden at 0 | `.outdated` | Homebrew (reads the local index, never updates it) |
| `timemachine.sh` | backup progress while running, else the last backup's age | `.running`, `.ok`, `.stale` (`STALE_DAYS`, default 7) | a Time Machine destination |

```jsonc
"custom/focus": {
  "exec": "~/.config/noren/scripts/focus.sh", "return-type": "json", "interval": 5,
  "format": "󰂛 {}",
  "on-click": "open x-apple.systempreferences:com.apple.Focus-Settings.extension"
},
"custom/brew": {
  "exec": "~/.config/noren/scripts/brew-outdated.sh", "return-type": "json",
  "interval": 3600, "format": "󰏗 {}"
},
"custom/timemachine": {
  "exec": "~/.config/noren/scripts/timemachine.sh", "return-type": "json", "interval": 30,
  "format": "{icon} {}", "format-icons": {"running": "󰁪", "ok": "󰁯", "stale": "󰁰"}
}
```

Built-in alternatives worth knowing: `idle_inhibitor` keeps the Mac awake (the power
assertion `caffeinate` makes), `power-profiles-daemon` shows whether Low Power Mode is on, and
`privacy` shows which apps use the microphone, play audio or have a camera on.

## makiwm

![makiwm overview and floating indicators](recipes/makiwm.png)

noren talks to makiwm over its niri-compatible socket, so waybar's `niri/*` modules work as they
do on niri ([window-managers.md](window-managers.md)). Two scripts add what those don't cover:

| Script | Shows | Classes |
|---|---|---|
| `makiwm-overview.sh` | an overview button, lit while it's open; click toggles it | `.open`, `.closed` |
| `makiwm-floating.sh` | whether the focused window floats or tiles; click switches it | `.floating`, `.tiled` |

```jsonc
"custom/overview": {
  "exec": "~/.config/noren/scripts/makiwm-overview.sh", "return-type": "json", "interval": 1,
  "format": "{icon}", "format-icons": {"open": "󰕰", "closed": "󰕮"},
  "on-click": "makiwm msg action toggle-overview"
},
"custom/floating": {
  "exec": "~/.config/noren/scripts/makiwm-floating.sh", "return-type": "json", "interval": 1,
  "format": "{icon} {}", "format-icons": {"floating": "󰉧", "tiled": "󰕴"},
  "on-click": "makiwm msg action toggle-window-floating"
}
```

Config-only recipes:

```jsonc
// Workspaces as dots, the focused one filled; named workspaces keep their name.
"niri/workspaces": {
  "format": "{icon}",
  "format-icons": {"focused": "●", "active": "◉", "default": "○", "web": "󰖟", "code": ""}
},
// Window titles without the app suffix, and the app's icon.
"niri/window": {
  "format": "{title}", "icon": true, "icon-size": 16, "max-length": 60,
  "rewrite": {"(.*) — Mozilla Firefox": "$1", "(.*) - Visual Studio Code": "$1"}
},
// The keyboard layout makiwm has active.
"niri/language": {"format": "{short}"},
// One bar per display, by makiwm's output names (`makiwm msg outputs`).
"output": ["eDP-1"]
```

And from makiwm's `config.kdl`, keys for the bar (the cask links `noren` into Homebrew's `bin`):

```kdl
binds {
    Mod+B { spawn "/opt/homebrew/bin/noren" "msg" "toggle"; }
    Mod+Shift+B { spawn "/opt/homebrew/bin/noren" "msg" "reload"; }
}
```

## Screenshots

The images here are real bars drawn offscreen: a demo config with these modules, sample output
pushed in with `noren msg set custom/<name> '<json>'`, then `noren msg screenshot <png>`. The
same works for sharing your own bar.
