# Changelog

noren's releases, newest first. Generated with [git-cliff](https://git-cliff.org) from the commit
history: every entry lists the NORE keys of the work it contains.

## 1.0.0-rc.2 (2026-12-12)

### Dogfood fixes and the last waybar gaps

- Exclusive zones on makiwm: `exclusive` now reserves the bar's strip, so tiled windows stop
  under the bar (needs makiwm 0.4.12; older makiwm logs once and carries on). `noren migrate`
  keeps `exclusive`.
- Module menus (`menu`, `menu-file`, `menu-actions`) are drawn with the style's `menu` and
  `menuitem` rules when it has any, with submenus, the keyboard (arrows, Return, Esc) and
  click-away; `noren msg menu <module>` opens one.
- Brightness on external monitors over DDC/CI (Apple Silicon, IOAVService).
- niri/window: `{row}`, `{max_row}`, `format-stacked` and `.stacked`; workspace taskbars get
  `hide-duplicates`.
- `noren msg inspect --selectors` lists which of the style's selectors match nothing.
- `noren doctor` checks that the style's fonts are installed.
- GTK's button sizes (Adwaita `min-height: 24px`, padding) in the default style, with min sizes
  on the content box as in GTK; a visual diff against waybar's reference screenshots.
- Stage Manager checked: no overlap with the bar.
- Format strings refuse widths and precisions over 4096 (shown as text, like any invalid
  format) instead of trying to allocate them: `{:55555557555556}` aborted the bar. Found by the
  fuzzer, which now builds for the runner's arm64 target and runs every night again.

<sub>NORE-98 NORE-252 NORE-323 NORE-425 NORE-426 NORE-427 NORE-432 NORE-433 NORE-436 NORE-441 NORE-474 NORE-477 NORE-472 NORE-478 NORE-500 NORE-534</sub>

## 1.0.0-rc.1 (2026-12-11)

### M6 release candidate

- App bundle: packaging/Info.plist, app icon (Noren.icns + layered Noren.icon for macOS 26), `cargo xtask bundle|dist|notarize|dr` with a universal binary (build.rs adapters per arch), zip and DMG, Developer ID signing and notarization ready behind secrets, stable designated requirement verified
- Distribution: tag-triggered release workflow, tap bump (scripts/bump-cask.sh), git-cliff changelog with NORE-key commit checks, nix flake with a nix-darwin module, ADR-009 and `noren check-update`
- Docs site: mdBook over docs/ deployed to GitHub Pages; getting started, styling, FAQ, migration and themes pages; generated config reference, 70 module pages, CLI reference and man pages (`noren man`, noren(5))
- `noren migrate`: Linux waybar configs to macOS (compositor modules, commands, unavailable options, the notch), with --dry-run/--diff; corpus goes from 85% to 97% of module uses running
- Themes: default style follows light/dark and accessibility settings; noren-mono, native, minimal, Catppuccin, Gruvbox, Nord and Tokyo Night via `noren theme`; gallery; NOREN_APPEARANCE
- cpu_graph and custom-graph/<name> (line, bar, gauge), drawn as tinted SVGs
- Community: README with hero GIF, CONTRIBUTING architecture diagram, SECURITY, code of conduct, issue templates, Discussions; release checklist, triage process, roadmap, launch drafts, demo video
- 1.0.0-rc.1

<sub>NORE-487 NORE-495 NORE-502 NORE-511 NORE-517 NORE-523 NORE-528</sub>

## 0.0.3 (2026-12-10)

### M5 hardening and polish

- System state and energy: pause polling on lock, display sleep and user switch; stretch unaligned pollers in Low Power Mode; live @media (prefers-reduced-motion), (prefers-contrast: more) and (prefers-reduced-transparency)
- Permissions onboarding: permission registry, lazy prompts, .no-permission degraded state, `noren permissions [open <name>]`, expanded `noren doctor`, and docs/permissions.md
- Crash resilience and diagnostics: per-module panic isolation with backoff, crash reports, os_log + rotating file logs, `noren msg debug on|off`, `noren msg screenshot`, update rates in `noren msg list`, keep last good config on reload failure
- Security, accessibility and localization: include/plugin file-permission checks (noren_config::trust), hardened-runtime entitlements (packaging/noren.entitlements), VoiceOver accessibility elements, and Fluent localization (en, fr)
- Tests and CI: insta snapshots, offscreen golden-image harness, fake AeroSpace/yabai integration tests, release performance budget tests, config_parse fuzz target + nightly workflow, waybar corpus report, macOS 14/15/26 matrix, coverage/machete gates, Dependabot, pre-commit hook
- Example script library and docs/recipes.md with screenshots; 0.0.3

<sub>NORE-96 NORE-97 NORE-99 NORE-100 NORE-101 NORE-109 NORE-412 NORE-445 NORE-451 NORE-456 NORE-463 NORE-469 NORE-476 NORE-481</sub>

## 0.0.2 (2026-12-10)

### M4 full module parity

- niri/language (macOS input sources, click to switch), temperature (+ `noren sensors`), backlight and backlight/slider (+ `noren brightness`), bluetooth, upower
- keyboard-state, idle_inhibitor, inhibitor, power-profiles-daemon, user, privacy, systemd-failed-units (launchd)
- mpris over macOS Now Playing (MediaRemote adapter in /usr/bin/perl), mpd, cava (CoreAudio process tap + FFT)
- wlr/taskbar, image, module menus (GtkBuilder menu-file as native NSMenu)
- AeroSpace, yabai and native Spaces backends rendered by niri/workspaces and niri/window, auto-detecting `workspaces`/`window`, `noren yabai-signals`
- native plugins: cffi/<name> loader, noren-plugin crate (C header, Rust trait + export!), C and Rust examples
- noren-format: duration values, `-` in placeholder names; Noren.app declares Bluetooth and system audio capture; docs: window-managers.md, plugins.md, power menu example; 0.0.2

