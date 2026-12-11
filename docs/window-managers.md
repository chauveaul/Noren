# Window managers

noren's workspace and window modules render every backend the same way as `niri/workspaces` and
`niri/window` (same options, formats, icons, CSS ids and classes), so a config moves between them
by changing the module name. `workspaces` and `window` pick whichever runs: makiwm, then
AeroSpace, then yabai, then plain macOS Spaces.

| Backend | Modules | Source | Updates |
|---|---|---|---|
| makiwm | `niri/workspaces`, `niri/window`, `niri/language` | niri IPC (`$MAKIWM_SOCKET`) | event stream |
| AeroSpace | `aerospace/workspaces`, `aerospace/window`, `aerospace/mode` | `aerospace list-*` | polled each second |
| yabai | `yabai/workspaces`, `yabai/window` | `yabai -m query` | polled each second, or at once with `noren yabai-signals` |
| macOS Spaces | `macos/spaces`, `macos/window` | SkyLight's Space list, Accessibility for titles | polled twice a second |

## makiwm

```jsonc
"modules-left": ["niri/workspaces", "niri/window"],
"niri/workspaces": { "format": "{icon} {windows}", "format-icons": { "active": "●", "default": "○" } }
```

Windows stay clear of the bar on their own with makiwm 0.4.12 or newer: each bar with
`"exclusive": true` (the default) reserves the strip from the screen edge to its far side
(margins and, for `menubar: below`, the menu bar included), as a layer-shell exclusive zone does on
Wayland. makiwm's `gaps` and `layout { struts { } }` still apply inside what's left, so
`struts { top -8 }` pulls windows 8pt closer to a top bar. Bars in `hide`, `invisible` or
`overlay` mode, autohiding bars and bars hidden with `noren msg toggle` reserve nothing. A bar
hidden over a fullscreen app keeps its space, so other workspaces don't re-tile. The space comes
back when noren quits or crashes, and noren sends it again when makiwm restarts. Older makiwm
versions ignore it: reserve the space with `layout { struts { top 46 } }` instead.

## AeroSpace

```jsonc
"modules-left": ["aerospace/workspaces", "aerospace/mode", "aerospace/window"],
"aerospace/workspaces": { "format": "{name}" },
"aerospace/mode": { "format": "mode: {}" }
```

Workspaces keep their AeroSpace names (`{name}`, `{value}`); each bar shows its own monitor's.
For instant updates, have AeroSpace tell noren in `~/.aerospace.toml`:

```toml
exec-on-workspace-change = ["/bin/bash", "-c", "noren msg update aerospace/workspaces"]
```

To keep windows clear of the bar, reserve its height: `gaps.outer.top = 46`.

## yabai

```jsonc
"modules-left": ["yabai/workspaces", "yabai/window"],
"yabai/workspaces": { "format": "{icon}", "format-icons": { "focused": "●", "default": "○" } }
```

Space labels (`yabai -m space 2 --label web`) become `{name}`. `noren yabai-signals` adds yabai
signals that refresh the modules on every space, window and display change; it prints the lines
to add to `~/.yabairc` so they survive a yabai restart (`--remove` drops them). Clicking a space
focuses it with `yabai -m space --focus`, which needs yabai's scripting addition. Reserve the bar's
space with `yabai -m config external_bar all:46:0`.

## Plain macOS (no window manager)

```jsonc
"modules-left": ["macos/spaces", "macos/window"],
"macos/spaces": { "format": "{icon}", "format-icons": { "active": "●", "default": "○" } }
```

Every display's desktops are listed (fullscreen apps show as `⛶`). Clicking desktop N presses
Control-N and scrolling presses Control-←/→, so turn on "Switch to Desktop N" and "Move
left/right a space" in System Settings → Keyboard → Keyboard Shortcuts → Mission Control.
`macos/window` shows the frontmost app's focused window title (needs Accessibility; without it,
the app's name). There's no window list, so `{windows}` stays empty.
