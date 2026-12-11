# noren IPC protocol

noren exposes a local control socket used by `noren msg` and external tools (window manager hooks,
shell scripts, keybindings). See [ADR-005](adr/005-ipc.md) for the design rationale.

- **Current protocol version:** `3` (`noren msg protocol`). 3 added `menu` and `inspect`'s `selectors`.
- **Compatibility:** additions only; older clients keep working.

## Transport and security

- **Socket path:** `$NOREN_SOCKET` if set and non-empty; otherwise `$TMPDIR/noren-<uid>.sock`
  (falling back to `/tmp/noren-<uid>.sock` if the path would exceed macOS's 104-byte `sun_path`
  limit).
- **Single instance:** noren holds an exclusive `flock` on `<socket>.lock`. Launching a second
  bar on the same socket exits with an error (or exits `0` when started by launchd as a duplicate
  login item). Set `NOREN_SOCKET` to run an independent instance.
- **Permissions:** the socket is created with mode `0600`, and the server checks peer credentials
  on every connection and refuses clients whose UID differs from the bar's UID.
- **Framing:** newline-delimited JSON (one compact JSON value per `\n`-terminated line) in both
  directions. Blank lines are ignored. Every request receives exactly one reply line; `subscribe`
  then streams zero or more event lines until the client disconnects.

## Replies and errors

Every request receives a `Reply` line:

```json
{"ok": "handled"}
{"ok": {"version": "0.0.1"}}
{"err": "no bar matched \"top\""}
```

Malformed JSON or unknown requests return `{"err": "malformed message: ... (protocol 3)"}`.

## Requests

Enum variants use `kebab-case` (serde's external tagging). Unit variants serialize as a JSON
string; struct variants serialize as a single-key object.

| Request wire JSON | Reply `ok` payload | CLI (`noren msg …`) | Purpose |
|---|---|---|---|
| `"version"` | `{"version": "<semver>"}` | `version` | Running noren version |
| `"protocol"` | `{"protocol": 3}` | `protocol` | Control protocol version |
| `"reload"` | `"handled"` | `reload` | Reload config and style (same as `SIGUSR2`) |
| `{"toggle": {"bar": "main"}}` | `"handled"` | `toggle [BAR]` | Toggle visibility (`bar` optional: all bars if omitted) |
| `{"show": {}}` | `"handled"` | `show [BAR]` | Show one bar or all bars |
| `{"hide": {}}` | `"handled"` | `hide [BAR]` | Hide one bar or all bars |
| `{"set-mode": {"bar": null, "mode": "overlay"}}` | `"handled"` | `set-mode <MODE> [--bar ID]` | Change runtime mode (`dock`, `hide`, `invisible`, `overlay`) |
| `{"signal": {"number": 8}}` | `"handled"` | `signal <N>` | Refresh `custom/*` modules with `"signal": N` (macOS stand-in for `SIGRTMIN+N`) |
| `{"update": {"module": "battery"}}` | `"handled"` | `update [MODULE]` | Force immediate refresh (all modules, or matching config name / base type) |
| `{"set": {"module": "custom/vpn", "value": {"text": "on", "class": "connected"}}}` | `"handled"` | `set <MODULE> <JSON\|TEXT>` | Push output into a `custom` module as if its script printed it (`text`, `tooltip`, `class`, `alt`, `percentage`) |
| `{"action": {"module": "clock", "action": "mode"}}` | `"handled"` | `action <MODULE> <ACTION>` | Invoke a module's internal action (the values used in its `actions` map) |
| `"list"` | `{"modules": [ModuleState, …]}` | `list` | List running modules and their current output |
| `"state"` | `{"state": State}` | `state` | Full JSON snapshot of bars, modules, active config/style paths and any error |
| `{"inspect": {"bar": "main"}}` | `{"tree": "<indented text>"}` | `inspect [--bar ID]` | Dump a bar's CSS node tree (ids, classes, pseudo-states, layout sizes) |
| `{"menu": {"module": "custom/power"}}` | `"handled"` | `menu <MODULE> [--bar ID]` | Open a module's `menu-file` menu at the pointer, as its `menu` click would |
| `{"inspect": {"selectors": true}}` | `{"tree": "<one line per selector>"}` | `inspect --selectors [--bar ID]` | Each selector in the style and how many nodes it matches (bar and tooltip): ✓ now, ~ only on hover or another pointer state, · none |
| `"subscribe"` | `"subscribed"` then `Event` lines | `subscribe` | Stream live events until disconnected |
| `{"debug": {"layout": true}}` | `"handled"` | `debug on\|off` | Outline every box (boxes cyan, leaves magenta) |
| `{"screenshot": {"path": "/tmp/bar.png", "bar": null}}` | `"handled"` | `screenshot <PATH> [--bar ID]` | Write a bar, drawn offscreen at its display's scale, to a PNG (no Screen Recording needed) |

`bar` matches a bar's `id`, `name`, or display name/connector.

## Response schemas

### `ModuleState`

```json
{
  "name": "custom/vpn",
  "bars": ["main"],
  "visible": true,
  "text": "on",
  "tooltip": "WireGuard active",
  "classes": ["connected"]
}
```

`tooltip` is omitted when absent; `classes` is omitted when empty.

### `BarState` and `State`

```json
{
  "version": "0.0.1",
  "protocol": 3,
  "config": "/Users/you/.config/noren/config.jsonc",
  "style": "/Users/you/.config/noren/style.css",
  "bars": [
    {"id": "main", "display": "eDP-1", "visible": true, "mode": "dock"}
  ],
  "modules": []
}
```

`error` is omitted when there is no active config/style error strip.

### `Event` (`subscribe` stream)

After `{"ok":"subscribed"}`, the server writes one JSON line per event:

```json
{"module": {"name": "custom/vpn", "bars": ["main"], "visible": true, "text": "on", "classes": ["connected"]}}
{"reloaded": {}}
{"reloaded": {"error": "config.jsonc:12:3: expected `,`"}}
{"visibility": {"bar": "main", "visible": false}}
```

## Signals

Classic waybar signals are still supported for existing dotfiles:

- `SIGUSR1` — runs the bar's `on-sigusr1` action (default `toggle`).
- `SIGUSR2` — runs `on-sigusr2` (default `reload`).
- `SIGINT`, `SIGTERM`, `SIGHUP` — stops module tasks (and script process groups), removes the
  socket, and quits cleanly.

Because macOS has no `SIGRTMIN+N`, replace `pkill -RTMIN+8 waybar` with `noren msg signal 8`.

## Examples

```sh
# Reload config and style
noren msg reload

# Push output to a custom module (sketchybar-style push)
noren msg set custom/vpn '{"text": "VPN", "class": "connected", "tooltip": "eu-west"}'

# Raw JSON output for scripting
noren msg --json state | jq '.ok.state.bars'

# Talk to the socket directly with nc
printf '"version"\n' | nc -U "${NOREN_SOCKET:-${TMPDIR}noren-$(id -u).sock}"
```
