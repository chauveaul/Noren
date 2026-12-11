Works as in waybar: `exec` runs through your login shell's environment (`PATH` from
`zsh -l`), `return-type: json` reads `text`, `tooltip`, `class`, `alt` and `percentage`.
Two macOS stand-ins: `signal: N` is triggered by `noren msg signal N` (macOS has no
`SIGRTMIN`), and `noren msg set custom/<name> '<json>'` pushes output without a script.
[Recipes](../recipes.md) has ready-made scripts.
