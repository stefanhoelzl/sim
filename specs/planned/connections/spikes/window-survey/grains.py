"""The sub-tables of a fixed 1 KB page: per chip, the 1 KB pages that a window edge splits (decoded windows, PPB left
out, as sweep.py estimates them) and each page's grain, the largest power of two dividing its edges.

Usage: grains.py SURVEY_JSON [CHIP,CHIP,...]   (with chips: every fine page of each, with its windows)
"""
import json
import sys

TOP = 1 << 32
PPB = (0xE000_0000, 0xE010_0000)
PAGE = 1024


def tz(v):
    v %= TOP
    return TOP if v == 0 else v & -v


def decoded(ws):
    """sweep.py's estimate of the decoded blocks."""
    ws = [(n, s, e) for n, s, e in ws if not (PPB[0] <= s < PPB[1])]
    out = []
    starts = sorted({s for _, s, _ in ws})
    for n, s, e in ws:
        if (e - s + 1) % 256 == 0:
            e += 1
        nxt = next((x for x in starts if x > s), TOP)
        e2 = nxt if (e > nxt and nxt - s >= 4) else e
        a = min(tz(s), 1 << 16)
        best = e2
        while a >= 1:
            r = -(-e2 // a) * a
            if r <= max(nxt, e2):
                best = r
                break
            a //= 2
        out.append((n, s, best))
    return out


def fine_pages(ws):
    """{page: (grain, windows in it)} for every page holding an edge that is no multiple of PAGE."""
    pages = {}
    for _, s, e in ws:
        for x in (s, e):
            if x % PAGE:
                pages.setdefault(x // PAGE, None)
    out = {}
    for p in pages:
        lo, hi = p * PAGE, (p + 1) * PAGE
        inside = sorted((w for w in ws if w[1] < hi and w[2] > lo), key=lambda w: w[1])
        grain = PAGE
        for _, s, e in inside:
            for x in (s, e):
                if lo < x < hi:
                    grain = min(grain, tz(x))
        out[p] = (grain, inside)
    return out


res = json.load(open(sys.argv[1]))
want = set(sys.argv[2].split(",")) if len(sys.argv) > 2 else None
for r in res:
    if want and r["chip"] not in want:
        continue
    ws = decoded([(n, int(s, 16), int(e, 16)) for n, s, e in r["windows"]])
    pages = fine_pages(ws)
    grains = sorted(g for g, _ in pages.values())
    finest = grains[0] if grains else "-"
    print(f"{r['chip']:14} fine pages {len(pages):3}  finest grain {finest}")
    if want:
        for p in sorted(pages):
            g, inside = pages[p]
            names = ", ".join(f"{n} {s:#010x} +{e - s:#x}" for n, s, e in inside)
            print(f"  {p * PAGE:#010x} grain {g:3}: {names}")
