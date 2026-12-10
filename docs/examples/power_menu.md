# Power menu

waybar's `menu` options work in noren: `menu` names the click that opens it, `menu-file` is a
GtkBuilder XML file, and `menu-actions` maps item ids to commands. noren shows it as a native
macOS menu at the pointer (keyboard navigation included).

```jsonc
"custom/power": {
    "format": "⏻",
    "tooltip": false,
    "menu": "on-click",
    "menu-file": "~/.config/noren/power_menu.xml",
    "menu-actions": {
        "lock": "pmset displaysleepnow",
        "sleep": "pmset sleepnow",
        "logout": "osascript -e 'tell application \"System Events\" to log out'",
        "restart": "osascript -e 'tell application \"System Events\" to restart'",
        "shutdown": "osascript -e 'tell application \"System Events\" to shut down'"
    }
}
```

`power_menu.xml` is next to this file. The System Events commands ask for confirmation the way
the Apple menu does; `pmset displaysleepnow` locks when "Require password after screen saver
begins" is set to immediately.
