# Spike: Now Playing, Wi-Fi SSID and sensors under current macOS restrictions (NORE-46)

**Machine:** MacBook Pro 14" M4 (Mac16,1), macOS 27.0, unsigned CLI binaries unless noted.
**Prototype:** `spikes/sensors` (`cargo run -p spike-sensors -- temps|freq|brightness|privacy|wifi|nowplaying`),
plus `spikes/tools/mediaremote/` (perl-loaded adapter and fake player) and
`spikes/tools/wifi-location/` (bundled LSUIElement probe).
All private frameworks are opened with `dlopen` at runtime, as the real modules must do.

| Item | Works? | Path for noren | Permission or entitlement |
|---|---|---|---|
| Now Playing | ✅ via adapter / ❌ direct | MediaRemote inside `/usr/bin/perl` | none |
| Wi-Fi SSID | ⚠️ needs Location Services | CoreWLAN + Location authorization; fallback label | Location (per app) |
| Temperatures | ✅ | `IOHIDEventSystemClient` | none |
| CPU/GPU frequency | ✅ | IOReport + `pmgr` DVFS tables | none (no sudo) |
| Built-in brightness | ✅ read + write | DisplayServices | none |
| External brightness (DDC) | 🟡 API present, untested | `IOAVService` I²C | none |
| Mic / camera in use | ✅ | CoreAudio + CoreMediaIO (public) | none |

## Now Playing, mpris (NORE-47)

Test setup: `fake-player.swift` publishes a track through `MPNowPlayingInfoCenter` (no audio)
and handles remote commands. A YouTube video was also open in Zen (Firefox-based).

