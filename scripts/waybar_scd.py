"""Parser for waybar's scdoc man pages (man/*.scd, man/*.scd.in).

Extracts, per page: the option list (name, type, default, description) from CONFIGURATION-like
sections, format replacements, and CSS selectors from the STYLE section. Used by
scripts/waybar-inventory.py (NORE-19).
"""
import re
from pathlib import Path

OPT_RE = re.compile(r"^\*([A-Za-z0-9_<>#.\-/ ]+?)\*:?\s*\+\+\s*$")
REPL_RE = re.compile(r"^\*\{([^}]*)\}\*:?\s*(.*)$")
SEL_RE = re.compile(r"^\s*-\s+\*(.+?)\*\s*$")


def sections(text):
    out, cur, buf = {}, "_preamble", []
    for line in text.splitlines():
        m = re.match(r"^(#{1,2}) (.+)$", line)
        if m and len(m.group(1)) == 1:
            out[cur] = buf
            cur, buf = m.group(2).strip(), []
        else:
            buf.append(line)
    out[cur] = buf
    return out


def parse_options(lines):
    opts, i = [], 0
    while i < len(lines):
        m = OPT_RE.match(lines[i])
        if not m:
            i += 1
            continue
        name = m.group(1).strip()
        typ, default, desc = "", "", []
        i += 1
        while i < len(lines) and lines[i].startswith("\t"):
            l = lines[i].strip()
            if l.startswith("typeof:"):
                typ = l[len("typeof:"):].replace("++", "").strip()
            elif l.startswith("default:"):
                default = l[len("default:"):].replace("++", "").strip()
            else:
                desc.append(l.replace("++", "").strip())
            i += 1
        opts.append({"name": name, "type": typ, "default": default, "desc": " ".join(desc).strip()})
    return opts


def parse_table(lines):
    """scdoc tables: `|[ *name*` then `:[ type`, `:[ default`, `:[ description` (continuations
    are indented)."""
    rows, cur = [], None
    for l in lines:
        if l.startswith("|[") or l.startswith("|-") or l.startswith("|:"):
            if cur:
                rows.append(cur)
            cur = [l[2:].strip()]
        elif cur is not None and (l.startswith(":[") or l.startswith(":-") or l.startswith(":=") or l.startswith(":]")):
            cur.append(l[2:].strip())
        elif cur is not None and l.startswith("   ") and len(cur) > 1:
            cur[-1] += " " + l.strip()
        elif cur is not None and not l.strip():
            rows.append(cur)
            cur = None
    if cur:
        rows.append(cur)
    opts = []
    for r in rows:
        name = r[0].strip("* ")
        if not name or name.lower() in ("option", "*option*") or name.startswith("*Option"):
            continue
        name = re.sub(r"[*\\]", "", name).strip()
        if not re.match(r"^[A-Za-z0-9_<>#.\-/ ]+$", name):
            continue
        typ = r[1].strip("* ") if len(r) > 1 else ""
        default = r[2] if len(r) > 2 else ""
        desc = r[3] if len(r) > 3 else ""
        opts.append({"name": name, "type": typ, "default": default, "desc": desc})
    return opts


def parse_replacements(lines):
    out = []
    for l in lines:
        m = REPL_RE.match(l.strip())
        if m:
            out.append({"name": "{" + m.group(1) + "}", "desc": m.group(2).strip()})
    return out


def parse_selectors(lines):
    sels = []
    for l in lines:
        m = SEL_RE.match(l)
        if m:
            sels.append(m.group(1).strip())
    return sels


def parse_page(path: Path):
    text = path.read_text()
    secs = sections(text)
    name = path.name.split(".5.scd")[0]
    opts = []
    for k, v in secs.items():
        if k.upper().startswith("CONFIGURATION") or k.upper() in ("BAR CONFIGURATION", "OPTIONS") or "CONFIG" in k.upper():
            opts += parse_options(v)
            opts += parse_table(v)
    repl = []
    for k, v in secs.items():
        if "FORMAT REPLACEMENTS" in k.upper() or k.upper() == "REPLACEMENTS":
            repl += parse_replacements(v)
    style = []
    for k, v in secs.items():
        if k.upper().startswith("STYLE"):
            style += parse_selectors(v)
    desc = " ".join(l.strip() for l in secs.get("DESCRIPTION", []) if l.strip())
    return {"page": name, "description": desc, "options": opts, "replacements": repl, "style": style,
            "sections": [k for k in secs if k != "_preamble"]}
