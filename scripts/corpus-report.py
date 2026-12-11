#!/usr/bin/env python3
"""Compatibility report over the waybar corpus (NORE-475): runs `noren validate` on every
fetched config and writes docs/testing/corpus-report.md.

    scripts/fetch-corpus.sh && cargo build -p noren && python3 scripts/corpus-report.py
"""
import json
import re
import subprocess
import sys
from collections import Counter
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
FILES = ROOT / "tests/corpus/files"
NOREN = ROOT / "target/debug/noren"
OUT = ROOT / "docs/testing/corpus-report.md"
# Configs waybar can't load either (the config corpus test's BROKEN list).
BROKEN = {"theopn__haunted-tiles": "missing `,` between two members; waybar rejects it too"}
GTK_REJECTS = ("unsupported selector syntax near Number", "a gradient needs at least two color stops")


def jsonc(src):
    """Comments, trailing commas and trailing data away; enough to list the modules."""
    out, i, n, in_str = [], 0, len(src), False
    while i < n:
        c = src[i]
        if in_str:
            out.append(c)
            if c == "\\" and i + 1 < n:
                out.append(src[i + 1])
                i += 1
            elif c == '"':
                in_str = False
        elif c == '"':
            in_str = True
            out.append(c)
        elif src.startswith("//", i):
            while i < n and src[i] != "\n":
                i += 1
            continue
        elif src.startswith("/*", i):
            j = src.find("*/", i + 2)
            i = n if j < 0 else j + 2
            continue
        else:
            out.append(c)
        i += 1
    text = re.sub(r",(\s*[}\]])", r"\1", "".join(out))
    return json.JSONDecoder().raw_decode(text.strip())[0]


def modules(cfg):
    bars = cfg if isinstance(cfg, list) else [cfg]
    found = set()
    for bar in bars:
        if not isinstance(bar, dict):
            continue
        queue = [bar.get(k, []) for k in ("modules-left", "modules-center", "modules-right")]
        while queue:
            lst = queue.pop()
            for m in lst if isinstance(lst, list) else []:
                if isinstance(m, str) and m not in found:
                    found.add(m)
                    g = bar.get(m)
                    if m.startswith("group/") and isinstance(g, dict):
                        queue.append(g.get("modules", []))
    return {m.split("#")[0] for m in found}