| Reader | Result |
|---|---|
| `MRMediaRemoteGetNowPlayingInfo` called from our own binary | **`nil` info, pid 0**, even while media was playing. That's the macOS 15.4+ entitlement check (`com.apple.mediaremote.*`). |
| The same calls from a tiny dylib (`adapter.m`) loaded into **`/usr/bin/perl`** via `DynaLoader` | **Works.** Title, artist, album, duration, elapsed time and playback rate. It picked up **browser media** (the Zen YouTube tab) before the fake player started. Round trip **38 ms**, including perl start-up. |
| `MRMediaRemoteSendCommand(kMRTogglePlayPause)` through the same adapter | **Works**: the fake player logged `received toggle`. |
| AppleScript (`tell application "Music"/"Spotify" to get player state`) | Not exercised: Music wasn't running and Spotify isn't installed (its terms don't even compile without the app). It only covers those two apps and never browsers, and it needs the Automation permission per app. |

**Decision:** the `mpris` module uses the perl adapter approach, the same technique as
`ungive/mediaremote-adapter` (BSD-3), but with noren's own small adapter dylib shipped inside the
`.app`. It runs as a long-lived child process: `perl adapter.pl noren-mr.dylib stream` prints
one JSON line per change, using `MRMediaRemoteRegisterForNowPlayingNotifications`, and
noren reads it on a worker. Commands (play, pause, next, previous, seek) go to the same process on
stdin. Artwork arrives as raw bytes (`kMRMediaRemoteNowPlayingInfoArtworkData`), base64 in the
stream, and is decoded only when a format uses `{artwork}`.

Risks and limits:
- Apple could close the platform-binary loophole in any release, so this is listed in ADR-008.
  Fallback: per-app AppleScript for Music and Spotify, behind `"backend": "applescript"`, with
  the Automation permission prompt that implies.
- The browser position isn't reliable while paused (elapsed time freezes at the last update).
  waybar's `mpris` has the same caveat with some players.
- `/usr/bin/perl` must exist. It does on every macOS release through 27 so far, but Apple has
  deprecated bundled scripting runtimes before. Check at startup and degrade to the
  AppleScript backend.

## Wi-Fi SSID (NORE-48)

| Path | Result on this machine |
|---|---|
| `CWWiFiClient.interface().ssid()` from an unbundled CLI | `nil`. RSSI (-76 dBm), noise, transmit rate and power state all work. |
| Bundled **LSUIElement agent app** (`NorenWifiProbe.app`, ad-hoc signed, with `NSLocation*UsageDescription`), `requestAlwaysAuthorization()` | Status went `notDetermined` → **`denied`** immediately, with no prompt. **Location Services is turned off system-wide** on this Mac (`CLLocationManager.locationServicesEnabled() == false`), so no third-party app can get the SSID here. The authorized path therefore couldn't be exercised. |
| `ipconfig getsummary en0` | 11 ms, `SSID : <redacted>` |
| `networksetup -getairportnetwork en0` | 27 ms, wrongly says "You are not associated…" (known macOS 14.4+ bug) |
| `system_profiler SPAirPortDataType` | **4.6 s**, network name `<redacted>` |
| Default gateway MAC (`route get default` + `arp -n`) | Readable, not redacted |

**Decision:**
1. The `network` module requests Location authorization on first use **only if a format uses
   `{essid}`**. The noren `.app` carries the usage strings, and the `NSLocationUsageDescription`
   text explains why.
2. Without authorization, or with Location Services off, `{essid}` renders the new
   `essid-fallback` string (default `"Wi-Fi"`), and the module adds the CSS class `.essid-unavailable`.
3. noren extension: `"essid-map": { "<gateway MAC>": "Home" }` names networks from the gateway's
   MAC, which needs no Location permission. It's useful for people who keep Location Services off,
   like this machine.
4. Never shell out to `system_profiler` (4.6 s) or rely on `networksetup` (wrong answer).

Manual check: on a Mac with Location Services on, run `spikes/tools/wifi-location/build.sh`,
then `open -W target/NorenWifiProbe.app --args /tmp/probe.log 30`, approve the prompt, and confirm
`ssid now:` shows the network.

## Temperatures (NORE-49)

`IOHIDEventSystemClientCreate`, matching `{PrimaryUsagePage: 0xff00, PrimaryUsage: 5}`, then
`IOHIDServiceClientCopyEvent(kIOHIDEventTypeTemperature)`:

- **41 sensors in 47 ms**, no sudo, no entitlement. Names on the M4: `PMU tdie1…14` (CPU die),
  `PMU2 tdie1…10`, `PMU tdev*`/`PMU2 tdev*` (other dies or devices), `PMU tcal`, `NAND CH0 temp`.
- Two sensors (`PMU tdev4`, `PMU tdev5`) read about **-9200 °C**: unused channels. Drop readings
  outside -40…150 °C.
- Module mapping: the default `{temperatureC}` is the **max of `PMU tdie*`**. That matches what
  stats and macmon call "CPU". waybar's `thermal-zone`/`hwmon-path` become a new `sensor` option
  that takes a name or glob (`"sensor": "PMU tdie*"`, aggregated with `"aggregate": "max"|"avg"`).
- **Intel SMC:** not testable on this Apple Silicon machine. The Intel path is the public-ish
  `AppleSMC` user client (`IOServiceOpen` + `kSMCReadKey` for `TC0P`/`TC0D`/`TC0E`), as in
  `smcFanControl`. It's low priority because ADR-007 makes Apple Silicon the primary target.

## CPU/GPU frequency (NORE-50)

IOReport (`/usr/lib/libIOReport.dylib`): subscribe to `CPU Stats / CPU Core Performance States`
and `GPU Stats / GPU Performance States`, take two samples, then compute the delta and per-state
residency. The DVFS tables come from the `pmgr` registry node (`voltage-states1-sram` = E-cluster
with 8 states, `voltage-states5-sram` = P-cluster with 20 states, `voltage-states9` = GPU with 15
states; the M4 stores them in kHz, earlier chips in Hz). A 500 ms window gave:

```
E-cluster  active  29.3%  avg freq when active: 2078 MHz
P-cluster  active  87.2%  avg freq when active: 4464 MHz
GPU        active  29.9%  avg freq when active:  570 MHz
```

- No sudo, and the sampling overhead is negligible (the 500 ms is a sleep).
- The weighted average uses only active states. Idle states (`IDLE`, `OFF`, `DOWN`) give the
  active percentage. That's the same method as macmon and asitop.
- The table length must match the active-state count. Guard the indexing, and show `—` on a
  mismatch, because newer chips can add states.
- The `cpu` module gains `{avg_frequency}`/`{max_frequency}` (waybar has these on Linux), plus new
  `{e_frequency}`/`{p_frequency}`. A future `gpu` module can use the GPU numbers.

## Brightness (NORE-51)

- `DisplayServicesGetBrightness(display, &f32)`: 0.505 in 2.5 ms on the built-in display.
  `DisplayServicesSetBrightness` with the same value returned 0 (success). Both are private, so
  they're `dlopen`ed.
- `CoreDisplay_Display_GetUserBrightness` returned 1.0 at the same time, a different scale or
  meaning. Don't use it.
- Change notifications: there's no reliable public one. Poll every 2 s while the module is
  visible (2.5 ms per read), and update immediately after noren itself sets the value
  (scroll actions).
- **External (DDC/CI):** `IOAVServiceCreateWithService`, `IOAVServiceWriteI2C` and
  `IOAVServiceReadI2C` are exported from IOKit. Only the built-in `DCPAVServiceProxy`
  (`Location = Embedded`) exists, because no external display was attached. Implementation
  follows `m1ddc`/MonitorControl: VCP code `0x10` for luminance, with 50 ms between writes.
  This is a manual check with an external monitor.

## Mic / camera in use, privacy (NORE-52)

All public API:
- **Mic device in use:** CoreAudio `kAudioDevicePropertyDeviceIsRunningSomewhere` (`'gone'`) on
  each device with input streams.
- **Which app is recording (macOS 14.2+):** `kAudioHardwarePropertyProcessObjectList` (`'prs#'`)
  → `kAudioProcessPropertyIsRunningInput` (`'piri'`), `…PID` (`'ppid'`), `…BundleID` (`'pbid'`).
  That's exactly what waybar's `privacy` module lists on Linux.
- **Camera in use:** CoreMediaIO `kCMIODevicePropertyDeviceIsRunningSomewhere` on each device
  from `kCMIOHardwarePropertyDevices` (found here: MacBook Pro Camera, Desk View, OBS Virtual
  Camera).
- One scan takes 93 ms, mostly device enumeration. Subscribe with
  `AudioObjectAddPropertyListenerBlock` / `CMIOObjectAddPropertyListenerBlock` on `'gone'`
  and the process list instead of polling.

Finding: `com.apple.CoreSpeech` (Siri's "Hey Siri" listener) shows as **recording** through
the process list while no device reports running somewhere. The always-on listener uses the
low-power path. The `privacy` module ignores a built-in deny-list (`com.apple.CoreSpeech`,
`com.apple.SiriNCService`), which users can extend with `ignore` (a waybar option).

Screen recording in use (waybar's `screenshare`) has no public "who is capturing" API. The best
signal is the WindowServer `StatusIndicator` windows (layer 2147483630) seen in the notch spike.
That's a candidate, and it's listed as a 🔁 substitute in the parity matrix.

## Changes for the module tasks

- `mpris`: perl adapter backend (stream + commands); AppleScript fallback backend.
- `network`: Location-gated `{essid}`, `essid-fallback`, `essid-map`; never `system_profiler`.
- `temperature`: `sensor` glob + `aggregate`; filter out-of-range readings.
- `cpu`: `{e_frequency}`, `{p_frequency}` from IOReport.
- `backlight`: DisplayServices for built-in, DDC for externals, 2 s poll.
- `privacy`: CoreAudio process list + CoreMediaIO; deny-list for always-on listeners.
