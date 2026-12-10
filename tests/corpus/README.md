# waybar config corpus (NORE-25)

54 real `config` + `style.css` pairs: waybar 0.16.0's own default, plus 53 public dotfiles repos
covering sway, Hyprland, niri, river and themed bars (dracula, Windows-10, Catppuccin, Tokyo Night,
pywal/matugen-generated themes). The 23 added in M5 (NORE-475) are the most-starred `waybar`
topic repos with a `waybar/config` that's a real file (repos whose config is a symlink are left
out). `scripts/corpus-report.py` writes the compatibility report, `docs/testing/corpus-report.md`.
`manifest.tsv` pins every entry to a commit, so the corpus never changes under us.

```sh
scripts/fetch-corpus.sh        # → tests/corpus/files/<id>/{config,style.css} (gitignored)
```

The files are not committed: most dotfiles repos have no license (column 6 of the manifest), so
we fetch them for local testing rather than redistributing them. Tests that use the corpus skip
when `tests/corpus/files/` is missing. Once the parsers land (M1), CI gets a job that runs
the fetch script first.

## What it's for

- **Config parser (M1):** every file must load with zero errors. Watch out for the jsoncpp
  quirks waybar accepts (`Json::CharReaderBuilder` defaults): `//` and `/* */` comments,
  trailing commas, **trailing data after the root value** (`RoastBeefer00__nix-home`), and
  `\x` escapes (rewritten to `\u00` before parsing). `theopn__haunted-tiles` has a missing
  comma between two members, which jsoncpp rejects too, so waybar can't load it either. It's
  the expected-error case (`crates/noren-config/tests/corpus.rs`).
- **CSS parser (M1/M2):** every `style.css` must parse with only "unsupported property" warnings
  listed in ADR-002.
- **Parity priorities:** the table below shows which modules real configs actually use. It sets
  the order of the M2/M3 module work, and it shows that the ❌ rows are almost all compositor
  workspaces/windows, which on macOS map to `niri/*` (makiwm) or `aerospace/*` / `yabai/*`.

## Module usage (configs using each module, at the pinned commits)

| Module | Configs using it | Status |
|---|---|---|
| `clock` | 26 | ✅ |
| `custom/<name>` | 23 | ✅ |
| `battery` | 23 | 🔁 |
| `tray` | 23 | 🔁 |
| `pulseaudio` | 22 | 🔁 |
| `memory` | 17 | 🔁 |
| `network` | 17 | 🔁 |
| `cpu` | 15 | 🔁 |
| `sway/workspaces` | 11 | ❌ |
| `hyprland/workspaces` | 10 | ❌ |
| `backlight` | 9 | 🔁 |
| `sway/mode` | 8 | ❌ |
| `temperature` | 7 | 🔁 |
| `sway/language` | 6 | ❌ |
| `idle_inhibitor` | 6 | 🔁 |
| `sway/window` | 6 | ❌ |
| `hyprland/window` | 6 | ❌ |
| `disk` | 5 | 🔁 |
| `niri/workspaces` | 5 | ✅ |
| `mpd` | 4 | ✅ |
| `wireplumber` | 4 | 🔁 |
| `keyboard-state` | 3 | 🔁 |
| `power-profiles-daemon` | 3 | 🔁 |
| `niri/window` | 3 | ✅ |
| `hyprland/language` | 3 | ❌ |
| `wlr/taskbar` | 3 | ❌ |
| `sway/scratchpad` | 2 | ❌ |
| `group/<name>` | 2 | ✅ |
| `bluetooth` | 2 | 🔁 |
| `wlr/workspaces` | 2 | ❓ not a waybar 0.16 module |
| `upower` | 2 | 🔁 |
| `ext/workspaces` | 1 | ❌ |
| `river/tags` | 1 | ❌ |
| `mpris` | 1 | 🔁 |
| `privacy` | 1 | 🔁 |
| `hyprland/submap` | 1 | ❌ |
| `cava` | 1 | 🔁 |
| `image` | 1 | ✅ |

Regenerate this table after changing the manifest (the snippet lives in the NORE-25 comment);
statuses come from `docs/parity/inventory.json`.

## Adding a config

Append a line to `manifest.tsv`: id (`owner__repo`), repo, **full commit SHA**, config path,
style path or `-`, and SPDX license or `none`. Prefer configs that use modules or CSS the
corpus doesn't cover yet.
