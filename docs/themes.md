# Themes

noren ships these style sheets. Try one with `noren theme apply <name>`: it writes
`style.css` next to your config (keeping the old one as `style.css.bak`), and the running bar
reloads it. `noren theme print <name>` prints it, to start your own.

Every theme follows light and dark mode. The screenshots are drawn offscreen on a plain
background, so the system blur behind the translucent ones (default, native, noren-mono)
doesn't show; on your desktop it does. Fonts: the pill themes and noren-mono prefer
JetBrainsMono Nerd Font (`brew install --cask font-jetbrains-mono-nerd-font`).

## default

The system's look: vibrancy, its colors and accent, light and dark.

![default, dark](themes/default-dark.png)

![default, light](themes/default-light.png)

## native

Like macOS's menu bar: one vibrant strip, menu-style highlights.

![native, dark](themes/native-dark.png)

![native, light](themes/native-light.png)

## noren-mono

Monochrome blurred islands, after the NixOS waybar it came from.

![noren-mono, dark](themes/noren-mono-dark.png)

![noren-mono, light](themes/noren-mono-light.png)

## minimal

Text on nothing: no backgrounds, dim when inactive.

![minimal, dark](themes/minimal-dark.png)

![minimal, light](themes/minimal-light.png)

## catppuccin

Catppuccin pills: Mocha in dark mode, Latte in light.

![catppuccin, dark](themes/catppuccin-dark.png)

![catppuccin, light](themes/catppuccin-light.png)

## gruvbox

Gruvbox pills, dark and light.

![gruvbox, dark](themes/gruvbox-dark.png)

![gruvbox, light](themes/gruvbox-light.png)

## nord

Nord pills: Polar Night in dark mode, Snow Storm in light.

![nord, dark](themes/nord-dark.png)

![nord, light](themes/nord-light.png)

## tokyonight

Tokyo Night pills: Night in dark mode, Day in light.

![tokyonight, dark](themes/tokyonight-dark.png)

![tokyonight, light](themes/tokyonight-light.png)

## Make your own

Start from the closest theme, change the colors, and keep it as `~/.config/noren/style.css`.
[Styling](styling.md) explains the node tree and what CSS noren draws; `noren msg inspect`
shows the live tree. A theme for others: open a pull request adding `themes/<name>.css`
(`scripts/gallery.sh` renders its screenshots).
