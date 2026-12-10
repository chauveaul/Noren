#!/bin/sh
# Whether makiwm's focused window floats or tiles (NORE-415); click to switch it.
#   "custom/floating": {
#     "exec": "~/.config/noren/scripts/makiwm-floating.sh", "return-type": "json",
#     "interval": 1, "format": "{icon}", "format-icons": {"floating": "󰉧", "tiled": "󰕴"},
#     "on-click": "makiwm msg action toggle-window-floating"
#   }
# Classes: .floating / .tiled. Hides with no focused window.
. "$(dirname "$0")/_lib.sh"
command -v makiwm >/dev/null 2>&1 || exit 0
out=$(makiwm msg -j focused-window 2>/dev/null) || exit 0
printf '%s' "$out" | grep -q '"id"' || exit 0
if printf '%s' "$out" | grep -q '"is_floating": *true'; then
  emit "floating" "Focused window floats: click to tile it" floating floating
else
  emit "tiled" "Focused window is tiled: click to float it" tiled tiled
fi
