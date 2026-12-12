#!/usr/bin/env python3
"""Generate docs/parity.md and docs/parity/inventory.json from waybar's man pages (NORE-19).

Usage:
    git clone --depth 1 --branch 0.16.0 https://github.com/Alexays/Waybar.git /tmp/Waybar
    python3 scripts/waybar-inventory.py /tmp/Waybar

The inventory (NORE-20..23) is parsed from the man pages; the classification (NORE-24) is the
hand-maintained data below. Re-run after editing either; CI does not run this (it needs the
waybar checkout), so commit the generated files.
"""
import json
import re
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
import waybar_scd  # noqa: E402

SAME, SUB, EXT, NO = "✅", "🔁", "➕", "❌"
WAYBAR_VERSION = "0.16.0"

# ---------------------------------------------------------------------------------------------
# Module-level verdicts: status, macOS backend / reason, alternative (for ❌).
# ---------------------------------------------------------------------------------------------
WM_ALT = "use `niri/*` (makiwm), or noren's `aerospace/*` / `yabai/*` modules"
MODULES = {
    "backlight": (SUB, "DisplayServices: the built-in panel and Apple displays it drives; DDC/CI (IOAVService, Apple Silicon) for other external monitors", ""),
    "backlight-slider": (SUB, "same backend as `backlight`, drawn as a native slider", ""),
    "battery": (SUB, "IOPowerSources + AppleSmartBattery (IOKit); `{cycles}`/`{health}` available on macOS too", ""),
    "bluetooth": (SUB, "IOBluetooth, only inside Noren.app (the Bluetooth permission; a bare binary shows `no-controller`); peripheral batteries from IOBluetooth and the IORegistry; polled every `interval` (5 s); no `disabled` (rfkill) state and no discoverable/discovering/pairable classes", ""),
    "cava": (SUB, "raw frontend only: a CoreAudio process tap (macOS 14.2+, inside Noren.app, System Audio Recording permission) + a built-in FFT with cava's smoothing; `method`/`source`/`sample_*`/`cava_config`/`raw_target` and the GLSL frontend don't apply; `input_delay` defaults to 0", ""),
    "cffi": (SUB, "noren's own C ABI (ADR-006, docs/plugins.md): plugins return custom-style JSON instead of GTK widgets; `module_path` and config entries as in waybar; waybar CFFI binaries can't load", ""),
    "clock": (SAME, "jiff + the system tzdb (`/usr/share/zoneinfo`); day/month names from the locale; refreshes on wake and time zone or clock changes", ""),
    "cpu-graph": (SAME, "same sampler as `cpu`; the graph is an SVG tinted with the CSS `color`; noren's `height` sets its size", ""),
    "cpu": (SUB, "host_processor_info (usage) + IOReport (frequency); see docs/spikes/sensors.md", ""),
    "custom-graph": (SAME, "script output (`percentage`, or the first line's number); drawn as a tinted SVG; noren's `height` sets its size", ""),
    "custom": (SAME, "exec / exec-if / return-type json unchanged; `signal` via `noren msg signal N`", ""),
    "disk": (SUB, "statfs(2); `path` works unchanged, Linux-only fields fall back", ""),
    "dwl-tags": (NO, "dwl is a Wayland compositor", WM_ALT),
    "dwl-window": (NO, "dwl is a Wayland compositor", WM_ALT),
    "ext-workspaces": (NO, "ext-workspace-v1 is a Wayland protocol", WM_ALT),
    "gamemode": (NO, "Feral GameMode is Linux-only; macOS Game Mode has no public API", "a `custom` module"),
    "gps": (SUB, "CoreLocation (needs Location Services)", ""),
    "hyprland-language": (NO, "Hyprland IPC", "`niri/language` (makiwm) or a `custom` module reading the input source"),
    "hyprland-submap": (NO, "Hyprland IPC", "`aerospace/mode`"),
    "hyprland-window": (NO, "Hyprland IPC", WM_ALT),
    "hyprland-windowcount": (NO, "Hyprland IPC", WM_ALT),
    "hyprland-workspaces": (NO, "Hyprland IPC", WM_ALT),
    "idle-inhibitor": (SUB, "a shared PreventUserIdleDisplaySleep power assertion; `timeout`/`wait-for-activity` (HID idle time)/`dynamic-timeouts`; scrolling keeps the status (waybar turns it off); no `signal` (SIGRTMIN)", ""),
    "image": (SAME, "same `path`/`exec` contract, `multiple` + `entries`; any noren image source (`sf:`, `app:`) works as a path; drawn as `box#image > image`", ""),
    "inhibitor": (SUB, "IOPM assertions stand in for logind inhibitors (idle, sleep); `shutdown`/`handle-*` have no equivalent", ""),
    "jack": (NO, "JACK is rarely used on macOS and its xrun/latency data has no CoreAudio equivalent", "`pulseaudio` (CoreAudio) module"),
    "keyboard-state": (SUB, "Caps Lock via CGEventSourceFlagsState; Mac keyboards have no Num/Scroll Lock", ""),
    "load": (SAME, "getloadavg(3)", ""),
    "mango-keymode": (NO, "MangoWC is a Wayland compositor", "`aerospace/mode`"),
    "mango-language": (NO, "MangoWC is a Wayland compositor", "`niri/language`"),
    "mango-layout": (NO, "MangoWC is a Wayland compositor", WM_ALT),
    "mango-window": (NO, "MangoWC is a Wayland compositor", WM_ALT),
    "mango-workspaces": (NO, "MangoWC is a Wayland compositor", WM_ALT),
    "memory": (SUB, "host_statistics64 + vm.swapusage", ""),
    "menu": (SUB, "`menu-file` GtkBuilder XML is parsed (menu/item/submenu subset); drawn with the style's `menu`/`menuitem` rules when it has some, else a native NSMenu", ""),
    "mpd": (SAME, "MPD's protocol over TCP or a Unix socket with `idle` push; `{elapsedTime}`/`{totalTime}` are durations (`{elapsedTime:%M:%S}`)", ""),
    "mpris": (SUB, "macOS Now Playing (any app, browsers too) through noren's MediaRemote adapter in /usr/bin/perl; `\"backend\": \"applescript\"` polls Music/Spotify instead; `{player}` is the app name lower-cased", ""),
    "network": (SUB, "SystemConfiguration + CoreWLAN + getifaddrs; `{essid}` needs Location (sensors.md)", ""),
    "niri-language": (SUB, "the layout is macOS's current input source (makiwm mirrors it; its layout report is the fallback); `{short}`/`{variant}` map Apple layout ids to xkb names, unknown ones to their language", ""),
    "niri-window": (SAME, "makiwm speaks niri's IPC", ""),
    "niri-workspaces": (SAME, "makiwm speaks niri's IPC", ""),
    "power-profiles-daemon": (SUB, "Low Power Mode → `power-saver`, else `balanced`; switching needs admin (`pmset`), so clicks only run `on-click`; `{platform_driver}`/`{driver}` = thermal state (➕ `{thermal_state}`)", ""),
    "privacy": (SUB, "audio-in/audio-out from CoreAudio's process list (macOS 14.2+), screenshare = a camera in use (CoreMediaIO); screen capture and location have no public in-use signal; text tooltip; SF Symbol icons", ""),
    "pulseaudio-slider": (SUB, "CoreAudio default output volume", ""),
    "pulseaudio": (SUB, "CoreAudio (default devices, volume, mute, ports); module name kept for config compatibility", ""),
    "river-layout": (NO, "river is a Wayland compositor", WM_ALT),
    "river-mode": (NO, "river is a Wayland compositor", "`aerospace/mode`"),
    "river-tags": (NO, "river is a Wayland compositor", WM_ALT),
    "river-window": (NO, "river is a Wayland compositor", WM_ALT),
    "sndio": (NO, "sndio is an OpenBSD audio API", "`pulseaudio` (CoreAudio)"),
    "states": (SAME, "shared `states` mechanism (documentation page)", ""),
    "styles": (SAME, "stylesheet lookup incl. `style-light.css` / `style-dark.css` (system appearance)", ""),
    "sway-language": (NO, "sway IPC", "`niri/language`"),
    "sway-mode": (NO, "sway IPC", "`aerospace/mode`"),
    "sway-scratchpad": (NO, "sway IPC", "minimized windows via `aerospace/*`"),
    "sway-window": (NO, "sway IPC", WM_ALT),
    "sway-workspaces": (NO, "sway IPC", WM_ALT),
    "systemd-failed-units": (SUB, "launchd: stopped jobs whose last exit status is positive (`launchctl list`); the system domain needs root, so `{system_state}` is `unknown`", ""),
    "temperature": (SUB, "IOHIDEventSystemClient sensors (Apple Silicon), SMC (Intel); see sensors.md", ""),
    "tray": (SUB, "other apps' menu bar extras via Accessibility + ScreenCaptureKit; see docs/spikes/tray.md", ""),
    "umbriel-layout": (NO, "umbriel is a Wayland compositor", WM_ALT),
    "umbriel-window": (NO, "umbriel is a Wayland compositor", WM_ALT),
    "umbriel-workspaces": (NO, "umbriel is a Wayland compositor", WM_ALT),
    "upower": (SUB, "IOPowerSources (the Mac's battery) + Bluetooth peripheral batteries; SF Symbol battery icon; the tooltip is text (`{model}` then `tooltip-format`, default `{percentage}`)", ""),
    "user": (SUB, "getpwuid + kern.boottime; `avatar` (default ~/.face) as in waybar; `open-on-click` opens Finder", ""),
    "wayfire-window": (NO, "Wayfire IPC", WM_ALT),
    "wayfire-workspaces": (NO, "Wayfire IPC", WM_ALT),
    "wireplumber": (SUB, "CoreAudio (same backend as `pulseaudio`)", ""),
    "wlr-taskbar": (SUB, "makiwm's windows (when connected) or the Dock's regular apps; actions activate/minimize (hide app)/minimize-raise/close/fullscreen/maximize (the last two makiwm only); no squash-list, icon-theme, homogeneous, bar-css-states or drag reordering", ""),
    "wwan": (NO, "Macs have no cellular modem; ModemManager doesn't exist", "`network` (iPhone tethering shows as a network interface)"),
}

