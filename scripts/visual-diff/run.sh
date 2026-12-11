#!/bin/sh
# NORE-426: noren against Lucas's waybar reference (docs/parity/reference). Runs a throwaway bar
# with the reference style and fixed content (a fake makiwm serves its workspaces and window),
# takes an offscreen screenshot and diffs it island by island against the NixOS capture.
#   cargo build -p noren && scripts/visual-diff/run.sh
# The reference was taken at a 1.75 scale with its screen edge at (6, 3): noren's 2× render is
# scaled by 0.875 and placed at the islands' edges. Rows 0–3 and 93–95 of the capture are screen
# edges, and the tray (a live app's icon here) is left out of the right island.
set -eu
cd "$(dirname "$0")/../.."
noren=${NOREN:-target/debug/noren}
ref=docs/parity/reference/nixos-waybar-bar.png
d=$(mktemp -d)
trap 'kill $fake $bar 2>/dev/null; wait 2>/dev/null; rm -rf "$d"' EXIT
python3 -I scripts/visual-diff/fake_niri.py "$d/niri.sock" & fake=$!
sleep 1
# layer bottom: the bar stays behind windows; the screenshot is drawn offscreen anyway.
NIRI_SOCKET="$d/niri.sock" NOREN_SOCKET="$d/noren.sock" NOREN_APPEARANCE=dark NOREN_LOG=error \
  "$noren" -c scripts/visual-diff/config.jsonc -s docs/parity/reference/waybar-style.css >/dev/null 2>&1 & bar=$!
sleep 4
NOREN_SOCKET="$d/noren.sock" "$noren" msg screenshot "$d/noren.png"
out=${OUT:-target/visual-diff}
mkdir -p "$out"
# Island left edges: reference 29 / 1243 / 2091 px; noren's at 0 / 693 / 1213 pt (× 1.75).
diff() { xcrun swift scripts/visual-diff/diff.swift "$ref" "$d/noren.png" "$2" 17 "$out/$1-diff.png" "$out/$1-overlay.png" 0.875 "$3" "$4" 4 92 | tail -1 | sed "s/^/$1: /"; }
diff left 29 20 190
diff center 30 1235 1355
diff right -32 2085 2500
diff bar 29 6 2576
echo "diff maps and overlays (red: waybar, cyan: noren) in $out"
