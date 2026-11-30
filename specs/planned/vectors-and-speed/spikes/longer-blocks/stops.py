#!/usr/bin/env -S uv run --no-project --script
"""Feature 10's spike, the stops and interrupts (longer-blocks.md): evidence, not a tool of x.

  stops.py run RUNNERS ELF_DIR OUT    steps-<variant> and irq-<variant> on the gate's ELFs, a stop every N cycles:
                                      N = 0 (none), 100, 1000, 4000 on all 20, N = 1 on the four of DETAIL;
                                      perf's instructions:u of the whole process; OUT/stops.json
  stops.py report OUT                 the tables, as Markdown

`today` has no counters of its own: its blocks are v0's, the study's build with no branch gone across, whose block
counts, entries, and patches are compared with today's. The guest cycles of every variant are compared too.
"""
import collections, json, pathlib, re, subprocess, sys

sys.dont_write_bytecode = True
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[5] / "tools/bench"))
import core  # noqa: E402

VARIANTS = ("today", "v0", "v2", "v3")
DETAIL = ("coremark", "nsichneu", "aha-mont64", "st")
NS = (0, 1, 100, 1000, 4000)


def run(runners, elf_dir, out):
    runners, out = pathlib.Path(runners).resolve(), pathlib.Path(out)
    out.mkdir(parents=True, exist_ok=True)
    data, (perf, _) = [], core.find_perf()
    for elf in sorted(pathlib.Path(elf_dir).glob("*.elf")):
        for kind in ("steps", "irq"):
            for n in NS:
                if n == 1 and elf.stem not in DETAIL:
                    continue
                for v in VARIANTS:
                    r = subprocess.run([*perf, "stat", "-x,", "-e", "instructions:u", runners / f"{kind}-{v}", elf, str(n)],
                                       stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=900, check=True)
                    row = {k: int(x) for k, x in re.findall(r"(\w+) (\d+)", r.stdout)}
                    row.update(elf=elf.stem, kind=kind, variant=v, n=n,
                               host=int(r.stderr.strip().splitlines()[-1].split(",")[0]))
                    data.append(row)
        print(elf.stem, flush=True)
    (out / "stops.json").write_text(json.dumps(data))


def report(out):
    data = json.loads((pathlib.Path(out) / "stops.json").read_text())
    at = {(r["elf"], r["kind"], r["n"], r["variant"]): r for r in data}
    elfs = sorted({r["elf"] for r in data})
    for key in ("cycles", "stops"):
        differ = [k[:3] for k in at if k[3] == "today" and len({at[(*k[:3], v)][key] for v in VARIANTS}) != 1]
        print(f"Runs whose guest {key} differ between the variants: {differ or 'none'}.")
    differ = [k[:3] for k in at if k[3] == "today" and any(at[k][f] != at[(*k[:3], "v0")][f] for f in ("blocks", "entries", "patches"))]
    print(f"Runs whose blocks, entries, or patches differ between today and v0: {differ or 'none'}.\n")
    for kind in ("steps", "irq"):
        for group, ns in (("all 20", elfs), *((d, [d]) for d in DETAIL)):
            print(f"### {kind}, {group}\n")
            print("| N | variant | stops | blocks compiled (over N = 0), without those of one stop | of one stop | per stop, all "
                  "compiles | resumes found | not found | not found per stop | host instructions a stop over N = 0 | host "
                  "instructions against today |\n" + "|---" * 11 + "|")
            for n in NS[1:]:
                if n == 1 and group == "all 20":
                    continue
                for v in VARIANTS[1:]:
                    s, z, t = collections.Counter(), collections.Counter(), collections.Counter()
                    for e in ns:
                        for c, (nn, vv) in ((s, (n, v)), (z, (0, v)), (t, (n, "today"))):
                            r = at[e, kind, nn, vv]
                            c.update({k: r[k] for k in r if isinstance(r[k], int)})
                    stops = s["stops"]
                    kept, kept0 = s["blocks"] - s["once"], z["blocks"] - z["once"]
                    print(f"| {n} | {v} | {stops:,} | {kept:,} ({kept - kept0:+,}) | {s['once']:,} | "
                          f"{(s['blocks'] - z['blocks']) / stops:.4f} | {s['resumes']:,} | {s['lost']:,} | "
                          f"{s['lost'] / stops:.4f} | {(s['host'] - z['host']) / stops:,.0f} | "
                          f"{100 * (s['host'] / t['host'] - 1):+.2f} % |")
            print()


if __name__ == "__main__":
    match sys.argv[1:]:
        case ["run", runners, elfs, out]:
            run(runners, elfs, out)
        case ["report", out]:
            report(out)
        case _:
            sys.exit(__doc__)