# Man page name → name used in config files (src/factory.cpp). Pages that document shared
# mechanisms rather than a module map to None.
WM_PREFIXES = ("sway", "hyprland", "niri", "river", "dwl", "mango", "umbriel", "wayfire", "wlr", "ext")
CONFIG_NAMES = {
    "idle-inhibitor": "idle_inhibitor", "cpu-graph": "cpu_graph", "backlight-slider": "backlight/slider",
    "pulseaudio-slider": "pulseaudio/slider", "custom": "custom/<name>", "custom-graph": "custom-graph/<name>",
    "cffi": "cffi/<name>", "menu": None, "states": None, "styles": None,
}
# Modules in src/factory.cpp without their own man page.
EXTRA_MODULES = {
    "cpu_frequency": (SUB, "IOReport (sensors.md); documented in waybar-cpu(5)", ""),
    "cpu_usage": (SUB, "host_processor_info; documented in waybar-cpu(5)", ""),
    "group/<name>": (SAME, "groups and drawers, waybar(5)", ""),
}


def config_name(page):
    if page in CONFIG_NAMES:
        return CONFIG_NAMES[page]
    head, _, tail = page.partition("-")
    if head in WM_PREFIXES and tail:
        return f"{head}/{tail}"
    return page


# Options shared by (nearly) every module: same behavior when the module exists on macOS.
GENERIC = re.compile(
    r"^(format.*|tooltip.*|on-click.*|on-scroll.*|on-update|interval|max-length|min-length|align|"
    r"justify|rotate|smooth-scrolling-threshold|states|menu|menu-file|menu-actions|expand|cursor|"
    r"hide-empty-text|escape|exec.*|return-type|restart-interval|signal|hide-on-.*|disable-scroll.*|"
    r"reverse-scrolling|reverse-mouse-scrolling|scroll-step|max-volume|ignored-sinks|weighted-average|"
    r"start-expanded|transition-.*|children-class|drawer|orientation|modules|actions|.*-icons?)$"
)

