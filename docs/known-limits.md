# Known limits

What noren can't do yet, or does differently on purpose, as of the end of M3 (2026-12-10).
Update this when a limit is lifted or found. Per-option waybar parity lives in `parity.md`;
this page is the short list of things you'd trip over while daily-driving the bar.

## Not built yet

| Limit | What you see | Lifted by |
|---|---|---|
| Module types outside M3 have no implementation yet: mpris, backlight, bluetooth, temperature, idle_inhibitor, the graphs, `aerospace/*`, `yabai/*`, … They're registered, so configs naming them validate. | The module shows its type name (`mpris`) as a placeholder label. | M4. |
| Group drawers ignore `always-visible-class`. | Children with that class stay inside the drawer. | Not scheduled. |
| No `.drawer-leader` node. | With `hide-leader-when-expanded`, the leader is hidden directly instead of sliding out of a revealer. Selectors on `.drawer-leader` match nothing. | Not scheduled. |
| Module menus (`menu`, `menu-file`, `menu-actions`). | Ignored. | M4 (NORE-250). |
| Spaces awareness, pause on lock or display sleep. | The bar keeps polling while the Mac is locked. `fullscreen: "hide"` does work: the bar leaves a display while a window fills it (checked twice a second). | M5 (NORE-94). |
| Permission onboarding (`.no-permission`, prompts in a signed app). | The tray prompts for Accessibility and Screen Recording from whatever process runs noren (the terminal while it's unbundled), and grants reset with every rebuild until noren is a signed `.app`. | M5 (NORE-109, ADR-007). |
| The Wi-Fi name needs Location. | A bare `noren` binary can't ask, so `{essid}` shows `essid-fallback` with `.essid-unavailable`. `scripts/bundle.sh` builds a `Noren.app` that asks once, as long as Location Services is on. Signed ad-hoc, its grants (Location, Accessibility, Screen Recording) reset whenever it's rebuilt; `scripts/signing-cert.sh` makes a local self-signed certificate that `bundle.sh` then signs with, which keeps them. `noren doctor` shows the state. | M5: a Developer ID signature keeps the grants across updates (ADR-007). |

## Different on macOS (by design)

- **Scroll:** trackpad deltas add up to `smooth-scrolling-threshold`, which defaults to 10 pt
  (waybar's 0 would fire on every trackpad event). Wheel notches are single steps.
  `reverse-scrolling` applies to trackpads and `reverse-mouse-scrolling` to wheels, as in GTK.
- **Hide mode:** the bar shows while ⌘ is held (polled ten times a second, so no Accessibility
  permission). Other modifiers can't be chosen.
- **Signals:** there are no `SIGRTMIN+N` signals. Use `noren msg signal N`; `custom` modules
  keep their `signal` option.
- **Reload:** file changes apply on save only with `reload_style_on_change: true` (the bundled
  default config sets it). Otherwise run `noren msg reload` or send SIGUSR2.
- **Commands** (`exec`, `on-click`, …) run with `sh -c` in the login shell's environment,
  because launchd's PATH lacks Homebrew. Each runs in its own process group.
- **Window title in the middle:** on a notched screen `modules-center` can't sit under the
  notch. It goes right of the notch (`notch-center`), so configs that rely on a centered title
  should move it to `modules-left`.
- **`$WAYBAR_OUTPUT_NAME`:** makiwm's output name when makiwm runs (the display's name, such as
  `Built-in Retina Display`), else `eDP-1` / `DP-n`. `$NOREN_OUTPUT` is always the display
  name.

### Modules (M3)

- **clock:** the calendar tooltip drops `<span class='today'>`-style CSS classes (GTK tooltips
  can't style them either; use `format.today` markup). Without a configured `locale` the first
  weekday comes from the locale's region (CLDR table), not from System Settings' "First day of
  week". Time zones come from the system tzdb, so a zone macOS doesn't ship is an error.
- **battery:** the status is derived from IOPowerSources: charging → `Charging`; charged, or
  100% on AC → `Full`; on AC and not charging (macOS's optimized charging holds at 80%) →
  `Plugged`; otherwise `Discharging`. `{power}` is voltage × instant amperage, so it's 0 W on
  AC when the battery isn't moving. Health is nominal / design capacity.
- **cpu:** `{*_frequency}` comes from IOReport residency, so the first sample after start is
  empty. Efficiency cores come first in `{usageN}`, as `host_processor_info` orders them.
- **memory:** "used" is what Activity Monitor calls Memory Used (app + wired + compressed).
- **network:** `{essid}` needs Location from `Noren.app` (see above). A VPN is any tunnel interface (`utun*`,
  `ipsec*`, `ppp*`) with an IPv4 or global IPv6 address, so Tailscale counts. Bandwidth is
  sampled every `interval`, at most twice per interval.
- **pulseaudio / wireplumber:** both run on CoreAudio and track the default output (or input
  with `target: source` / `node-type: Audio/Source`). `max-volume` is capped at 100 because
  CoreAudio can't over-amplify. Port icons (`headphone`, `speaker`, `hdmi`, …) are inferred
  from the data source and transport, and AirPods count as headphones. Devices without software
  volume (HDMI, some USB DACs) get `.no-volume` and ignore scrolling. `sink-mapping` isn't
  supported.
- **pulseaudio/slider:** `min`/`max` map the scale onto a volume range; `orientation`
  (`horizontal`/`vertical`) is the host's slider layout, shared with `backlight/slider`.
- **tray:** it mirrors macOS menu-bar extras (docs/spikes/tray.md). A click opens the app's
  menu at the item's real spot in the system menu bar, and macOS reveals the menu bar for it;
  the menu can't be moved under noren's icon. Items hidden behind macOS's "Show Hidden Menu Bar
  Items" chevron are `passive`: with `show-passive-items` they show as names, since they aren't
  drawn anywhere to capture. Each capture briefly lights macOS's purple screen-capture dot;
  `icon-interval` (default 10 s) spaces recaptures and `"icons": false` stops them. Apple's own
  items (Wi-Fi, Sound, Battery, Clock, Control Center) are skipped unless listed in
  `show-system-items`. The "⋯" chooser at the end of the tray shows, hides or opens any of
  them (saved in `~/Library/Application Support/noren/tray.json`). Items macOS hides behind
  its chevron are spotted by position (under the chevron, or piled on each other), and stay
  out of the bar unless `show-passive-items` or the chooser brings them in. Icons update within 2 s of an app launching and on every layout change;
  menu-bar animations in between aren't followed.
- **`noren audio menu`:** a native menu at the pointer. It briefly makes the process an
  accessory app, so run it from a keybind or `on-click`, not over SSH.

## Lucas's config (`~/.config/noren`)

The port merges the NixOS waybar look with simple-bar's features.

- Every module in it now has an implementation. The tray needs Accessibility and Screen
  Recording; `noren doctor` says which is missing.
- `caffeinate.sh toggle` refreshes the cup with `noren msg signal 8`, which needs `noren` on
  PATH (installed, not `cargo run`). Without it the cup updates at its 10 s interval. The same
  goes for swapping the pulseaudio `on-click-right` osascript for `noren audio mute toggle`.
- The Wi-Fi label reads "Wi-Fi" (`essid-fallback`) until Location Services is on and
  `Noren.app` (`scripts/bundle.sh --install`) is allowed to use it.
- The islands match simple-bar's floating bar: 5px from the top, 34px tall.
- The style asks for JetBrainsMono Nerd Font and falls back to Hack Nerd Font, which is what
  this Mac has. Install the original with `brew install --cask font-jetbrains-mono-nerd-font`.
- CPU and memory are left out on purpose: neither the NixOS screenshot nor simple-bar showed
  them.

## Fixed after M2

- Rebuilding a node's decorations (any re-render of a box with a background or border) could
  abort with "mutation detected during enumeration": `CALayer.sublayers` returned the live
  array. Fixed in `noren-render` with a regression test.
