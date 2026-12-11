# Power menu

waybar's `menu` options work in noren: `menu` names the click that opens it, `menu-file` is a
GtkBuilder XML file, and `menu-actions` maps item ids to commands. noren shows it at the
pointer: as a native macOS menu, or, when your style has `menu`/`menuitem` rules, drawn with
them like GTK's (↑ ↓ to move, → and ← for submenus, Return to pick, Esc or a click elsewhere to
close). `noren msg menu custom/power` opens it from a keybinding.

```css
menu { background-color: #1e1e2e; border-radius: 10px; padding: 4px; }
menuitem { border-radius: 6px; padding: 4px 10px; }
menuitem:hover { background-color: #cba6f7; color: #1e1e2e; }
menu > separator { background-color: #45475a; margin: 4px 6px; }
```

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