# Linux-specific identifiers that get a macOS meaning (module-specific overrides win).
LINUX_PATHS = re.compile(r"^(device|bat|adapter|hwmon-path.*|thermal-zone|input-filename|critical-threshold-.*|"
                         r"family|rfkill|interface|controller|format-device-preference|sink|source|node-type|"
                         r"socket-path|mpris.*|player.*|ignored-players|dynamic-.*|bus|path)$")

OPTION_OVERRIDES = {
    # (page, option): (status, note)
    ("custom", "signal"): (SUB, "macOS has no real-time signals: `noren msg signal N` replaces `pkill -RTMIN+N waybar`"),
    ("custom", "exec"): (SUB, "`sh -c` with the login shell's environment; `$WAYBAR_OUTPUT_NAME` per output"),
    ("network", "interface"): (SAME, "BSD names (`en0`, `utun3`); glob patterns kept"),
    ("network", "family"): (SAME, "ipv4/ipv6/ipv4_6 via getifaddrs"),
    ("network", "rfkill"): (NO, "no rfkill on macOS; Wi-Fi power state is reported instead"),
    ("battery", "bat"): (SUB, "IOPowerSources name (`InternalBattery-0`); usually unset"),
    ("battery", "adapter"): (SUB, "AC adapter from IOPSCopyExternalPowerAdapterDetails"),
    ("battery", "design-capacity"): (SAME, "AppleSmartBattery `DesignCapacity`"),
    ("temperature", "hwmon-path"): (SUB, "replaced by `sensor` (name or glob of IOHID sensors), see ➕ rows"),
    ("temperature", "hwmon-path-abs"): (SUB, "replaced by `sensor`"),
    ("temperature", "thermal-zone"): (SUB, "the Nth sensor in `noren sensors`' sorted list"),
    ("temperature", "input-filename"): (SUB, "replaced by `sensor`"),
    ("temperature", "hwmon-name"): (SUB, "replaced by `sensor`"),
    ("temperature", "hwmon-by-name"): (SUB, "replaced by `sensor`"),
    ("temperature", "warning-threshold"): (SAME, ""),
    ("temperature", "critical-threshold"): (SAME, "also the `{icon}` scale, as in waybar"),
    ("temperature", "disable-on-sleep"): (SUB, "not needed: sensors are read only on the interval"),
    ("backlight", "min-brightness"): (SAME, ""),
    ("backlight", "device"): (SUB, "`builtin` (or `eDP-1`) or a CoreGraphics display id; default: the built-in panel"),
    ("keyboard-state", "numlock"): (NO, "Mac keyboards have no Num Lock"),
    ("keyboard-state", "scrolllock"): (NO, "Mac keyboards have no Scroll Lock"),
    ("keyboard-state", "device-path"): (NO, "no evdev; Caps Lock state is system-wide"),
    ("keyboard-state", "binding-keys"): (NO, "evdev key codes"),
    ("mpris", "player"): (SUB, "matches the Now Playing app's bundle id or name"),
    ("mpris", "ignored-players"): (SUB, "bundle ids or names"),
    ("pulseaudio", "ignored-sinks"): (SAME, "CoreAudio device names"),
    ("disk", "path"): (SAME, "any mount point"),
    ("bluetooth", "controller-alias"): (SUB, "the Mac's Bluetooth name"),
    ("bluetooth", "controller"): (SUB, "macOS has one controller"),
    ("bluetooth", "format-disabled"): (NO, "no rfkill on macOS"),
    ("bluetooth", "tooltip-format-disabled"): (NO, "no rfkill on macOS"),
    ("upower", "native-path"): (SUB, "the power source name (`InternalBattery-0`) or a peripheral's Bluetooth address"),
    ("upower", "model"): (SUB, "a Bluetooth peripheral's name"),
    ("upower", "tooltip-spacing"): (NO, "the tooltip is text"),
    ("upower", "tooltip-padding"): (NO, "the tooltip is text"),
    ("clock", "locale"): (SAME, "BCP-47 or POSIX locale names"),
    ("tray", "icon-size"): (SAME, "icons are scaled from ScreenCaptureKit captures"),
    ("tray", "show-passive-items"): (SUB, "passive = hidden behind macOS's \"Show Hidden Menu Bar Items\" chevron (`.passive`, shown as a name: they aren't drawn)"),
    ("pulseaudio", "max-volume"): (SUB, "capped at 100: CoreAudio can't over-amplify"),
    ("pulseaudio", "scroll-step"): (SAME, "volume changes in-process (CoreAudio)"),
    ("pulseaudio", "reverse-scrolling"): (SAME, "also `reverse-mouse-scrolling`, for every module"),
    ("pulseaudio", "format-bluetooth"): (SAME, "Bluetooth / Bluetooth LE transport"),
    ("tray", "reverse-direction"): (SAME, ""),
    ("tray", "spacing"): (SAME, ""),
}

