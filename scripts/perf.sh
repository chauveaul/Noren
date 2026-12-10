#!/bin/sh
# Measures a running noren (default: the newest noren process) for 60 s: CPU %, memory and
# energy impact as `top` reports them, then the restyle/layout budgets (docs/performance.md).
#   scripts/perf.sh [pid]
set -eu
PID=${1:-$(pgrep -n -x noren || true)}
if [ -z "$PID" ]; then
  echo "no noren running" >&2
  exit 1
fi
echo "noren pid $PID: 12 samples, 5 s apart"
top -l 13 -s 5 -pid "$PID" -stats pid,cpu,mem,power | awk -v p="$PID" '$1 == p { n++; if (n > 1) { cpu += $2; pw += $4; mem = $3 } }
  END { printf "avg CPU %.2f %%  avg energy %.2f  memory %s\n", cpu / (n - 1), pw / (n - 1), mem }'
cargo test --release -q -p noren-core --test perf -- --ignored --nocapture 2>/dev/null | grep -E "restyle|FAILED" || true
