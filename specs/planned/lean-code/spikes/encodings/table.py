"""table.py COUNT_JSON [TOP]: the count's tables: totals, per form (the clean build), per emitter site and form (the
marker build), per benchmark."""
import collections, json, sys

data = json.load(open(sys.argv[1]))
top = int(sys.argv[2]) if len(sys.argv) > 2 else 40


def fmt(n):
    return f"{n:,}".replace(",", " ")


def totals(run):
    t = collections.Counter()
    for stem, d in data[run].items():
        t.update(d["totals"])
    return t


def rows(run, key):
    c = collections.defaultdict(collections.Counter)
    for stem, d in data[run].items():
        for site, f, kind, what, v in d["rows"]:
            c[key(site, f, kind)][what] += v
    return c


base = totals("base")
print("The 20 gate windows, the generated code of the block map (the clean build):")
print(f"  executed instructions               {fmt(base["insns"]):>15}  (callgrind at the blocks' addresses: {fmt(base["raw"])})")
print(f"  executed code bytes                 {fmt(base['bytes']):>15}")
print(f"  instructions in the blocks          {fmt(base['static']):>15}, {fmt(base['static_bytes'])} bytes")
print(f"  executed with a redundant byte      {fmt(base['red_insns']):>15}  ({100 * base['red_insns'] / base['insns']:.1f} % of the instructions)")
print(f"  executed redundant bytes            {fmt(base['red_bytes']):>15}  ({100 * base['red_bytes'] / base['bytes']:.1f} % of the executed bytes)")
print(f"    REX 40                            {fmt(base['rex']):>15}")
print(f"    SIB without index                 {fmt(base['sib']):>15}")
print(f"    zero 8-bit displacement           {fmt(base['disp']):>15}")
print(f"  in the blocks: {fmt(base['red_static'])} instructions with {fmt(base['red_static_bytes'])} redundant bytes "
      f"({100 * base['red_static_bytes'] / base['static_bytes']:.1f} % of the code bytes)")
if "marked" in data:
    m = totals("marked")
    print(f"  the marker build, whose code is the clean build's: {fmt(m['insns'])} executed, {fmt(m['red_bytes'])} redundant bytes")
print()

print("Per form (the clean build), by executed redundant bytes:")
by_form = rows("base", lambda s, f, k: (f, k))
tot = base["red_bytes"]
acc = 0
print(f"  {'form':38} {'kind':14} {'executed':>13} {'bytes':>13} {'share':>7} {'cum.':>7} {'static':>7}")
for (f, k), v in sorted(by_form.items(), key=lambda kv: -kv[1]["bytes"])[:top]:
    acc += v["bytes"]
    print(f"  {f:38} {k:14} {fmt(v['exec']):>13} {fmt(v['bytes']):>13} {100 * v['bytes'] / tot:6.2f}% {100 * acc / tot:6.2f}% {v['static']:7}")
print()

if "marked" in data:
    mt = totals("marked")["red_bytes"]
    print("Per emitter site and form (the marker build), by executed redundant bytes:")
    by_site = rows("marked", lambda s, f, k: (s, f, k))
    acc = 0
    print(f"  {'site':52} {'form':34} {'kind':12} {'bytes':>12} {'share':>7} {'cum.':>7}")
    for (s, f, k), v in sorted(by_site.items(), key=lambda kv: -kv[1]["bytes"])[:top]:
        acc += v["bytes"]
        print(f"  {s:52} {f:34} {k:12} {fmt(v['bytes']):>12} {100 * v['bytes'] / mt:6.2f}% {100 * acc / mt:6.2f}%")
    print()
    print("Per emitter site, all forms:")
    by = rows("marked", lambda s, f, k: s)
    acc = 0
    for s, v in sorted(by.items(), key=lambda kv: -kv[1]["bytes"])[:top]:
        acc += v["bytes"]
        print(f"  {s:60} {fmt(v['bytes']):>12} {100 * v['bytes'] / mt:6.2f}% {100 * acc / mt:6.2f}%")
    print()

print("Per benchmark (the clean build):")
print(f"  {'benchmark':16} {'executed':>14} {'redundant bytes':>16} {'of the bytes':>12}")
for stem, d in sorted(data["base"].items()):
    t = d["totals"]
    print(f"  {stem:16} {fmt(t['insns']):>14} {fmt(t['red_bytes']):>16} {100 * t['red_bytes'] / t['bytes']:11.1f}%")