REPLACEMENT_OVERRIDES = {
    ("pulseaudio", "{icon}"): (SUB, "port types from the CoreAudio data source and transport: headphone (jack, Bluetooth headphones), headset, speaker (built-in), hdmi (HDMI/DisplayPort), car, portable"),
    ("network", "{essid}"): (SUB, "needs Location authorization; `essid-fallback` / `essid-map` otherwise"),
    ("network", "{frequency}"): (SAME, "CWChannel band and number"),
    ("network", "{signaldBm}"): (SAME, "CoreWLAN RSSI"),
    ("battery", "{cycles}"): (SAME, "AppleSmartBattery `CycleCount` (waybar documents it as Linux-only)"),
    ("cpu", "{avg_frequency}"): (SUB, "IOReport residency-weighted (sensors.md)"),
    ("cpu", "{max_frequency}"): (SUB, "IOReport"),
    ("cpu", "{min_frequency}"): (SUB, "IOReport"),
    ("backlight", "{percent}"): (SAME, ""),
    ("backlight", "{percent_exp}"): (SAME, ""),
    ("backlight", "{icon}"): (SAME, ""),
    ("backlight", "{icon_exp}"): (SAME, ""),
    ("temperature", "{temperatureC}"): (SAME, ""),
    ("temperature", "{temperatureF}"): (SAME, ""),
    ("temperature", "{temperatureK}"): (SAME, ""),
    ("temperature", "{icon}"): (SAME, ""),
}

# ---------------------------------------------------------------------------------------------
# Bar options (waybar(5)), CLI, signals, runtime behaviours, CSS nodes, extensions.
# ---------------------------------------------------------------------------------------------
BAR_OPTIONS = {
    "layer": (SUB, "`top` → above windows (level 25, or 24 in menubar `overlay` mode); `bottom` → desktop level; `overlay` → screen-saver level"),
    "output": (SUB, "matched against NSScreen names (`Built-in Retina Display`) and `make model serial` from CGDisplay; sway port names like `HDMI-A-1` can't exist"),
    "output-dimensions": (SAME, ""),
    "position": (SAME, "top/bottom/left/right; vertical bars too"),
    "height": (SAME, "default: the menu bar strip height (`safeAreaInsets.top`) on notched screens"),
    "width": (SAME, ""),
    "modules-left": (SAME, ""), "modules-center": (SAME, ""), "modules-right": (SAME, ""),
    "margin": (SAME, "and margin-top/-bottom/-left/-right"),
    "no-center": (SAME, "deprecated in waybar; accepted"),
    "spacing": (SAME, ""),
    "name": (SAME, "added as a class on `window#waybar`"),
    "mode": (SUB, "`dock`, `overlay`, `invisible` as in waybar; `hide` shows the bar on top while ⌘ is held (polled, no Accessibility permission); also `noren msg set-mode`"),
    "start_hidden": (SAME, ""),
    "modifier-reset": (SUB, "`press` (default); `release` keeps the bar while the pointer is on it after ⌘ is released"),
    "exclusive": (SUB, "with makiwm ≥ 0.4.12, a dock-mode bar reserves its strip over IPC (`SetExclusiveZone`), like a layer-shell exclusive zone; yabai and AeroSpace need their own setting (docs/window-managers.md)"),
    "fixed-center": (SAME, ""),
    "passthrough": (SAME, "NSWindow.ignoresMouseEvents"),
    "ipc": (NO, "sway's bar IPC (`bar_id`): replaced by `noren msg show|hide|toggle|set-mode --bar <id>`"),
    "id": (SAME, "also the target of `noren msg … --bar`"),
    "include": (SAME, ""),
    "reload_style_on_change": (SAME, "watches config, includes, style and `@import`s (mtime polling, rename-safe); without it changes apply on `noren msg reload` / SIGUSR2"),
    "on-sigusr1": (SAME, "signals work on macOS; `noren msg` is the preferred interface"),
    "on-sigusr2": (SAME, ""),
    "blur": (SUB, "NSVisualEffectView behind the bar (docs/spikes/render.md); compositor blur rules don't exist"),
}
GROUP_OPTION_NAMES = {"orientation", "modules", "drawer", "transition-duration", "children-class", "always-visible-class",
                      "reveal-delay", "click-to-reveal", "start-expanded", "hide-leader-when-expanded",
                      "transition-left-to-right", "empty-if-drawer-empty", "reveal-by-default"}

