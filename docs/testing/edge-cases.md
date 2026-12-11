# Edge-case matrix (NORE-456)

What each system situation does to noren, what handles it, how it's tested, and the manual
checks that can't be automated. "Auto" means a test in `cargo test --workspace`. Manual results
are from a MacBook Pro 14" M4 on macOS 27.

## Sleep and wake (NORE-457)

| Situation | Expected | Handled by | Tested |
|---|---|---|---|
| System sleep → wake | Modules pause on sleep, re-read at once on wake (clock, battery, network jump to the new state) | `SystemEvent::Away(DisplaysAsleep)` + `Clock` → `schedule::set_paused` and `Command::Refresh` | Auto: `schedule::gates_hold_until_resumed`. Manual: sleep from the Apple menu for a minute, wake, check the clock and battery change at once |
| Display sleep only | Same pause and resume | `NSWorkspaceScreensDidSleep/Wake` | Manual |
| Long sleep (hours) | No catch-up storm; tickers fire once | `Ticker` schedules from `SystemTime::now()` after a pause | Auto: tickers resume with one tick |
| Clock or time zone change | Clock re-resolves the zone | `NSSystemTimeZoneDidChange`, `NSSystemClockDidChange` | Manual: change the time zone in System Settings |

## Displays (NORE-458)

| Situation | Expected | Handled by | Tested |
|---|---|---|---|
| Hotplug / unplug | Bars rebuilt 300 ms after the burst of events; other displays keep their names and configs | `SystemEvent::Screens` debounce → `rebuild()`; `output::assign_names` | Auto: `output::hotplug_keeps_names_stable` |
| Clamshell (lid closed, externals only) | Built-in bar disappears; externals keep `DP-1`, `DP-2` | same | Auto (naming) + manual |
| Rearranging displays | Bars move with their displays | `rebuild()` uses the new frames | Manual |
| Scaling change | Bar and icons re-rasterize at the new scale | `rebuild()`; image cache keyed by scale | Manual |
| User `toggle`/`set-mode` state | Survives rebuilds per bar id | `rebuild()` keeps `(visible, mode)` by id | Manual |

## Spaces, fullscreen, Stage Manager (NORE-459)

| Situation | Expected | Handled by | Tested |
|---|---|---|---|
| Switching Spaces | One bar on every Space, no animation | `CanJoinAllSpaces \\| Stationary` | Spike NORE-30 |
| Fullscreen app | Shown by default; hidden with `fullscreen: "hide"` | CGWindowList geometry, twice a second | Auto: `visibility::fullscreen_hides_when_asked`; manual with a YouTube video (verified) |
| Mission Control | Bar stays drawn, appears in thumbnails | panel level + `FullScreenAuxiliary` | Spike NORE-30 |
| Stage Manager | No overlap at the top (its strip is on the left) | n/a | Manual, verified (NORE-98): the strip's windows start at y 154 and sit at level 19 under the bar's 24; the bar keeps its frame, and makiwm keeps the reserved space |

## Accessibility display settings (NORE-460)

| Setting | Effect | Tested |
|---|---|---|
| Reduce Motion | Transitions and animations off; `@media (prefers-reduced-motion: reduce)` matches | Auto (parser); manual toggle |
| Increase Contrast | `@media (prefers-contrast: more)` matches | Auto (parser); manual toggle |
| Reduce Transparency | `@media (prefers-reduced-transparency: reduce)` matches; blur materials go opaque (AppKit) | Auto (parser); manual toggle |
| Changes while running | Restyle without restart | `NSWorkspaceAccessibilityDisplayOptionsDidChange` | Manual |

## Locales (NORE-461)

| Case | Tested |
|---|---|
| 12-hour clocks (`%I %p`) | Auto: `clock::twelve_hour_and_locales` |
| Localized day and month names (de, fr) | Auto: `clock::twelve_hour_and_locales`, `clock::localized_names` |
| Right-to-left scripts (Arabic, Hebrew) | Auto: names come out in their script; CoreText lays them out RTL. Manual: look at an Arabic clock |
| First weekday by region (US Sunday, DE Monday, EG Saturday) | Auto: `clock::first_weekday_by_region` |
| Wide characters in calendars | Auto: `clock::month_golden` and CJK width handling |

## Users, hardware, network (NORE-462)

| Situation | Expected | Tested |
|---|---|---|
| Fast User Switching | Paused while another session is active; resumes on return | `SessionDidResignActive/BecomeActive`; manual |
| Lock screen | Paused while locked | `com.apple.screenIsLocked/Unlocked`; manual |
| No battery (Mac mini, Studio) | `battery` and `upower` hide | Auto: `battery::no_battery_hides`, `upower::picks_devices_and_renders` |
| Offline at boot | `network` shows `disconnected`/`disabled`; nothing blocks on the network | Auto: `network::states` |
| makiwm not running yet | `niri/*` show disconnected and reconnect with backoff | Auto: `tests/niri_ipc.rs` |
