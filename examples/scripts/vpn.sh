#!/bin/sh
# VPN state from macOS's network services (NORE-413): any VPN in System Settings, Tailscale,
# WireGuard and most corporate clients included.
#   "custom/vpn": {
#     "exec": "~/.config/noren/scripts/vpn.sh", "return-type": "json", "interval": 5,
#     "format": "{icon} {}", "format-icons": {"connected": "󰖂", "disconnected": "󰖂"},
#     "on-click": "~/.config/noren/scripts/vpn.sh toggle"
#   }
# Classes: .connected / .disconnected. `toggle [NAME]` starts or stops NAME (default: the
# first VPN service).
. "$(dirname "$0")/_lib.sh"
services=$(scutil --nc list 2>/dev/null | grep -E '^\*.*\[VPN')
connected=$(printf '%s\n' "$services" | grep '(Connected)' | sed -n 's/.*"\(.*\)".*/\1/p')
if [ "${1:-}" = toggle ]; then
  name=${2:-$(printf '%s\n' "$services" | sed -n '1s/.*"\(.*\)".*/\1/p')}
  [ -n "$name" ] || exit 0
  if printf '%s\n' "$connected" | grep -qxF "$name"; then
    scutil --nc stop "$name"
  else
    scutil --nc start "$name"
  fi
  exit 0
fi
[ -n "$services" ] || exit 0
if [ -n "$connected" ]; then
  emit "$(printf '%s\n' "$connected" | head -1)" "Connected: $(printf '%s' "$connected" | tr '\n' ',' | sed 's/,/, /g')" connected connected
else
  emit "off" "No VPN connected" disconnected disconnected
fi
