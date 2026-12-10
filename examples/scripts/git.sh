#!/bin/sh
# One repository's branch, changes and sync state (NORE-413).
#   "custom/git": {
#     "exec": "~/.config/noren/scripts/git.sh ~/Documents/noren", "return-type": "json",
#     "interval": 10, "format": "󰘬 {}"
#   }
# Classes: .clean / .dirty, plus .ahead / .behind against its upstream.
. "$(dirname "$0")/_lib.sh"
repo=${1:-.}
cd "$repo" 2>/dev/null || exit 0
branch=$(git symbolic-ref --short -q HEAD || git rev-parse --short HEAD 2>/dev/null) || exit 0
changes=$(git status --porcelain 2>/dev/null | grep -c .)
text=$branch
class=clean
[ "$changes" -gt 0 ] && { text="$text +$changes"; class=dirty; }
if counts=$(git rev-list --left-right --count '@{upstream}...HEAD' 2>/dev/null); then
  behind=${counts%%	*}
  ahead=${counts##*	}
  [ "$ahead" -gt 0 ] && { text="$text ↑$ahead"; class="$class ahead"; }
  [ "$behind" -gt 0 ] && { text="$text ↓$behind"; class="$class behind"; }
fi
emit "$text" "$(basename "$(pwd)") on $branch: $changes changed file(s)" "$class" "$class"
