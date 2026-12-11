# Known limits

What noren can't do yet, or does differently on purpose, as of the end of M3 (2026-12-10).
Update this when a limit is lifted or found. Per-option waybar parity lives in `parity.md`;
this page is the short list of things you'd trip over while daily-driving the bar.

## Not built yet

| Limit | What you see | Lifted by |
|---|---|---|
| Group drawers ignore `always-visible-class`. | Children with that class stay inside the drawer. | Not scheduled. |
| No `.drawer-leader` node. | With `hide-leader-when-expanded`, the leader is hidden directly instead of sliding out of a revealer. Selectors on `.drawer-leader` match nothing. | Not scheduled. |
| Stage Manager hasn't been tried with the bar. | Turning it on rearranges every window, so it's a manual check; its strip is on the left edge, so no conflict is expected at the top. | M5 (NORE-98, manual). |
| The Wi-Fi name needs Location. | A bare `noren` binary can't ask, so `{essid}` shows `essid-fallback` with `.essid-unavailable` and `.no-permission`. `Noren.app` asks once, as long as Location Services is on. Grants survive rebuilds and updates when the app is signed with the local certificate (`scripts/signing-cert.sh`; the cask re-signs with it). | Developer ID signing makes the certificate step unnecessary (NORE-491, needs an Apple Developer account). |
| Releases aren't notarized. | Gatekeeper warns about the DMG; the Homebrew cask is unaffected. The pipeline is ready (`cargo xtask dist --notarize`, `.github/workflows/release.yml`) and runs once the Developer ID secrets exist. | NORE-491/492. |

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
- **niri/language (M4):** shows macOS's current input source, not makiwm's layout index:
  makiwm 0.4.11 reports its layouts once and sends no `KeyboardLayoutSwitched`, so its index
  goes stale. `{short}`/`{variant}` map Apple layout ids to xkb names (`Canadian` → `ca`/`eng`,
  `Dvorak` → `us`/`dvorak`); input methods and unmapped layouts use their language (`ja`).
  `{shortDescription}` is the source's first language.
- **temperature (M4):** sensors are picked by name (`sensor`, globs, `aggregate`) since macOS
  has no thermal zones; `thermal-zone: N` is the Nth name `noren sensors` lists. The default is
  the hottest CPU die (`PMU tdie*`), which runs warmer than the "CPU" figure of tools that
  average. The Intel SMC path is only exercised on Apple Silicon's SMC (which has `T…` keys
  too); no Intel Mac has run it.
- **backlight (M4):** DisplayServices drives the built-in panel (and Apple displays it
  supports); `device` is `builtin`/`eDP-1` or a display id, since macOS has no
  `intel_backlight`-style names. Other external monitors go over DDC/CI (NORE-323, Apple
  Silicon): read at most every 10 s, since DDC is slow and some monitors dislike polling, so a
  change from the monitor's own buttons shows within 10 s. It hasn't met a real monitor yet;
  monitors with DDC/CI turned off in their menu aren't listed. Keyboard backlights aren't
  covered. Brightness is polled
  every `interval` (no change notification exists), so a change from the keyboard shows within
  2 s.
- **bluetooth (M4):** IOBluetooth is behind the Bluetooth permission, and macOS kills a
  process that touches it without declaring it, so only `Noren.app` reads it; a bare `noren`
  shows `no-controller`. States are `no-controller`/`off`/`on`/`connected`: no `disabled`
  (rfkill) and no discoverable/discovering/pairable classes. Polled every 5 s, so a new
  connection shows within that. AirPods' levels use IOBluetooth's undocumented battery
  properties; Magic peripherals come from the IORegistry (no permission).
- **upower (M4):** the Mac's battery (macOS's power sources) plus Bluetooth peripherals that
  report a level. The icon is an SF Symbol battery; the tooltip is text (`{model}` and
  `tooltip-format`, which defaults to `{percentage}` since GTK's icon rows aren't drawn).
  `{native-path}` works here; waybar's own formatter can't parse the hyphen.