<sub>NORE-250 NORE-271 NORE-277 NORE-315 NORE-321 NORE-327 NORE-332 NORE-353 NORE-360 NORE-374 NORE-406</sub>

## 0.0.1 (2026-12-10)

### M3 daily-driver modules

- niri IPC client for makiwm, niri/workspaces and niri/window
- clock with calendar and timezones, battery, cpu/memory/load/disk, network (SSID via CoreLocation in Noren.app), pulseaudio/wireplumber and pulseaudio/slider on CoreAudio, and the `noren audio` CLI
- tray from menu-bar extras (AX + ScreenCaptureKit) with a "⋯" chooser to show, hide or open each item; icons drop out before whole modules when the notch segment is full
- `fullscreen: "hide"` hides a bar while a window fills its display
- scripts/bundle.sh builds Noren.app; scripts/signing-cert.sh makes a local signing certificate so permissions survive rebuilds
- docs/known-limits.md and the regenerated parity matrix

<sub>NORE-95 NORE-256 NORE-263 NORE-271 NORE-284 NORE-292 NORE-299 NORE-307 NORE-340 NORE-348 NORE-366 NORE-417 NORE-420 NORE-423 NORE-429 NORE-496</sub>


### M2 config, modules, IPC and interaction core

- noren-config: search paths with waybar fallback, recursive JSONC includes with globs and cycle detection, env/~ expansion, bundled default config/style, typed options, validation diagnostics with suggestions and macOS hints, JSON Schema generation.
- noren-format: fmt-compatible format string engine with chrono/localized specs, parse-once API, error policy, 260+ table tests, corpus test, format_parse fuzz target, and multi-line markup splitting.
- noren-modules: Module trait, coalescing host/supervisor with panic backoff, wall-clock aligned Ticker, ref-counted shared providers, ALabel parity (format resolution, format-alt, format-icons, states, tooltips, escape, on-update), login-shell PATH command execution, custom module (interval/once/continuous, JSON/plain, signals, process groups, 20-script corpus), makiwm/niri output name client, template module and docs/dev/modules.md.
- noren-core / noren-css / noren-macos / noren-render: bar visibility modes (dock/hide/invisible/overlay, start_hidden, modifier peek, edge-hover autohide with hysteresis, Reduce Motion fades), group drawers and scale sliders, CSS transitions and @keyframes, ImageIO + resvg SVG + SF Symbols + app icon loading, NSVisualEffectView backdrop blur/materials, multi-line text layout, floating-island click-through.
- noren-ipc / noren: Unix socket server (0600, peer-cred check, flock single-instance lock), protocol 2 (docs/ipc.md) and noren msg (toggle/show/hide/set-mode/reload/signal/update/set/action/list/state/ inspect/subscribe), SIGUSR1/SIGUSR2/SIGINT/SIGTERM/SIGHUP handling, styled live-updating tooltips, mouse clicks/scroll/actions/cursors, config/style hot reload with diffing and error strip, login-item LaunchAgent, and CLI subcommands (validate, doctor, print-schema, print-default-config/style, completions).
- Docs: docs/dev/modules.md, docs/ipc.md, ADR-003/004/005 amendments, and updated docs/parity.md.

<sub>NORE-62 NORE-72 NORE-87 NORE-102 NORE-172 NORE-179 NORE-183 NORE-192 NORE-200 NORE-207 NORE-212 NORE-220 NORE-227 NORE-236 NORE-244 NORE-380 NORE-388 NORE-393 NORE-401</sub>


### M1 bar shell and styling engine

- noren-css: GTK-CSS parser with error recovery and diagnostics, handwritten selector matcher, cascade and incremental restyle, waybar-compatible node tree, GTK color functions, theme colors, hot reload with keep-last-good. Corpus, robustness and insta snapshot tests; generated docs/css-properties.md.
- noren-config: lenient JSONC parser matching jsoncpp, corpus test.
- noren-core: bar model, display geometry and notch placement (menubar auto/overlay/replace/below, notch-margin, max-segment, notch-center, dock avoid), output matching, GTK box layout on taffy with notch split and overflow policy.
- noren-format: Pango markup parser, grapheme-aware ellipsizing.
- noren-macos: NSPanel/NSView subclasses, accessory app delegate, display enumeration, system colors, screen/appearance/menu bar observers, main-thread dispatch.
- noren-render: CoreText text measure and raster with font cascade and OpenType features; CALayer renderer with per-corner radii, rounded per-side and styled borders, multiple outer/inset shadows, gradients (incl. repeating), images, outline, debug overlay.
- noren: app wiring, hover state, config/style hot reload, debounced display rebuilds.
- fuzz targets for the CSS and markup parsers; tests/visual paint check; ADR-002 amendment, ADR-008 and parity updates.

<sub>NORE-57 NORE-65 NORE-73 NORE-79 NORE-116 NORE-124 NORE-132 NORE-140 NORE-150 NORE-156 NORE-165 NORE-175</sub>


### M0 foundations, spikes, ADRs and parity matrix

- Cargo workspace (9 crates), CI, cargo-deny, lints, logging, CLI and IPC skeleton
- Spikes: notch/menu bar, CALayer+CoreText rendering, tray, sensors, screen space
- ADR-001..008 and index (MIT, no GPL deps)
- waybar 0.16.0 parity matrix generated from the man pages, plus a 31-config corpus manifest

<sub>NORE-1 NORE-10 NORE-19</sub>


