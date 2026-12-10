#!/bin/sh
# makiwm's overview (NORE-415): an indicator that lights up while it's open; click to toggle.
#   "custom/overview": {
#     "exec": "~/.config/noren/scripts/makiwm-overview.sh", "return-type": "json",
#     "interval": 1, "format": "{icon}", "format-icons": {"open": "󰕰", "closed": "󰕮"},
#     "on-click": "makiwm msg action toggle-overview"
#   }
# Classes: .open / .closed. Hides when makiwm isn't running.
. "$(dirname "$0")/_lib.sh"
command -v makiwm >/dev/null 2>&1 || exit 0
out=$(makiwm msg -j overview-state 2>/dev/null) || exit 0
if printf '%s' "$out" | grep -q '"is_open": *true'; then
  emit "overview" "Overview open" open open
else
  emit "overview" "Overview closed: click to open" closed closed
fi
