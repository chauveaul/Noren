# Performance and energy (NORE-445, NORE-451)

noren runs all day next to everything else, so its budgets are about staying out of the way.

## Budgets

| What | Budget | Measured (M4 MacBook Pro, Lucas's 15-module config) |
|---|---|---|
| Idle CPU (bar up, nothing changing but the clock) | < 1 % | 0.4–0.8 % (release, tray capturing every 10 s: ~0.9 %) |
| Memory (RSS) | < 50 MB | 18 MB without the tray, ~31 MB with tray icons |
| Energy impact (`top -stats power`) | < 1.5 | 0.4–1.1 |
| Full restyle of a 45-node bar | < 500 µs | 120 µs |
| Layout of the same bar | < 500 µs | 70 µs |
| One relayout (restyle + layout + render) | < 8 ms (warned in the log above it) | well under 1 ms |
| Idle wakeups from noren's own timers | none while nothing moves | animation thread parked; visibility poller parked, or 2 Hz when the pointer is far from bars |

`scripts/perf.sh [pid]` measures a running bar; the restyle/layout budgets are a release-mode test
(`cargo test --release -p noren-core --test perf -- --ignored`), run by CI.

## How updates flow

1. Modules publish to the host's sink, which keeps only the latest output per module and wakes
   the main thread once per run-loop turn (coalescing, NORE-449).
2. Only bars whose labels actually changed relayout. Restyling touches dirty nodes only, text
   measurement is cached per string and font, and the renderer redraws a layer only when its
   decoration key changes (NORE-448). Layout itself runs whole: at 70 µs it isn't worth caching.
3. `noren msg list` shows each module's updates per minute; `noren msg debug on` outlines boxes.

## Polling audit (NORE-450)

| Module | How it learns about changes | Why |
|---|---|---|
| clock | Aligned ticker on the `interval` | Time is the event |
| battery, upower (Mac battery) | IOPowerSources notification + `interval` | Event-driven where macOS offers it |
| network | SCDynamicStore notifications; bandwidth sampled per `interval` | Byte counters have no events |
| pulseaudio, wireplumber, slider | CoreAudio property listeners | Event-driven |
| niri/* | makiwm's event stream | Event-driven |
| niri/language | Distributed input-source notifications | Event-driven |
| mpris | MediaRemote notifications through the adapter | Event-driven |
| mpd | `idle` push | Event-driven |
| tray | 2 s scan of menu-bar extras (AX), icons recaptured every `icon-interval` or on layout change | No notification for extras appearing or redrawing |
| cpu, memory, load, disk, temperature | `interval` | Counters, no events |
| backlight | `interval` (2 s) | DisplayServices has no change notification |
| bluetooth | 5 s poll | IOBluetooth's connect notifications need its run loop and the permission; a candidate for later |
| privacy | 1 s poll | CoreAudio's per-process "running" listeners are a candidate for later |
| macos/spaces, macos/window | 0.5 s poll | Window titles need AX observers per app; a candidate for later |
| aerospace/*, yabai/* | 1 s poll, instant with their callbacks (`noren msg update`) | Their CLIs don't push |
| keyboard-state | 1 s poll of the lock flags | Cheap; a flags-changed monitor would need Accessibility |
| power-profiles-daemon | 5 s poll | Low Power Mode notification is a candidate for later |
| idle_inhibitor | 10 s check of the timeout | Only while active |

## Energy (NORE-451)

- **Pausing:** while the screen is locked or asleep, or another user is active, tickers and
  pollers wait and the tray stops capturing; everything re-reads on return (NORE-99/453).
- **Timer coalescing:** tickers wake on coarse steps (a tenth of the interval, at least 250 ms)
  rather than spinning, the animation thread parks when nothing animates, and the visibility
  poller parks when nothing needs it (NORE-452).
- **Low Power Mode:** polled modules stretch their intervals ×2 (NORE-454).
- **App Nap:** noren doesn't opt out. Its bar windows are always on screen, which keeps macOS
  from napping it; while every bar is hidden (toggle, autohide, fullscreen) App Nap may stretch
  its timers, which is fine since nothing is shown (NORE-455). Energy impact as measured above.
