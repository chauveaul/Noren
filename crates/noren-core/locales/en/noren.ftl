# noren's own user-facing text (NORE-486), in Fluent syntax. Config keys, module names, CSS
# names, CLI help and log messages stay in English: they're waybar's or meant for bug reports.

## Permissions (docs/permissions.md)

perm-accessibility = Accessibility
perm-screen-recording = Screen Recording
perm-system-audio = System Audio Recording
perm-location = Location
perm-bluetooth = Bluetooth

pane-accessibility = Privacy & Security → Accessibility
pane-screen-recording = Privacy & Security → Screen & System Audio Recording
pane-location = Privacy & Security → Location Services
pane-bluetooth = Privacy & Security → Bluetooth

permission-hint = noren needs { $permission } for this: System Settings → { $pane } (`noren permissions open { $name }`)

why-tray-list = list and click menu-bar extras
why-tray-icons = draw their icons (names without it)
why-window-title = the focused window's title (the app name without it)
why-wifi = the Wi-Fi name (`essid-fallback`, or `essid-map`, without it)
why-bluetooth = controller state and devices
why-upower = Bluetooth peripherals' batteries (Magic devices show without it)
why-cava = the spectrum of what's playing

state-granted = granted
state-denied = denied
state-not-asked = not asked yet (macOS asks when a module first needs it)
state-needs-bundle = only Noren.app can have it (run the app, or scripts/bundle.sh)
state-unknown = can't be checked; macOS asks when the module starts

report-line = { $permission }: { $state }
report-unused = { $permission }: { $state } (no configured module uses it)
report-fix = fix: System Settings → { $pane } (`noren permissions open { $name }`)

## Tray

tray-no-permission = Tray: { $hint }. Click to open it.
tray-chooser = Choose which menu-bar items show here

## Bar

bar-accessibility-label = noren bar { $id }
