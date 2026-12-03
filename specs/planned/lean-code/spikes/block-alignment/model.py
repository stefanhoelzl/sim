"""model.py DIR CYCLES VARIANT...: the modeled L1-I misses of the generated code (cg.py's `i1_gen`) per benchmark of
DIR/<bench>/log.txt, today and each VARIANT at the shifts 0, 16, 32, 48, the arena bytes at shift 0 (the map's `arena`
line, less the stubs and the shift: the blocks with their padding), and the loss rule of placement.md, with the A/A and
the ipc of CYCLES (lean-code/cycles.txt). A VARIANT `name:0` has shift 0 alone."""
import ast, pathlib, re, sys

d, cyc = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2]).read_text()
W = 1.72
SHIFTS = ("0", "16", "32", "48")
aa, ipc = {}, {}
for line in cyc.splitlines():
    if m := re.match(r"(\S+)\s+\d+M ipc ([\d.]+) \| base2 cyc\s+([-+][\d.]+)%", line):
        ipc[m[1]], aa[m[1]] = float(m[2]), max(abs(float(m[3])), 0.05)
variants = [v.split(":") for v in sys.argv[3:]]


def arena(b, run):
    """The bytes from the arena's start to its next free byte; with a second area (variant 4's map line `bytes`, the
    first area's and the second's), their sum."""
    lines = (d / b / run / "map").read_text().splitlines()
    if split := [x.split() for x in lines if x.startswith("bytes ")]:
        return int(split[0][1]) + int(split[0][2])
    for x in lines:
        if x.startswith("arena"):
            _, lo, hi = x.split()
            return int(hi, 16) - int(lo, 16)


def stubs(b):
    """The first block's offset at shift 0 of today: the stubs and their alignment."""
    m = (d / b / "today_0" / "map").read_text().splitlines()
    lo = next(int(x.split()[1], 16) for x in m if x.startswith("arena"))
    return min(int(x.split()[1], 16) for x in m if x.startswith("block")) - lo


rows, tot, losses = [], {}, {}
benches = sorted(p.name for p in d.iterdir() if (p / "log.txt").exists())
for b in benches:
    r = {}
    for l in (d / b / "log.txt").read_text().splitlines():
        n, rest = l.split(" ", 1)
        r[n] = ast.literal_eval(rest)
    today = [r[f"today_{s}"]["i1_gen"] for s in SHIFTS]
    worst = max(today)
    window = r["today_0"]["ir"] / ipc[b]
    row = {"b": b, "today": today, "aa": aa[b], "window": window}
    for name, *only in [("today",)] + variants:
        shifts = only[0].split(",") if only else SHIFTS
        miss = [r[f"{name}_{s}"]["i1_gen"] for s in shifts]
        lost = [s for s, m in zip(shifts, miss) if m > worst and 100 * W * (m - worst) / window > aa[b]]
        row[name] = miss
        row[name + "_lost"] = lost
        row[name + "_arena"] = arena(b, f"{name}_0") - stubs(b)
        t = tot.setdefault(name, {s: 0 for s in shifts} | {"arena": 0})
        for s, m in zip(shifts, miss):
            t[s] += m
        t["arena"] += row[name + "_arena"]
        if lost and name != "today":
            losses.setdefault(name, []).append(f"{b} (shifts {', '.join(lost)}: {max(miss) - worst:+,} misses, "
                                               f"{100 * W * (max(miss) - worst) / window:.2f} % against A/A {aa[b]:.2f} %)")
    rows.append(row)

pc = lambda a, z: f"{100 * (a / z - 1):+.1f} %" if z else "n/a"  # noqa: E731
print("Misses at shift 0 / the range over the four shifts; the variants against today at the same shift.\n")
head = "| benchmark | today, shift 0 | today, range | " + " | ".join(
    f"{n}: 0 / 16 / 32 / 48" if not o else f"{n}: {o[0]}" for n, *o in variants) + " |"
print(head + "\n" + "|---" * (head.count("|") - 1) + "|")
for row in rows:
    t = row["today"]
    cells = []
    for n, *o in variants:
        shifts = o[0].split(",") if o else SHIFTS
        cells.append(" / ".join(pc(m, t[SHIFTS.index(s)]) for s, m in zip(shifts, row[n]))
                     + (" **loss**" if row[n + "_lost"] else ""))
    print(f"| {row['b']} | {t[0]:,} | {min(t):,} to {max(t):,} | " + " | ".join(cells) + " |")
tt = tot["today"]
cells = []
for n, *o in variants:
    shifts = o[0].split(",") if o else SHIFTS
    cells.append(" / ".join(pc(tot[n][s], tt[s]) for s in shifts))
print(f"| all 20 | {tt['0']:,} | {min(tt[s] for s in SHIFTS):,} to {max(tt[s] for s in SHIFTS):,} | "
      + " | ".join(cells) + " |")
print("\nArena bytes of the blocks with their padding, shift 0:\n")
head = "| benchmark | today | " + " | ".join(n for n, *_ in variants) + " |"
print(head + "\n" + "|---" * (head.count("|") - 1) + "|")
for row in rows:
    z = row["today_arena"]
    print(f"| {row['b']} | {z:,} | " + " | ".join(pc(row[n + '_arena'], z) for n, *_ in variants) + " |")
z = tot["today"]["arena"]
print(f"| all 20 | {z:,} | " + " | ".join(pc(tot[n]["arena"], z) for n, *_ in variants) + " |")
print("\nLosses by the rule:")
for n, *_ in variants:
    print(f"- {n}: " + ("; ".join(losses[n]) if n in losses else "none"))