CLI = [
    ("-c, --config <path>", SAME, ""),
    ("-s, --style <path>", SAME, ""),
    ("-l, --log-level <level>", SAME, "trace/debug/info/warning/error/critical/off accepted verbatim"),
    ("-b, --bar <id>", SAME, ""),
    ("-v, --version", SAME, "`-V` is also accepted"),
    ("-h, --help", SAME, ""),
    ("`noren msg …`", EXT, "socket IPC (docs/ipc.md): version, protocol, reload, toggle/show/hide, set-mode, signal N, update [module], set <module> <json>, action, list (with updates per minute), state, inspect, subscribe, debug on|off, screenshot <png>"),
    ("`noren validate [path] [--strict]`", EXT, "config (with includes) and style diagnostics; exit 1 on errors"),
    ("`noren print-default-config`, `print-default-style`, `print-schema`", EXT, "bundled defaults and the config's JSON Schema"),
    ("`noren doctor`", EXT, "what noren sees: files, socket, PATH for commands, login item, each permission the config's modules need, logs and the last crash report, displays"),
    ("`noren migrate [src] [-o file] [--dry-run|--diff]`", EXT, "converts a Linux waybar config: compositor modules → niri/*, Linux commands → macOS, the notch; keeps comments"),
    ("`noren check-update`", EXT, "asks GitHub for a newer release when you run it; noren never checks on its own"),
    ("`noren permissions [open <name>]`", EXT, "the permissions the config's modules need and their state; `open` jumps to the System Settings pane"),
    ("`noren completions <shell>`", EXT, "bash, zsh, fish, elvish, powershell"),
    ("`noren login-item enable|disable|status`", EXT, "LaunchAgent with crash restart"),
    ("`noren --list-modules`", EXT, "module types compiled into this build"),
]
SIGNALS = [
    ("SIGUSR1", SAME, "toggle visibility (or `on-sigusr1`); same as `noren msg toggle`"),
    ("SIGUSR2", SAME, "reload (or `on-sigusr2`); same as `noren msg reload`"),
    ("SIGINT, SIGTERM, SIGHUP", SAME, "clean quit: module scripts are killed with their process groups, the socket is removed"),
    ("SIGRTMIN+N", NO, "macOS has no real-time signals. Use `noren msg signal N`; `custom` modules keep their `signal` option"),
    ("SIGCHLD", SAME, "child reaping for `exec` scripts"),
]
RUNTIME = [
    ("Multiple bars (config is an array)", SAME, ""),
    ("Per-output bars and output hot-plug", SAME, "NSApplicationDidChangeScreenParametersNotification"),
    ("Reload (config + style) without restart", SAME, ""),
    ("`style-light.css` / `style-dark.css` by system appearance", SAME, "NSApp.effectiveAppearance KVO"),
    ("`@import` in style.css", SAME, ""),
    ("Hide mode (show while modifier held)", SUB, "⌘, polled ten times a second; no Accessibility permission"),
    ("Layer-shell exclusive zone", SUB, "makiwm's `SetExclusiveZone`; see `exclusive`"),
    ("GTK tooltips", SUB, "a click-through panel with GTK's `tooltip > box > label` nodes; 500 ms hover delay (60 ms while browsing), live updates, multi-line"),
    ("Scroll events", SUB, "wheel notches are steps; trackpad deltas accumulate to `smooth-scrolling-threshold`, which defaults to 10 pt (waybar's 0 would fire on every trackpad event)"),
    ("Mouse buttons", SAME, "left/middle/right/back/forward, double and triple clicks, `-release` variants"),
    ("Commands (`on-click`, `exec`, …)", SUB, "`sh -c` with the login shell's environment (launchd's PATH lacks Homebrew), each in its own process group"),
    ("`$WAYBAR_OUTPUT_NAME` in scripts", SUB, "makiwm's output name when makiwm runs, else `eDP-1` / `DP-n`; `$NOREN_OUTPUT` is the display name"),
    ("CSS `transition` / `@keyframes`", SUB, "colors, opacity and box lengths interpolate; other properties switch halfway; Reduce Motion skips transitions"),
    ("`-gtk-icontheme(\"name\")`", SUB, "common freedesktop icon names map to SF Symbols"),
    ("Invalid config on reload", EXT, "the last good config stays and an error strip (`label#noren-error.error`) shows the message"),
    ("GTK menus (`menu-file`)", SUB, "the GtkBuilder XML subset, drawn by noren as GTK's nodes when the style styles menus (keyboard: ↑ ↓ → ← Return Esc), else a native NSMenu"),
    ("Cursor shapes (`cursor` option)", SUB, "NSCursor equivalents for the cursor-shape-v1 names; unknown names → arrow"),
    ("fmt format strings (`{name:>3}`, `{used:0.1f}`, `{:{w}}`)", SAME, "fmt/std::format fill, align, sign, `#`, `0`, width, precision and types; fmt's column widths and float output. Widths and precisions over 4096 are refused (shown as text, like an invalid format)"),
    ("chrono specs (`{:%H:%M}`, `{:L%A}`)", SAME, "chrono strftime; `L` uses the `locale` option; `%E`/`%O` modifiers are ignored; glibc `%-d` padding flags are accepted"),
    ("Invalid format string or missing argument", SUB, "waybar throws; noren shows the format string as text and logs once"),
    ("Pango markup in formats", SUB, "subset: span attributes (foreground, background, font_*, weight, style, size, rise, underline, strikethrough, alpha), b/i/u/s/tt/big/small/sub/sup"),
]
CSS_NODES = [
    ("window#waybar", SAME, "the bar's root node"),
    ("window#waybar.<output-name>", SUB, "NSScreen name slugged (spaces → `-`), e.g. `.Built-in-Retina-Display`"),
    ("window#waybar.<name>", SAME, "from the bar's `name`"),
    ("window#waybar.top / .bottom / .left / .right", SAME, "position class"),
    ("window#waybar.hidden", SAME, ""),
    ("window#waybar.empty", SAME, "no module visible"),
    ("window#waybar.<module>-<state>", SAME, "e.g. `.battery-critical`"),
    (".modules-left / .modules-center / .modules-right", SAME, ""),
    (".module", SAME, "on every module label"),
    ("#<module> / #<module>.<instance>", SAME, "`clock#utc` → `#clock.utc`"),
    (":hover", SAME, "tracking areas"),
    (":active", SAME, "while a button is held on a module"),
    ("scale, contents, trough, highlight, slider (`…/slider` modules)", SAME, "GTK's scale nodes; drag and scroll change the value"),
    ("revealer.drawer, .drawer-child", SAME, "drawer groups slide open over `transition-duration`"),
    ("label#noren-error.error", EXT, "the config error strip"),
    ("tooltip, tooltip label", SUB, "native tooltip panel honors these nodes"),
    ("menu, menuitem", SAME, "`window.popup > menu > menuitem > label (+ arrow.right)`, `menu > separator`, `menuitem:hover`; a style with such rules switches module menus from native to these"),
    ("#<group-name> (group/<name>)", SAME, ""),
    (".expanded, .empty (groups)", SAME, "`.drawer-leader` doesn't exist: with `hide-leader-when-expanded` the leader is hidden instead of wrapped"),
]
EXTENSIONS = [
    ("bar: `menubar`", "auto | overlay | replace | below: how the bar shares the top strip with the system menu bar; auto follows the menu bar auto-hide setting (notch.md)"),
    ("bar: `notch-center`", "hide | left | right: where `modules-center` goes on a split bar (default right)"),
    ("bar: `dock`", "avoid | ignore: keep bottom/side bars clear of a visible Dock (default avoid)"),
    ("CSS: `window#waybar.notched`, `.no-notch`", "whether the bar is split around a notch (css-nodes.md)"),
    ("bar: `notch`", "split | ignore: split modules around the camera housing"),
    ("bar: `notch-margin`", "pt kept free on each side of the notch for notch overlays such as VibeNotch (default 80)"),
    ("bar: `max-segment`", "cap on each split half's width"),
    ("bar: `notch-fallback-width`", "virtual notch width on notch-less screens (default 0)"),
    ("bar: `fullscreen`", "show | hide the bar over fullscreen apps"),
    ("network: `essid-fallback`, `essid-map`", "SSID without Location authorization (sensors.md)"),
    ("temperature: `sensor`, `aggregate`", "sensor name or glob, or a list (`noren sensors` lists them); `max` (default), `avg` or `min`. Default: the hottest `PMU tdie*` (CPU), Intel's SMC CPU keys"),
    ("image: `sf:` / `app:` sources", "SF Symbols and app icons as image paths"),
    ("mpris: `{artwork}`, `backend`", "the cover art's file path (for an `image` module); `applescript` polls Music and Spotify"),
    ("niri/language: click to switch", "without `on-click`, a click selects the next enabled input source, a right click the previous"),
    ("`noren brightness`", "prints or sets display brightness (`+5%`, `-5%`, `40%`, `--device`)"),
    ("`noren sensors`", "lists temperature sensors, their `thermal-zone` index and the default pick (`--json`)"),
    ("cpu: `{e_frequency}`, `{p_frequency}`", "per-cluster frequency on Apple Silicon"),
    ("tray: `show-system-items`, `icons`, `icon-interval`", "opt system extras back in; turn off screen capture (names instead); seconds between recaptures (default 10)"),
    ("tray: `ignore`, `order`", "hide extras (bundle id, key, title or description); put some first"),
    ("tray: `chooser`, `chooser-position`", "a \"⋯\" button (`.tray-chooser`, at the `end` or `start` of the tray) with a menu to show, hide or open every extra (picks saved in ~/Library/Application Support/noren/tray.json); short of room, icons drop out before whole modules"),
    ("pulseaudio/wireplumber: `.no-volume`", "devices without software volume (HDMI, some USB DACs)"),
    ("`noren audio …`", "volume [+5%|-5%|40%], mute [toggle|on|off], source volume/mute, list, set-default <device> [--input], menu [--input]: CoreAudio directly, bar or not"),
    ("workspaces: `workspace-taskbar.show-label`", "keep the workspace label next to the app icons"),
    ("`noren msg menu <module>`", "opens a module's `menu-file` menu at the pointer, for a keybinding"),
    ("workspaces: `workspace-taskbar.hide-duplicates`", "one icon per app, standing for its focused window, with every title in the tooltip (simple-bar's hideDuplicateAppsInSpaces)"),
    ("niri/window: `{row}`, `{max_row}`, `format-stacked`, `.stacked`", "the window's place in its column; a column of several windows uses `format-stacked` and adds `.stacked` (simple-bar's stack index)"),
    ("clock/controlcenter actions", "open Notification Center / Control Center (AXPress on system extras)"),
    ("module `aerospace/workspaces`, `aerospace/window`, `aerospace/mode`", "AeroSpace through its CLI, rendered like `niri/*` (docs/window-managers.md)"),
    ("module `yabai/workspaces`, `yabai/window`", "yabai's queries, rendered like `niri/*`; `noren yabai-signals` for instant updates"),
    ("module `macos/spaces`, `macos/window`", "native Spaces (SkyLight) and the focused window's title, rendered like `niri/*`; clicks press Control-N"),
    ("module `workspaces`, `window`", "whichever window manager runs: makiwm, AeroSpace, yabai, else Spaces"),
    ("CSS `backdrop-filter: blur(Npx)` / `-noren-backdrop-blur`, `-noren-material`", "NSVisualEffectView behind a box (render.md)"),
    ("CSS `-noren-corner-curve: continuous`", "squircle corners (`CALayer.cornerCurve`)"),
    ("CSS `-noren-cursor`", "pointer shape over a node (plain `cursor` stays ignored, as in GTK)"),
    ("CSS `#noren`", "alias of `#waybar`: `window#noren` matches the bar window"),
    ("CSS image sources `sf:<symbol>`, `app:<bundle id or path>`", "SF Symbols tinted with `color`, application icons; SVG files render at the display scale"),
    ("bar: `autohide`", "hidden until the pointer touches the bar's screen edge (150 ms to show, 600 ms to hide)"),
    ("transparent gaps", "with a transparent window and main box, clicks between modules go to the windows below"),
    ("CSS `@media (prefers-color-scheme: dark|light)`", "follows the system appearance live, alongside style-dark.css / style-light.css"),
    ("CSS `@media (prefers-reduced-motion | prefers-contrast | prefers-reduced-transparency)`", "follow Accessibility → Display (Reduce motion, Increase contrast, Reduce transparency) live"),
    ("VoiceOver", "each module, workspace button and tray item is an accessibility element (text, tooltip, frame; buttons press like a click)"),
    ("`NOREN_LANG`, system languages", "noren's own messages (permissions, tray hints) in English or French"),
    ("config and plugin file checks", "files other users can write are refused or warned about (docs/security.md)"),
    ("CSS class `.no-permission`", "on a module missing a macOS permission (tray without Accessibility shows a warning that opens System Settings; network without Location, with `.essid-unavailable`)"),
    ("CSS `@noren-display \"<glob>\" { … }`", "rules for one display, case-insensitive `*`/`?` match on its name (css-nodes.md)"),
]


