"""Decoded-block estimate and page-size sweep. Usage: sweep.py survey.json out.json"""
import json, sys
TOP = 1 << 32
PPB = (0xE0000000, 0xE0100000)
def tz(v):
    v %= TOP
    return TOP if v == 0 else v & -v
def decoded(ws):
    ws = [(n, s, e) for n, s, e in ws if not (PPB[0] <= s < PPB[1])]
    out = []
    starts = sorted({s for _, s, _ in ws})
    for n, s, e in ws:
        if (e - s + 1) % 256 == 0:  # size written as 0x...FF / 0x...FFF (end address, not size)
            e += 1
        nxt = next((x for x in starts if x > s), TOP)
        if e > nxt and nxt - s >= 4:
            e2 = nxt  # overlapping the next window: clamp
        else:
            e2 = e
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
def subs(ws, page):
    pages = set()
    for _, s, e in ws:
        for x in (s, e):
            if x % page:
                pages.add(x // page)
    return len(pages)
res = json.load(open(sys.argv[1]))
rows = []
for r in res:
    raw = [(n, int(s, 16), int(e, 16)) for n, s, e in r["windows"]]
    rawn = [w for w in raw if not (PPB[0] <= w[1] < PPB[2 - 1])]
    dec = decoded(raw)
    row = {"chip": r["chip"], "family": r["family"], "file": r["file"]}
    for label, ws in (("raw", rawn), ("dec", dec)):
        row[label] = {str(p): subs(ws, p) for p in (256, 1024, 4096, 16384)}
        row[label + "_fine"] = min(min(tz(s), tz(e)) for _, s, e in ws)
        row[label + "_nat"] = row[label + "_fine"]
        b = sorted(((min(tz(s), tz(e)), n, s, e - s) for n, s, e in ws if min(tz(s), tz(e)) < 1024))
        row[label + "_lt1k"] = len(b)
        row[label + "_worst"] = [(n, hex(s), hex(z), al) for al, n, s, z in b[:3]]
    rows.append(row)
json.dump(rows, open(sys.argv[2], "w"), indent=1)
for row in rows:
    print(f"{row['chip']:13} raw nat={row['raw_nat']:>6} subs={row['raw']} | dec nat={row['dec_nat']:>6} subs={row['dec']} lt1k={row['dec_lt1k']} {row['dec_worst'][:2]}")
