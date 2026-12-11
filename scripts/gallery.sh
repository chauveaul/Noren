#!/bin/sh
# Renders docs/themes/<theme>-<dark|light>.png for every bundled theme (NORE-522): a bar with
# scripts/gallery/config.jsonc, drawn offscreen (`noren msg screenshot`), on a plain gradient.
# Offscreen drawing can't show the system's blur behind translucent themes.
#   cargo xtask bundle && NOREN=target/Noren.app/Contents/MacOS/noren scripts/gallery.sh
set -eu
cd "$(dirname "$0")/.."
# The bundled app has Location, so the network module isn't flagged `.no-permission`.
noren=${NOREN:-target/debug/noren}
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
for theme in $($noren theme list | awk 'NF == 0 { exit } { print $1 }'); do
  $noren theme print "$theme" > "$tmp/$theme.css"
  for mode in dark light; do
    sock="$tmp/$theme-$mode.sock"
    NOREN_APPEARANCE=$mode NOREN_SOCKET="$sock" NOREN_LOG=error \
      $noren -c scripts/gallery/config.jsonc -s "$tmp/$theme.css" >/dev/null 2>&1 &
    pid=$!
    sleep 3
    NOREN_SOCKET="$sock" $noren msg screenshot "$tmp/bar.png"
    kill "$pid"; wait "$pid" 2>/dev/null || true
    xcrun swift scripts/gallery/compose.swift "$tmp/bar.png" "docs/themes/$theme-$mode.png" "$mode"
    echo "docs/themes/$theme-$mode.png"
  done
done
