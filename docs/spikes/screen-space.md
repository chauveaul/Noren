# Spike: reserving screen space, exclusive-zone emulation (NORE-53)

waybar's `exclusive: true` relies on the layer-shell exclusive zone. macOS has no public API for
one app to shrink another app's `visibleFrame`, so tiled windows only avoid the bar if the window
manager is told about it.

## Key finding: overlay mode needs no reservation at all

On a notched display, `NSScreen.visibleFrame` **always** excludes the 38 pt menu bar strip, even
with the menu bar set to auto-hide (see `notch.md`). Every WM below tiles inside `visibleFrame`.
So:

| noren mode | Reservation needed below the strip |
|---|---|
| `overlay` / `replace`, height ≤ strip (38 pt here) | **none** |
| `overlay` / `replace`, height > strip | `height − strip` |
| `below` | `height` (plus any `margin-top`/`margin-bottom`) |
| bottom bars (`position: bottom`) | `height` (the Dock area is excluded only while the Dock shows) |

So noren computes, per output and edge, `reserve = max(0, bar_extent − (frame − visibleFrame))`.
That value is what the WM needs.

## makiwm (NORE-54)

makiwm builds each output's working area from `visibleFrame`
(`src/daemon.rs`: `out.set_working_area(cg_rect_to_logical(disp.visible_frame))`), then subtracts
niri's `layout { struts { … } }` in `compute_working_area`, global or per
`output "<name>" { layout { struts { … } } }`.

Verified with `makiwm --dry-run`, which computes placements without moving windows. It used
temporary copies of the live config and a separate socket, so the running makiwm was untouched.
Built-in display: `visible = (0,38 1800×1131)`. Tiled window:

| Config | Tiled window rect | Δ top |
|---|---|---|
| live config (struts commented out) | `(16,54 876×1099)` | 38 strip + 16 gap |
| global `struts { top 32 }` | `(16,86 876×1067)` | +32 ✅ |
| `output "Built-in Retina Display" { layout { struts { top 50 } } }` | `(16,104 876×1049)` | +50 ✅ |

- Both global and per-output struts are honored, and they add on top of `visibleFrame`.
- makiwm's output names equal `NSScreen.localizedName` ("Built-in Retina Display", from
  `makiwm msg outputs`), so noren can address outputs by the same name.
- **Not verified:** two displays at once, because only the built-in display was connected. The
  per-output code path is the one exercised above. Manual check: attach a second display and
  repeat the dry-run with a per-output strut on each.

## noren → makiwm geometry handshake (NORE-55)

Static struts work today. Lucas's config can set `struts { top N }` for a `below` bar (NORE-430).
But they go stale when the bar is hidden (`noren msg toggle`), changes mode, or a display is
plugged in. The design below makes it automatic and mirrors layer-shell semantics.

**makiwm side** (tracked in NORE-432):

```rust
// makiwm's fork of niri-ipc gains one non-niri request:
Request::SetExclusiveZones {
    /// Identifies the client; a new call replaces this client's previous zones.
    client: String,                // "noren"
    zones: Vec<ExclusiveZone>,     // one per output that needs space
}
pub struct ExclusiveZone { output: String, top: f64, bottom: f64, left: f64, right: f64 }
```

- makiwm adds each client's zones to the configured struts for that output (sum per edge across
  clients), recomputes the working area, and re-tiles.
- **Lifetime is the connection**, like a layer surface: zones are dropped when the client's
  socket closes. So a crashed or quit noren gives the space back and nothing goes stale.
- An empty `zones` list clears that client's zones (the bar was hidden).
- An unknown output name is kept and applied when that output appears (hot-plug ordering).

**noren side** (lives in `noren-modules` behind `wm-makiwm`, but runs even when no `niri/*` module
is configured, whenever `exclusive` is true and `$MAKIWM_SOCKET` / `/tmp/makiwm-<uid>.sock`
exists):

1. After every layout pass, compute `reserve` per output and edge (table above), and skip if
   unchanged.
2. Keep one long-lived connection. Send `SetExclusiveZones` on change.
3. If makiwm replies `Err` (older makiwm without the request), log once at info with the exact
   static `struts` snippet to paste, then stop trying until reload.
4. On disconnect (makiwm restarted), reconnect with backoff (0.5 s → 5 s) and re-send. NORE-433
   covers start-order and restart testing.
5. noren talks to makiwm with its own small serde types, not the GPL `niri-ipc` crate, to keep
   noren MIT (NORE-12, `deny.toml` bans `niri-ipc`).

Rejected alternatives:
- **makiwm reads noren's socket.** That couples the WM to one specific bar.
- **A shared file** (`$TMPDIR/noren-geometry.json`) that makiwm watches. Simple, but it goes
  stale when noren crashes. The connection-scoped lifetime is the point.

## yabai and AeroSpace recipes (NORE-56)

These go in the docs site's "Window managers" page, generated from the same
`reserve` value. `noren doctor` prints the exact line to use.

**yabai**: padding for "a custom bar you may be running", applied to every space (`all`) or only
the main display (`main`):

```sh
# overlay mode, bar no taller than the menu bar strip: nothing to do
# below mode, 28 pt bar under the menu bar:
yabai -m config external_bar all:28:0
# bottom bar 30 pt:
yabai -m config external_bar all:0:30
```

yabai can't set different values per display beyond `main`/`all`. On mixed notched and external
setups, use `main` for the built-in when it is the main display.

**AeroSpace**: outer gaps accept per-monitor values (the first matching rule wins, and the last
element is the default):

```toml
[gaps]
# 28 pt `below` bar on the built-in display, 8 pt everywhere else
outer.top = [{ monitor."built-in" = 36 }, 8]   # 28 bar + 8 gap
outer.bottom = 8
```

AeroSpace's gaps are on top of `visibleFrame` too, so again overlay mode needs nothing extra.

**No WM:** nothing can stop maximized or zoomed windows from going under a `below` bar. That's a
documented limitation (ADR-008), and the recommendation is `overlay` mode, which is clear of
every window by construction.
