#!/bin/sh
# Running containers (NORE-413): Docker Desktop, OrbStack, Colima or Podman (whichever CLI
# answers). Hides while no engine is running.
#   "custom/containers": {
#     "exec": "~/.config/noren/scripts/containers.sh", "return-type": "json", "interval": 10,
#     "format": "󰡨 {}"
#   }
# Classes: .running when any container runs, .idle otherwise.
. "$(dirname "$0")/_lib.sh"
for cli in docker podman; do
  command -v "$cli" >/dev/null 2>&1 || continue
  names=$("$cli" ps --format '{{.Names}}' 2>/dev/null) || continue
  n=$(printf '%s' "$names" | grep -c .)
  if [ "$n" -gt 0 ]; then
    emit "$n" "$names" running running
  else
    emit "0" "No containers running ($cli)" idle idle
  fi
  exit 0
done