def esc(s):
    """Table-safe: pipes escaped, one line, `<word>` outside code spans kept as text."""
    parts = (s or "").replace("|", "\\|").replace("\n", " ").strip().split("`")
    for i in range(0, len(parts), 2):
        parts[i] = parts[i].replace("<", "&lt;").replace(">", "&gt;")
    return "`".join(parts)


def classify_option(page, opt):
    key = (page, opt)
    if key in OPTION_OVERRIDES:
        return OPTION_OVERRIDES[key]
    status, backend, alt = MODULES[page]
    if status == NO:
        return NO, f"module unavailable ({backend})"
    if opt == "smooth-scrolling-threshold":
        return SUB, "default 10 pt for trackpads (waybar: 0)"
    if GENERIC.match(opt):
        return SAME, ""
    if LINUX_PATHS.match(opt):
        return SUB, "Linux identifier; macOS meaning per the module backend"
    return (SAME if status == SAME else SUB), ""



def norm_type(t):
    """The JSON types a man-page type string allows ([] = any)."""
    t = t.lower()
    out = []
    if "string" in t or "strirng" in t:
        out.append("string")
    if "bool" in t:
        out.append("boolean")
    if "float" in t or "double" in t:
        out.append("number")
    elif any(w in t for w in ("int", "uint", "interger")):
        out.append("integer")
    if "array" in t or "[]" in t or "list" in t:
        out.append("array")
    if "object" in t or "map[" in t:
        out.append("object")
    return out


