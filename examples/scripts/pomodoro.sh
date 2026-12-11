#!/bin/sh
# A pomodoro timer (NORE-413): 25 minutes of work, 5 of break. Click to start or pause,
# right-click to reset. A notification marks each change.
#   "custom/pomodoro": {
#     "exec": "~/.config/noren/scripts/pomodoro.sh", "return-type": "json", "interval": 1,
#     "format": "{icon} {}", "format-icons": {"work": "󰔟", "break": "󰅶", "paused": "󰏤", "idle": "󰔛"},
#     "on-click": "~/.config/noren/scripts/pomodoro.sh toggle",
#     "on-click-right": "~/.config/noren/scripts/pomodoro.sh reset"
#   }
# State lives in $TMPDIR/noren-pomodoro: "<phase> <ends-at or seconds-left> <paused 0|1>".
# POMODORO_NOTIFY=0 turns the notifications off.
. "$(dirname "$0")/_lib.sh"
WORK=${POMODORO_WORK:-1500}
BREAK=${POMODORO_BREAK:-300}
state="${TMPDIR:-/tmp}/noren-pomodoro"
now=$(date +%s)
read -r phase value paused 2>/dev/null <"$state" || { phase=idle; value=0; paused=0; }
notify() {
  [ "${POMODORO_NOTIFY:-1}" = 0 ] && return
  osascript -e "display notification \"$1\" with title \"Pomodoro\"" >/dev/null 2>&1 &
}
case "${1:-}" in
  toggle)
    if [ "$phase" = idle ]; then
      echo "work $((now + WORK)) 0" >"$state"
      notify "Work: 25 minutes"
    elif [ "$paused" = 1 ]; then
      echo "$phase $((now + value)) 0" >"$state"
    else
      echo "$phase $((value - now)) 1" >"$state"
    fi
    exit 0 ;;
  reset) rm -f "$state"; exit 0 ;;
esac
if [ "$phase" = idle ]; then
  emit "25:00" "Click to start" idle idle
  exit 0
fi
if [ "$paused" = 1 ]; then
  left=$value
else
  left=$((value - now))
  if [ "$left" -le 0 ]; then
    if [ "$phase" = work ]; then phase=break; len=$BREAK; notify "Break: 5 minutes"
    else phase=work; len=$WORK; notify "Back to work"; fi
    echo "$phase $((now + len)) 0" >"$state"
    left=$len
  fi
fi
total=$WORK; [ "$phase" = break ] && total=$BREAK
alt=$phase; [ "$paused" = 1 ] && alt=paused
emit "$(printf '%02d:%02d' $((left / 60)) $((left % 60)))" "$phase, $((left / 60)) min left" "$alt" "$alt" $(( (total - left) * 100 / total ))
