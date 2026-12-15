"""Survey peripheral address windows from CMSIS SVD files.

Usage: survey.py REPO_DIR FILES_TXT OUT_JSON
FILES_TXT lines: family|chip|relative path
"""
import json
import sys

from defusedxml import ElementTree as ET

PPB_LO, PPB_HI = 0xE000_0000, 0xE010_0000
TOP = 1 << 32


def num(s):
    s = s.strip().lower()
    if s.startswith("0x"):
        return int(s[2:].replace("_", ""), 16)
    if s.startswith("#"):
        return int(s[1:].replace("x", "0"), 2)
    return int(s)


def tz(v):
    """Alignment of an edge: largest power of two dividing v (4 GB for 0 or 4 GB)."""
    v %= TOP
    if v == 0:
        return TOP
    return v & -v


def text(el, tag):
    c = el.find(tag)
    return c.text if c is not None and c.text else None


def parse(path):
    root = ET.parse(path).getroot()
    periphs = root.find("peripherals")
    by_name = {}
    order = []
    for p in periphs.findall("peripheral"):
        name = text(p, "name")
        by_name[name] = p
        order.append(p)
    wins = []
    for p in order:
        name = text(p, "name")
        base = num(text(p, "baseAddress"))
        blocks = p.findall("addressBlock")
        src = p
        seen = set()
        while not blocks and src.get("derivedFrom") and src.get("derivedFrom") not in seen:
            seen.add(src.get("derivedFrom"))
            src = by_name.get(src.get("derivedFrom").split(".")[-1])
            if src is None:
                break
            blocks = src.findall("addressBlock")
        exts = []
        for b in blocks:
            off = num(text(b, "offset") or "0")
            size = num(text(b, "size") or "0")
            usage = text(b, "usage") or ""
            if size == 0 or "reserved" in usage:
                continue
            exts.append((off, off + size))
        if not exts:
            continue
        lo = min(e[0] for e in exts)
        hi = max(e[1] for e in exts)
        dim = text(p, "dim")
        insts = [(name, base)]
        if dim:
            inc = num(text(p, "dimIncrement"))
            insts = [(f"{name}[{i}]", base + i * inc) for i in range(num(dim))]
        for n, b in insts:
            wins.append({"name": n, "start": (b + lo) % TOP, "end": min(b + hi, TOP),
                         "blocks": len(exts)})
    # merge exact duplicates (aliases with same range), keep names
    uniq = {}
    for w in wins:
        k = (w["start"], w["end"])
        if k in uniq:
            uniq[k]["name"] += "/" + w["name"]
        else:
            uniq[k] = dict(w)
    return sorted(uniq.values(), key=lambda w: (w["start"], w["end"]))


def slot_view(wins):
    """Estimate the decoded block: extend each window's end to the next boundary of
    its start's alignment (capped at 64 KB) unless that would cross the next window's start."""
    starts = sorted({w["start"] for w in wins})
    out = []
    for w in wins:
        nxt = next((s for s in starts if s > w["start"]), TOP)
        nxt = max(nxt, w["end"])
        best = w["end"]
        a = min(tz(w["start"]), 1 << 16)
        while a >= 1:
            end = ((w["end"] + a - 1) // a) * a
            if end <= nxt:
                best = end
                break
            a //= 2
        out.append(dict(w, end=best, raw_end=w["end"]))
    return out


def stats(wins):
    def worst(w):
        return min(tz(w["start"]), tz(w["end"]))

    out = {}
    for label, ws in (("all", wins), ("noppb", [w for w in wins if not (PPB_LO <= w["start"] < PPB_HI)])):
        nat = min((worst(w) for w in ws), default=TOP)
        b1 = [w for w in ws if worst(w) < 1024]
        b4 = [w for w in ws if worst(w) < 4096]
        subs = {}
        for page in (1024, 4096):
            pages = set()
            for w in ws:
                for e in (w["start"], w["end"]):
                    if e % page:
                        pages.add(e // page)
            subs[page] = len(pages)
        out[label] = {"n": len(ws), "natural": nat, "lt1k": len(b1), "lt4k": len(b4),
                      "sub1k": subs[1024], "sub4k": subs[4096],
                      "below1k": [(w["name"], hex(w["start"]), hex(w["end"] - w["start"]),
                                   hex(w.get("raw_end", w["end"]) - w["start"]), worst(w))
                                  for w in sorted(b1, key=worst)]}
    sizes = {}
    for w in wins:
        s = w["end"] - w["start"]
        bucket = "<1K" if s < 1024 else "1K-4K" if s < 4096 else "4K-64K" if s < 65536 else ">=64K"
        sizes[bucket] = sizes.get(bucket, 0) + 1
    out["sizes"] = sizes
    return out


def main():
    repo, files, outp = sys.argv[1:4]
    res = []
    for line in open(files):
        line = line.strip()
        if not line:
            continue
        fam, chip, rel = line.split("|")
        wins = parse(f"{repo}/{rel}")
        res.append({"family": fam, "chip": chip, "file": rel,
                    "raw": stats(wins), "slot": stats(slot_view(wins)),
                    "windows": [(w["name"], hex(w["start"]), hex(w["end"])) for w in wins]})
    json.dump(res, open(outp, "w"), indent=1)


main()