def write_options(root, inventory):
    """crates/noren-config/data/options.json: the option table `noren validate` and the JSON
    Schema use (types, defaults, macOS status), without the man-page prose."""
    def opt(o):
        e = {"types": norm_type(o.get("type", ""))}
        if o.get("default"):
            e["default"] = o["default"]
        if o["status"] == NO:
            e["unsupported"] = o.get("note") or "not available on macOS"
        return e
    bar = {o["name"]: opt(o) for o in inventory["bar_options"]}
    modules = {}
    for key, m in inventory["modules"].items():
        name = m.get("config_name")
        if not name:
            continue
        entry = {"options": {o["name"]: opt(o) for o in m["options"] if " " not in o["name"]}}
        if m["status"] == NO:
            entry["unsupported"] = m.get("alternative") or m.get("backend") or "not available on macOS"
        modules[name] = entry
    out = {"waybar_version": inventory["waybar_version"], "bar": bar, "modules": modules}
    path = root / "crates" / "noren-config" / "data" / "options.json"
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(out, indent=None, separators=(",", ":"), ensure_ascii=False, sort_keys=True) + "\n")


def main(waybar_dir):
    waybar_dir = Path(waybar_dir)
    man = waybar_dir / "man"
    sha = subprocess.run(["git", "-C", str(waybar_dir), "rev-parse", "HEAD"], capture_output=True, text=True).stdout.strip()
    pages = {waybar_scd.parse_page(p)["page"]: waybar_scd.parse_page(p) for p in sorted(man.glob("*.scd*"))}

    bar = pages.pop("waybar")
    inventory = {"waybar_version": WAYBAR_VERSION, "waybar_commit": sha, "bar_options": [], "modules": {},
                 "cli": [], "signals": [], "runtime": [], "css_nodes": [], "extensions": []}
    counts = {SAME: 0, SUB: 0, EXT: 0, NO: 0}

    def count(s):
        counts[s] += 1

    out = []
    w = out.append
    w("# waybar parity matrix")
    w("")
    w(f"Generated by `scripts/waybar-inventory.py` from **waybar {WAYBAR_VERSION}** man pages "
      f"(commit `{sha[:12]}`). Edit the classification in the script, not this file.")
    w("")
    w("Legend: ✅ same behavior · 🔁 macOS substitute · ➕ noren extension · ❌ not possible (with reason and alternative)")
    w("")
    w("This matrix is the definition of done for 1.0: every ✅ and 🔁 row works, every ❌ row is documented.")
    w("")
    w("<!-- SUMMARY -->")
    w("")

    # Bar options
    w("## Bar options (waybar(5))")
    w("")
    w("| Option | Type | Default | Status | Notes |")
    w("|---|---|---|---|---|")
    for o in bar["options"]:
        n = o["name"]
        if n in BAR_OPTIONS:
            st, note = BAR_OPTIONS[n]
        elif n == "always-visible-class":
            st, note = NO, "not yet: children with this class don't leave the drawer"
        elif n in GROUP_OPTION_NAMES or n.startswith("expand-"):
            st, note = SAME, ("group/drawer option" if n in GROUP_OPTION_NAMES else "")
        else:
            st, note = SUB, "unclassified: review"
        count(st)
        inventory["bar_options"].append({**o, "status": st, "note": note})
        w(f"| `{esc(n)}` | {esc(o['type'])} | {esc(o['default'])} | {st} | {esc(note)} |")
    w("")

    for title, rows, key in (("Command line", CLI, "cli"), ("Signals", SIGNALS, "signals"),
                             ("Runtime behaviors", RUNTIME, "runtime"), ("Bar-level CSS nodes", CSS_NODES, "css_nodes")):
        w(f"## {title}")
        w("")
        w("| Item | Status | Notes |")
        w("|---|---|---|")
        for item, st, note in rows:
            count(st)
            inventory[key].append({"item": item, "status": st, "note": note})
            shown = item if item.startswith('`') else '`' + item + '`' if title == 'Bar-level CSS nodes' else esc(item)
            w(f"| {shown} | {st} | {esc(note)} |")
        w("")

    # Module overview
    w("## Modules")
    w("")
    w("Config name is what goes in `modules-left` etc.; the man page is `waybar-<page>(5)`.")
    w("")
    w("| Config name | Man page | Status | macOS backend / reason | Alternative | Options | CSS selectors |")
    w("|---|---|---|---|---|---|---|")
    for page in sorted(pages):
        p = pages[page]
        mod = page.removeprefix("waybar-")
        st, backend, alt = MODULES[mod]
        cn = config_name(mod)
        cn = f"`{cn}`" if cn else "(shared docs)"
        w(f"| {cn} | [{mod}](#{mod}) | {st} | {esc(backend)} | {esc(alt)} | {len(p['options'])} | {len(p['style'])} |")
    for name, (st, backend, alt) in EXTRA_MODULES.items():
        count(st)
        inventory["modules"][name] = {"status": st, "backend": backend, "alternative": alt, "options": [],
                                      "replacements": [], "style": [], "config_name": name}
        w(f"| `{name}` | — | {st} | {esc(backend)} | {esc(alt)} | — | — |")
    w("")
    w("Not modules any more: `wlr/workspaces` (removed upstream, use `ext/workspaces`). waybar logs")
    w("`Unknown module` for those and so does noren.")
    w("")

    # Per-module details
    for page in sorted(pages):
        p = pages[page]
        mod = page.removeprefix("waybar-")
        st, backend, alt = MODULES[mod]
        count(st)
        entry = {"status": st, "backend": backend, "alternative": alt, "options": [], "replacements": [], "style": [],
                 "config_name": config_name(mod)}
        w(f"### {mod}")
        w("")
        w(f"**{st}** {esc(backend)}" + (f". **Alternative:** {esc(alt)}" if alt else ""))
        w("")
        if p["options"]:
            w("| Option | Type | Default | Status | Notes |")
            w("|---|---|---|---|---|")
            seen = set()
            for o in p["options"]:
                if o["name"] in seen:
                    continue
                seen.add(o["name"])
                ost, note = classify_option(mod, o["name"])
                count(ost)
                entry["options"].append({**o, "status": ost, "note": note})
                w(f"| `{esc(o['name'])}` | {esc(o['type'])} | {esc(o['default'])[:40]} | {ost} | {esc(note)} |")
            w("")
        if p["replacements"]:
            w("Format replacements: " + ", ".join(
                f"`{esc(r['name'])}` {REPLACEMENT_OVERRIDES.get((mod, r['name']), (st if st != SAME else SAME, ''))[0]}"
                for r in p["replacements"]))
            for r in p["replacements"]:
                rst, rnote = REPLACEMENT_OVERRIDES.get((mod, r["name"]), (st, ""))
                count(rst)
                entry["replacements"].append({**r, "status": rst, "note": rnote})
            notes = [f"`{k[1]}`: {v[1]}" for k, v in REPLACEMENT_OVERRIDES.items() if k[0] == mod and v[1]]
            if notes:
                w("")
                w("Notes: " + "; ".join(notes))
            w("")
        if p["style"]:
            css_st = st if st != SUB else SAME  # selectors are emitted unchanged whenever the module exists
            w("CSS: " + ", ".join(f"`{esc(s)}`" for s in p["style"]) + f" ({css_st})")
            for s in p["style"]:
                count(css_st)
                entry["style"].append({"selector": s, "status": css_st})
            w("")
        inventory["modules"][mod] = entry

    w("## noren extensions")
    w("")
    w("| Extension | What it does |")
    w("|---|---|")
    for item, note in EXTENSIONS:
        count(EXT)
        inventory["extensions"].append({"item": item, "status": EXT, "note": note})
        w(f"| {esc(item)} | {esc(note)} |")
    w("")

    total = sum(counts.values())
    summary = (f"**{total} rows:** {counts[SAME]} ✅ · {counts[SUB]} 🔁 · {counts[EXT]} ➕ · {counts[NO]} ❌ "
               f"({len(pages)} module pages, {sum(len(p['options']) for p in pages.values())} module options, "
               f"{len(bar['options'])} bar options).")
    text = "\n".join(out).replace("<!-- SUMMARY -->", summary) + "\n"
    root = Path(__file__).resolve().parent.parent
    (root / "docs" / "parity").mkdir(parents=True, exist_ok=True)
    (root / "docs" / "parity.md").write_text(text)
    inventory["counts"] = counts
    (root / "docs" / "parity" / "inventory.json").write_text(json.dumps(inventory, indent=1, ensure_ascii=False) + "\n")
    write_options(root, inventory)
    unexplained = [k for k in ("cli", "signals", "runtime", "css_nodes") for r in inventory[k] if r["status"] == NO and not r["note"]]
    unexplained += [m for m, e in inventory["modules"].items() if e["status"] == NO and not (e["backend"] and e["alternative"])]
    unexplained += [f"{m}.{o['name']}" for m, e in inventory["modules"].items() for o in e["options"] if o["status"] == NO and not o["note"]]
    if unexplained:
        print("❌ rows without a reason/alternative:", unexplained)
        sys.exit(1)
    unclassified = [o["name"] for o in inventory["bar_options"] if "unclassified" in o["note"]]
    missing = [m.removeprefix("waybar-") for m in pages if m.removeprefix("waybar-") not in MODULES]
    print(summary)
    if unclassified or missing:
        print("UNCLASSIFIED bar options:", unclassified, "missing modules:", missing)
        sys.exit(1)


if __name__ == "__main__":
    main(sys.argv[1] if len(sys.argv) > 1 else "/tmp/Waybar")
