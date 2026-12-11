#!/usr/bin/env python3
"""Writes the palette themes in themes/ (NORE-520) from one template: a dark palette, and the
light one inside `@media (prefers-color-scheme: light)`. The hand-written themes (noren-mono,
native, minimal) aren't touched.   python3 scripts/gen-themes.py"""
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

# name, title, (dark flavour, palette), (light flavour, palette)
# Palette keys: base crust surface overlay subtext text accent c2 c3 c4 c5 c6 green yellow red
PALETTES = [
    ("catppuccin", "Catppuccin",
     ("Mocha", dict(base="#1e1e2e", crust="#11111b", surface="#313244", overlay="#6c7086", subtext="#a6adc8",
                    text="#cdd6f4", accent="#cba6f7", c2="#89b4fa", c3="#89dceb", c4="#fab387", c5="#94e2d5",
                    c6="#f5c2e7", green="#a6e3a1", yellow="#f9e2af", red="#f38ba8")),
     ("Latte", dict(base="#eff1f5", crust="#dce0e8", surface="#ccd0da", overlay="#9ca0b0", subtext="#6c6f85",
                    text="#4c4f69", accent="#8839ef", c2="#1e66f5", c3="#04a5e5", c4="#fe640b", c5="#179299",
                    c6="#ea76cb", green="#40a02b", yellow="#df8e1d", red="#d20f39"))),
    ("gruvbox", "Gruvbox",
     ("dark", dict(base="#282828", crust="#1d2021", surface="#3c3836", overlay="#928374", subtext="#a89984",
                   text="#ebdbb2", accent="#fabd2f", c2="#83a598", c3="#8ec07c", c4="#fe8019", c5="#d3869b",
                   c6="#83a598", green="#b8bb26", yellow="#fabd2f", red="#fb4934")),
     ("light", dict(base="#fbf1c7", crust="#ebdbb2", surface="#d5c4a1", overlay="#928374", subtext="#7c6f64",
                    text="#3c3836", accent="#b57614", c2="#076678", c3="#427b58", c4="#af3a03", c5="#8f3f71",
                    c6="#076678", green="#79740e", yellow="#b57614", red="#9d0006"))),
    ("nord", "Nord",
     ("Polar Night", dict(base="#2e3440", crust="#242933", surface="#3b4252", overlay="#4c566a", subtext="#d8dee9",
                          text="#eceff4", accent="#88c0d0", c2="#81a1c1", c3="#8fbcbb", c4="#d08770", c5="#b48ead",
                          c6="#5e81ac", green="#a3be8c", yellow="#ebcb8b", red="#bf616a")),
     ("Snow Storm", dict(base="#eceff4", crust="#d8dee9", surface="#e5e9f0", overlay="#7b88a1", subtext="#4c566a",
                         text="#2e3440", accent="#5e81ac", c2="#5e81ac", c3="#4c8a89", c4="#b45f3c", c5="#8f6a8a",
                         c6="#5e81ac", green="#6a8a4f", yellow="#a8822c", red="#bf616a"))),
    ("tokyonight", "Tokyo Night",
     ("Night", dict(base="#1a1b26", crust="#16161e", surface="#292e42", overlay="#565f89", subtext="#a9b1d6",
                    text="#c0caf5", accent="#7aa2f7", c2="#7dcfff", c3="#73daca", c4="#ff9e64", c5="#bb9af7",
                    c6="#7aa2f7", green="#9ece6a", yellow="#e0af68", red="#f7768e")),
     ("Day", dict(base="#e1e2e7", crust="#d0d5e3", surface="#c4c8da", overlay="#848cb5", subtext="#6172b0",
                  text="#3760bf", accent="#2e7de9", c2="#007197", c3="#118c74", c4="#b15c00", c5="#9854f1",
                  c6="#2e7de9", green="#587539", yellow="#8c6c3e", red="#f52a65"))),
]

RULES = """window#waybar {{ background: transparent; color: {text}; }}
.module {{ background-color: {base}; color: {text}; }}
#workspaces button {{ color: {subtext}; }}
#workspaces button:hover {{ background-color: {surface}; color: {text}; }}
#workspaces button.focused,
#workspaces button.active {{ background-color: {accent}; color: {crust}; }}
#workspaces button.urgent {{ background-color: {red}; color: {crust}; }}
#window, #mpris.paused, #mpris.stopped {{ color: {subtext}; }}
#clock {{ color: {accent}; }}
#pulseaudio {{ color: {c2}; }}
#network {{ color: {c3}; }}
#cpu {{ color: {c4}; }}
#memory {{ color: {c5}; }}
#mpris {{ color: {c6}; }}
#battery, #battery.charging {{ color: {green}; }}
#pulseaudio.muted {{ color: {overlay}; }}
#network.disconnected, #cpu.critical {{ color: {red}; }}
#cpu.warning, #memory.warning, #battery.warning {{ color: {yellow}; }}
#battery.critical:not(.charging) {{ background-color: {red}; color: {crust}; }}
.no-permission {{ color: {yellow}; }}
tooltip {{ background-color: {crust}; border: 1px solid {surface}; }}
tooltip label {{ color: {text}; }}
"""

LAYOUT = """* {
    font-family: "JetBrainsMono Nerd Font", "SF Pro Text", monospace;
    font-size: 13px;
    min-height: 0;
}

.modules-left, .modules-center, .modules-right { margin: 6px 8px 0 8px; }
.module {
    padding: 0 10px;
    margin: 0 3px;
    border-radius: 10px;
    -noren-corner-curve: continuous;
}
#workspaces { padding: 0 3px; }
#workspaces button {
    padding: 0 7px;
    margin: 3px 1px;
    border-radius: 7px;
    transition: background-color 150ms ease;
}
#clock { font-weight: bold; }
#tray { padding: 0 6px; }
tooltip { border-radius: 10px; }
tooltip label { padding: 4px; }
"""


def indent(css):
    return "".join(f"    {l}\n" if l else "\n" for l in css.splitlines())


for name, title, (dark_name, dark), (light_name, light) in PALETTES:
    css = (f"/* {title} for noren (NORE-520): {dark_name} in dark mode, {light_name} in light mode.\n"
           f" * `noren theme apply {name}`, or copy it as style.css. Generated by scripts/gen-themes.py. */\n\n"
           + LAYOUT + "\n" + RULES.format(**dark)
           + "\n@media (prefers-color-scheme: light) {\n" + indent(RULES.format(**light)) + "}\n")
    (ROOT / "themes" / f"{name}.css").write_text(css)
    print(f"themes/{name}.css")
