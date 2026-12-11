# FAQ and troubleshooting

## Does it need a window manager?

No. Without one, `niri/workspaces` shows macOS Spaces and `niri/window` the frontmost app's
window. With makiwm, AeroSpace or yabai it follows their workspaces; see
[Window managers](window-managers.md).

## My waybar modules say "isn't available on macOS"

`sway/*`, `hyprland/*`, `river/*` and other compositor modules talk to Linux compositors.
Use `niri/workspaces`, `niri/window` and `niri/language` instead; `noren migrate` rewrites them
for you ([Coming from waybar](migrating.md)). The [module list](modules/README.md) says what
replaces each one.

## The tray is empty, or shows a ⚠︎

The tray reads other apps' menu-bar extras through Accessibility. Click the ⚠︎ (or run
`noren permissions open accessibility`), allow Noren, and the tray fills within two seconds.
Icons need Screen Recording; without it the tray shows the apps' names.

## The Wi-Fi name shows "Wi-Fi"

macOS treats the network name as location data. Allow Location for Noren
(`noren permissions open location`), or name your networks by gateway with `essid-map`, which
needs no permission.

## The bar sits under the menu bar

That's `menubar: auto` with a menu bar that doesn't hide. Turn on "Automatically hide and show
the menu bar" in System Settings → Control Center, or set `"menubar": "replace"`.

## Icons show as boxes

Your style asks for a font that isn't installed, usually a Nerd Font:
`brew install --cask font-jetbrains-mono-nerd-font`.

## Permissions reset after every update

macOS remembers them by signature. Make the local signing certificate once
([Getting started](getting-started.md#keep-your-permissions-across-updates)).

## How much does it cost to run?

Under 1% CPU and 20–30 MB with a full config; it sleeps while the screen is locked or off.
`noren msg list` shows how often each module updates; `scripts/perf.sh` measures a running bar
([Performance](performance.md)).

## Something's wrong: where do I look?

```sh
noren doctor                                  # config, fonts, permissions, displays, last crash
tail -f ~/Library/Logs/noren/noren.log        # the log (NOREN_LOG=debug for more)
ls ~/Library/Logs/noren/crash-*.txt           # crash reports
noren msg state                               # what the running bar thinks
```

Open an issue with `noren doctor`'s output and the crash report if there is one.

## How is it different from SketchyBar or Übersicht?

Those have their own configuration languages. noren's purpose is waybar compatibility: the
same config, CSS and scripts on Linux and macOS. It's a native AppKit app, not a web view.
