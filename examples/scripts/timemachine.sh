#!/bin/sh
# Time Machine (NORE-414): progress while backing up, else the age of the last backup.
#   "custom/timemachine": {
#     "exec": "~/.config/noren/scripts/timemachine.sh", "return-type": "json", "interval": 30,
#     "format": "{icon} {}", "format-icons": {"running": "󰁪", "ok": "󰁯", "stale": "󰁰"}
#   }
# Classes: .running, .ok, .stale (no backup for STALE_DAYS, default 7). Hides without a
# Time Machine destination.
. "$(dirname "$0")/_lib.sh"
STALE_DAYS=${STALE_DAYS:-7}
status=$(tmutil status 2>/dev/null) || exit 0
if printf '%s' "$status" | grep -q 'Running = 1'; then
  pct=$(printf '%s' "$status" | sed -n 's/.*[^_]Percent = "\{0,1\}\(0\.[0-9]*\|1\)"\{0,1\};.*/\1/p' | head -1)
  phase=$(printf '%s' "$status" | sed -n 's/.*BackupPhase = \(.*\);/\1/p' | head -1)
  p=$(awk -v p="${pct:-0}" 'BEGIN { printf "%d", p * 100 }')
  emit "$p%" "Backing up: ${phase:-starting}" running running "$p"
  exit 0
fi
plist=/Library/Preferences/com.apple.TimeMachine.plist
last=$(plutil -extract Destinations.0.SnapshotDates json -o - "$plist" 2>/dev/null | tr -d '[]" \n' | tr ',' '\n' | tail -1)
[ -n "$last" ] || last=$(plutil -extract Destinations.0.ReferenceLocalSnapshotDate raw -o - "$plist" 2>/dev/null)
[ -n "$last" ] || exit 0
then=$(date -j -u -f '%Y-%m-%dT%H:%M:%SZ' "$last" +%s 2>/dev/null) || exit 0
age=$(( ($(date +%s) - then) / 3600 ))
if [ "$age" -lt 48 ]; then text="${age}h"; else text="$((age / 24))d"; fi
class=ok
[ "$age" -ge $((STALE_DAYS * 24)) ] && class=stale
emit "$text" "Last backup: $(date -j -f %s "$then" '+%Y-%m-%d %H:%M')" "$class" "$class"