- **keyboard-state, idle_inhibitor, inhibitor, power-profiles-daemon, user, privacy,
  systemd-failed-units (M4):** Macs only have Caps Lock. The inhibitors are power assertions
  (`pmset -g assertions` shows them as noren's). power-profiles-daemon reads Low Power Mode
  only (`power-saver`/`balanced`) and can't switch it without an administrator. privacy can't
  see screen capture or location use; `screenshare` means a camera is on. systemd-failed-units
  counts the user's launchd jobs that exited with an error; the system domain needs root.
  niri/language switches layouts on click when it has no `on-click`.
- **mpris (M4):** reads macOS's Now Playing (what Control Center shows) through a small
  MediaRemote adapter loaded into `/usr/bin/perl`, since macOS 15.4 stopped answering other
  processes (ADR-008). Apple could close that; `"backend": "applescript"` then covers Music and
  Spotify only (Automation permission). The adapter is compiled at build time, which needs the
  Xcode command-line tools. A browser's position freezes while paused. `{artwork}` is a file
  path, for an `image` module.
- **wlr/taskbar (M4):** with makiwm running it lists makiwm's windows on the bar's display;
  otherwise one button per Dock app. "Minimize" hides the whole app (macOS has no per-window
  minimize a bar can drive), and fullscreen/maximize only work on makiwm windows. App launches
  and hiding show within a second.
- **image (M4):** `box#image > image` rather than waybar's bare `image#image`, so a selector
  written as `image#image` won't match; `#image` does.
- **Module menus (M4):** `menu` / `menu-file` / `menu-actions` open a menu at the pointer
  (submenus, separators, mnemonics). Without `menu`/`menuitem` rules in the style it's a native
  macOS menu, with VoiceOver and the system look. With them, noren draws GTK's nodes itself
  (NORE-252): hover, ↑ ↓ → ← Return Esc, a click elsewhere closes it; VoiceOver doesn't read
  that one yet, and the submenu arrow is a `›` glyph rather than GTK's icon. Example:
  `docs/examples/power_menu.md`.
- **AeroSpace, yabai, Spaces (M4):** see `docs/window-managers.md`. AeroSpace and yabai are
  polled each second (yabai at once with `noren yabai-signals`); neither was running on the
  development Mac, so both are tested against recorded JSON only. Spaces can't be switched by
  API: clicks press Control-N, which needs those shortcuts on. Their buttons keep niri's ids and
  classes (`#niri-workspace-N`, `.niri-workspace`) so styles carry over.
- **mpd (M4):** tested against a scripted server only (no MPD here). A left click toggles
  play/pause and a right click stops, as in waybar.
- **cava (M4):** captures system audio with a CoreAudio process tap, so it needs macOS 14.2+,
  `Noren.app`, and the System Audio Recording permission (asked on first use); a bare `noren`
  hides it. Only the raw (text) frontend; the analysis follows libcava's ideas (log bands,
  integral smoothing, autosens, monstercat/waves) without being a line-for-line port, so bar
  heights differ a little from cava's. Building it needs the Xcode command-line tools.
- **cffi (M4):** noren's own plugin ABI (docs/plugins.md); waybar's GTK-based CFFI binaries
  can't load. Plugins are trusted native code: a crash in one ends the bar.
- **System state (M5):** polling pauses while the screen is locked or asleep or another user
  is active, and everything re-reads on return. `@media (prefers-reduced-motion)`,
  `(prefers-contrast: more)` and `(prefers-reduced-transparency)` follow the Accessibility
  settings live. makiwm's IPC has no fullscreen flag, so `fullscreen: "hide"` keeps using
  window geometry, which catches makiwm's fullscreen too.
- **Permissions (M5):** System Audio Recording has no public status query, so `noren
  permissions` reports it as unknown until cava starts. The Accessibility warning in the tray
  stays until the next tray scan after it's granted (2 s).
- **`noren audio menu`:** a native menu at the pointer. It briefly makes the process an
  accessory app, so run it from a keybind or `on-click`, not over SSH.

## Lucas's config (`~/.config/noren`)

The port merges the NixOS waybar look with simple-bar's features. It lives in
chauveaul/dotfiles (`noren/`, linked to `~/.config/noren`), with the colors shared with waybar
through `palette/mono.css`; its README maps simple-bar's widgets to noren modules.

- Every module in it now has an implementation. The tray needs Accessibility and Screen
  Recording; `noren doctor` says which is missing.
- `caffeinate.sh toggle` refreshes the cup with `noren msg signal 8`, which needs `noren` on
  PATH (installed, not `cargo run`). Without it the cup updates at its 10 s interval. The same
  goes for swapping the pulseaudio `on-click-right` osascript for `noren audio mute toggle`.
- The Wi-Fi label reads "Wi-Fi" (`essid-fallback`) until Location Services is on and
  `Noren.app` (`scripts/bundle.sh --install`) is allowed to use it.
- The islands float 8px from the top and are 38px tall. makiwm keeps windows 8px below them:
  noren reserves the bar's 46pt (NORE-432) and `struts { top -8 }` in makiwm's config takes
  back 8 of its 16pt gap.
- The style asks for JetBrainsMono Nerd Font (installed with
  `brew install --cask font-jetbrains-mono-nerd-font`), falling back to Hack Nerd Font.
  `noren doctor` says when a font in the style is missing.
- CPU and memory are left out on purpose: neither the NixOS screenshot nor simple-bar showed
  them.

## Fixed after M2

- Rebuilding a node's decorations (any re-render of a box with a background or border) could
  abort with "mutation detected during enumeration": `CALayer.sublayers` returned the live
  array. Fixed in `noren-render` with a regression test.
