#!/bin/sh
# Weather from wttr.in (NORE-413). Hides when offline.
#   "custom/weather": {
#     "exec": "~/.config/noren/scripts/weather.sh Paris", "return-type": "json",
#     "interval": 900, "on-click": "open https://wttr.in/Paris"
#   }
# The location is optional (wttr.in guesses from your IP without it).
. "$(dirname "$0")/_lib.sh"
loc=$(printf '%s' "${1:-}" | sed 's/ /+/g')
out=$(curl -fsS --max-time 8 "https://wttr.in/${loc}?format=%c|%t|%C|%h|%w|%l" 2>/dev/null) || exit 0
IFS='|' read -r icon temp cond hum wind place <<EOF2
$out
EOF2
[ -n "$temp" ] || exit 0
icon=$(printf '%s' "$icon" | tr -d ' ')
emit "$icon $temp" "$place
$cond, humidity $hum, wind $wind" "weather" "$cond"