def main():
    if not FILES.is_dir():
        sys.exit("corpus not fetched: scripts/fetch-corpus.sh")
    if not NOREN.exists():
        sys.exit("build noren first: cargo build -p noren")
    rows, unavailable, unknown, used = [], Counter(), Counter(), Counter()
    totals = Counter()
    for d in sorted(FILES.iterdir()):
        cfg_path = d / "config"
        if not cfg_path.is_file():
            continue
        try:
            mods = modules(jsonc(cfg_path.read_text(errors="replace")))
        except ValueError:
            mods = set()
        res = subprocess.run([str(NOREN), "validate", str(cfg_path)], capture_output=True, text=True)
        lines = (res.stdout + res.stderr).splitlines()
        cfg_err = cfg_warn = css_err = css_warn = 0
        na, unk = set(), set()
        for l in lines:
            css = ".css" in l.split(": ")[0]
            m = re.search(r"`([^`]+)` isn't available on macOS", l)
            if m:
                na.add(m.group(1).split("#")[0])
            m = re.search(r"unknown module type `([^`]+)`", l)
            if m:
                unk.add(m.group(1).split("#")[0])
            if ": error:" in l or l.startswith("error"):
                if css:
                    if "cannot @import" not in l and not any(g in l for g in GTK_REJECTS):
                        css_err += 1
                else:
                    cfg_err += 1
            elif ": warning:" in l or l.startswith("warning"):
                if css:
                    css_warn += 1
                else:
                    cfg_warn += 1
        note = BROKEN.get(d.name, "")
        if any("include skipped" in l for l in lines) and not mods:
            note = "only `include`s files outside the fetched config"
        if d.name in BROKEN:
            cfg_err = 0
        ok = mods - na - unk
        # The same config after `noren migrate` (no notch: the layout stays as written).
        mig = subprocess.run([str(NOREN), "migrate", str(cfg_path), "--dry-run", "--no-notch"],
                             capture_output=True, text=True)
        migrated_ok = len(ok)
        if mig.returncode == 0:
            try:
                mmods = modules(jsonc(mig.stdout))
            except ValueError:
                mmods = set()
            tmp = ROOT / "target/corpus-migrated.jsonc"
            tmp.write_text(mig.stdout)
            v = subprocess.run([str(NOREN), "validate", str(tmp)], capture_output=True, text=True)
            gone = set()
            for l in (v.stdout + v.stderr).splitlines():
                for pat in (r"`([^`]+)` isn't available on macOS", r"unknown module type `([^`]+)`"):
                    mm = re.search(pat, l)
                    if mm:
                        gone.add(mm.group(1).split("#")[0])
            migrated_ok = len(mmods - gone)
        totals.update(migrated=migrated_ok)
        used.update(mods)
        unavailable.update(na)
        unknown.update(unk)
        totals.update(configs=1, modules=len(mods), ok=len(ok), cfg_err=cfg_err, css_err=css_err)
        rows.append((d.name, len(mods), len(ok), sorted(na | unk), cfg_err, cfg_warn, css_err, css_warn, note))

    md = ["# waybar corpus compatibility report (NORE-475)", "",
          "Generated by `scripts/corpus-report.py` from the configs in `tests/corpus/manifest.tsv`",
          "(pinned public dotfiles; fetched, not committed). *Runs on macOS* counts the module types",
          "noren has and that work on macOS; the rest are compositor modules (sway/Hyprland/river)",
          "with a `niri/*`, `aerospace/*` or `yabai/*` counterpart, or Linux-only ones.", "",
          f"**{totals['configs']} configs**: {totals['ok']} of {totals['modules']} module uses run on macOS "
          f"({100 * totals['ok'] / max(totals['modules'], 1):.0f} %), "
          f"{totals['migrated']} after `noren migrate` ({100 * totals['migrated'] / max(totals['modules'], 1):.0f} %); {totals['cfg_err']} config errors, "
          f"{totals['css_err']} style errors (missing `@import`ed theme files and rules GTK rejects too "
          "aren't counted).", "",
          "| Config | Modules | Run on macOS | Not on macOS | Config errors / warnings | Style errors / warnings | Note |",
          "|---|---:|---:|---|---:|---:|---|"]
    for name, n, ok, missing, ce, cw, se, sw, note in rows:
        miss = ", ".join(f"`{m}`" for m in missing) or "–"
        md.append(f"| {name} | {n} | {ok} | {miss} | {ce} / {cw} | {se} / {sw} | {note} |")
    md += ["", "## Modules not on macOS, by configs using them", "",
           "| Module | Configs | Why |", "|---|---:|---|"]
    for m, c in (unavailable + unknown).most_common():
        why = "compositor or Linux-only; see docs/window-managers.md" if m in unavailable else "unknown to noren"
        md.append(f"| `{m}` | {c} | {why} |")
    md += ["", "## Most used modules", "", "| Module | Configs |", "|---|---:|"]
    for m, c in used.most_common(25):
        md.append(f"| `{m}` | {c} |")
    OUT.parent.mkdir(parents=True, exist_ok=True)
    OUT.write_text("\n".join(md) + "\n")
    print(f"wrote {OUT.relative_to(ROOT)}: {totals['configs']} configs, "
          f"{totals['ok']}/{totals['modules']} module uses on macOS, "
          f"{totals['cfg_err']} config errors, {totals['css_err']} style errors")
    return 1 if totals["cfg_err"] or totals["css_err"] else 0


if __name__ == "__main__":
    sys.exit(main())
