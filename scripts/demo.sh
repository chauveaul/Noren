#!/bin/sh
# Renders docs/assets/demo.mp4 (NORE-532) from slides: title, `noren migrate`, the themes,
# recipes and graphs (screenshots from docs/), install. Needs ffmpeg.
#   scripts/demo.sh
set -eu
cd "$(dirname "$0")/.."
t=$(mktemp -d)
trap 'rm -rf "$t"' EXIT
n=0
slide() { xcrun swift scripts/demo/slide.swift "$t/$(printf '%02d' $n).png" "$@"; n=$((n + 1)); }
slide "noren" "waybar's config and CSS, as a native macOS status bar"
slide "Bring your waybar config" "\$ noren migrate --diff|changed    11  \`hyprland/workspaces\` → \`niri/workspaces\`|changed    40  \`pavucontrol\` → \`noren audio menu\`|changed    41  \`wpctl set-volume … 5%+\` → \`noren audio volume +5%\`|changed    12  this Mac has a notch: modules-center → modules-right|check      11  \`hyprland/submap\` isn't available on macOS"
for th in default catppuccin noren-mono tokyonight native gruvbox; do
  slide "" "\$ noren theme apply $th" "docs/themes/$th-dark.png"
done
slide "" "Light and dark follow the system" "docs/themes/catppuccin-light.png"
slide "Recipes" "weather, VPN, containers, git, pomodoro" "docs/recipes/scripts.png"
slide "" "Focus, Homebrew, Time Machine, makiwm" "docs/recipes/macos.png"
slide "Under 1% CPU" "AppKit + Core Animation · the notch · makiwm, AeroSpace, yabai, Spaces · VoiceOver"
slide "brew install --cask chauveaul/tap/noren" "https://chauveaul.github.io/Noren/"
ffmpeg -loglevel error -y -framerate 1/2.5 -i "$t/%02d.png" \
  -vf "fps=30,format=yuv420p" -c:v libx264 -crf 22 -movflags +faststart docs/assets/demo.mp4
ls -la docs/assets/demo.mp4
