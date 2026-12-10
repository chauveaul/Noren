#!/bin/sh
# Outdated Homebrew packages (NORE-414). Hides when everything is current.
#   "custom/brew": {
#     "exec": "~/.config/noren/scripts/brew-outdated.sh", "return-type": "json",
#     "interval": 3600, "format": "󰏗 {}",
#     "on-click": "open -a Terminal $(brew --prefix)/bin/brew && echo"
#   }
# `brew outdated` reads the local index; it doesn't update it (HOMEBREW_NO_AUTO_UPDATE).
. "$(dirname "$0")/_lib.sh"
brew=$(command -v brew || echo /opt/homebrew/bin/brew)
[ -x "$brew" ] || exit 0
list=$(HOMEBREW_NO_AUTO_UPDATE=1 "$brew" outdated --quiet 2>/dev/null) || exit 0
n=$(printf '%s' "$list" | grep -c .)
[ "$n" -gt 0 ] || exit 0
emit "$n" "Outdated:
$list" outdated outdated
