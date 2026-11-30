#!/usr/bin/env -S uv run --no-project --script
"""Feature 10's spike against its bound's model, item by item (longer-blocks.md): evidence, not a tool of x.

  compare.py guest RUNNERS ELF_DIR OUT               steps-<variant> ELF 0 with SIM_GUEST: the guest addresses of each block
  compare.py report PROFILES SEAM_OUT ELF_DIR OUT    the numbers, as Markdown: PROFILES holds cg-today, cg-v0, cg-v2, cg-v3
                                                     (overhead.py collect), SEAM_OUT the bound's collect, OUT `guest`'s
"""
import collections, importlib.util, os, pathlib, re, subprocess, sys

sys.dont_write_bytecode = True
HERE = pathlib.Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("rules", HERE.parent / "longer-blocks-rules.py")
rules = importlib.util.module_from_spec(spec)
spec.loader.exec_module(rules)
bd, ov = rules.bd, rules.bd.ov

VARIANTS = {"v2": ("d3", "none"), "v3": ("d3", "static")}
TITLE = {"v2": "V2, B and BL", "v3": "V3, and conditionals"}
GROUPS = [*rules.GROUPS]
ITEMS = ("charge", "jump", "stores", "back", "rest")


def guest(runners, elf_dir, out):
    runners, out = pathlib.Path(runners).resolve(), pathlib.Path(out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    for elf in sorted(pathlib.Path(elf_dir).glob("*.elf")):
        for v in ("v0", "v2", "v3"):
            r = subprocess.run([runners / f"steps-{v}", elf, "0"], env={**os.environ, "SIM_GUEST": f"{out}/{elf.stem}.{v}"},
                               stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=600, check=True)
            (out / f"{elf.stem}.{v}.line").write_text(r.stdout)


def measured(profiles, v, name, kind, cache):
    """The phases and the items of the generated code, and the entries of each block, of a run of variant V."""
    out = profiles / f"cg-{v}"
    a, per_block = ov.analyze(out, name, kind, cache)
    prof, bmap = ov.Profile(out / f"{name}.{kind}.cg"), ov.BlockMap(out / f"{name}.{kind}.map")
    pat = a["patterns"]
    m = {"charge": pat.get("budget checks/sub [r15+budget], max", 0) + pat.get("budget checks/js partial", 0),
         "back": pat.get("budget checks/add [r15+budget], max - cost", 0),
         "jump": pat.get("exits/jmp to the next block (chained)", 0),
         "stores": sum(c for k, c in pat.items() if k.startswith("flag stores")),
         "gen": a["phases"]["generated code"]}
    m["rest"] = m["gen"] - m["charge"] - m["back"] - m["jump"] - m["stores"]
    return {"phases": a["phases"], "total": a["total"], "blocks": a["blocks"], "items": m, "cycles": a["cycles"],
            "bytes": bmap.blocks[-1][1] - bmap.blocks[0][0], "cpu_only": a["cpu_only"],
            "entries": {pc: prof.addr.get(start, 0) for start, _, pc, _ in bmap.blocks},
            "order": [pc for _, _, pc, _ in bmap.blocks]}


def model_items(t, t0):
    """The change of each item from today, by the model."""
    d = {k: t[k] - t0[k] for k in ("charge", "jump", "stores", "back")}
    d["rest"] = t["loads"] + t["dropped"] - t0["loads"] - t0["dropped"]
    d["gen"] = t["net"] - t0["net"]
    return d


def end_of(bench, path):
    """How the block of PATH, guest addresses, ends."""
    prog = bench.prog
    last = prog[path[-1]]
    if len(path) == 48:
        return "the cap"
    if last.kind in ("itb",):
        return "a branch in an IT block"
    if last.kind in ("indirect", "end"):
        return "an indirect exit, BKPT"
    if last.kind == "seq":
        return "the next instruction is in the block" if last.next in path else "the next can't be fetched"
    to = last.target if last.kind in ("b", "bl") or bd.static_guess(last) else last.next
    if to == path[0]:
        return "a loop, its head the block's start"
    if to in path:
        return "a loop, its head inside"
    return f"a {'conditional' if last.kind in ('cond', 'cbz') else 'B or BL'} the rule refuses (or no variant goes across)"


def pct(a, b, digits=2):
    return f"{100 * a / b:+.{digits}f} %"


def report(profiles, seam, elf_dir, out):
    profiles, out = pathlib.Path(profiles), pathlib.Path(out)
    names = sorted(p.name.split(".")[0] for p in (profiles / "cg-today").glob("*.whole.cg"))
    cache = {"dir": out}
    benches = [bd.Bench(n, profiles / "cg-today", seam, elf_dir) for n in names]
    print("## The bound's fit, again\n")
    bd.baseline(benches)
    c, size, d = bd.compile_costs(benches)
    by = {b.name: b for b in benches}
    M, T, paths = {}, {}, {}
    same = collections.Counter()
    for b in benches:
        for v in ("today", "v0", "v2", "v3"):
            for run in bd.RUNS:
                M[b.name, v, run] = measured(profiles, v, b.name, run, cache)
        T[b.name, "today"] = bd.Variant(b, False, False).traced()
        for v, cfg in VARIANTS.items():
            o = rules.Ordered(b, *cfg)
            T[b.name, v] = o.run()
            lines = [[int(x, 16) for x in line.split()] for line in (out / f"{b.name}.{v}").read_text().splitlines()]
            paths[b.name, v] = lines
            mine = {p[0]: p for p in lines}
            assert len(mine) == len(lines), (b.name, v)
            same[v, "blocks"] += len(mine)
            for h, p in mine.items():
                f = o.formed.get(h)
                equal = f is not None and [i.pc for i in f.path] == p
                same[v, "equal"] += equal
                if not equal and same[v, "shown"] < 8:
                    same[v, "shown"] += 1
                    print(f"differs: {b.name} {v} {h:x}: {[hex(x) for x in p]} model "
                          f"{[hex(i.pc) for i in f.path] if f else None}", file=sys.stderr)
            same[v, "only the model's"] += len(set(o.executed) - set(mine))
        paths[b.name, "v0"] = [[int(x, 16) for x in line.split()] for line in (out / f"{b.name}.v0").read_text().splitlines()]
        print(b.name, file=sys.stderr, flush=True)
    print("### The blocks\n\n| | compiled | with the model's instructions | only the model's |\n|---|---|---|---|")
    for v in VARIANTS:
        print(f"| {TITLE[v]} | {same[v, 'blocks']:,} | {same[v, 'equal']:,} | {same[v, "only the model's"]:,} |")
    differ = [k for k in M if M[k]["cycles"] != M[k[0], "today", k[2]]["cycles"]]
    print(f"\nGuest cycles that differ from today's, in 20 windows and 20 whole runs: {differ or 'none'}. The generated code of "
          f"v0 differs from today's in: {[k for k in M if k[1] == 'v0' and M[k]['items'] != M[k[0], 'today', k[2]]['items']] or 'nothing'}.\n")

    groups = [*GROUPS, ("all 20", tuple(names))]

    def tot(ns, v, run, f):
        return sum(f(M[n, v, run]) for n in ns)

    def made(v, ns, run):
        comp = disp = look = mark = 0
        for n in ns:
            new, old = T[n, v][run], T[n, "today"][run]
            comp += sum(x * (new[k] - old[k]) for x, k in zip(c, ("blocks", "items", "memory", "exits")))
            disp += d[0] * (new["blocks"] - old["blocks"]) + d[1] * (new["chained"] - old["chained"])
            look += rules.LOOKUP * new["tries"]
            mark += rules.MARK * new["items"]
        return comp, disp, look, mark

    print("### The net, host instructions against today's, measured / the model\n")
    print("| variant | run | " + " | ".join(g for g, _ in groups) + " |\n|---|---|" + "---|" * len(groups))
    for v in VARIANTS:
        for run in bd.RUNS:
            cells = []
            for _, ns in groups:
                base = tot(ns, "today", run, lambda m: m["total"])
                mod = sum(T[n, v][run]["net"] - T[n, "today"][run]["net"] for n in ns) + sum(made(v, ns, run))
                cells.append(f"{pct(tot(ns, v, run, lambda m: m['total']) - base, base)} / {pct(mod, base)}")
            print(f"| {TITLE[v]} | {run} | " + " | ".join(cells) + " |")
        cells = []
        for _, ns in groups:
            base = tot(ns, "today", "window", lambda m: m["total"])
            mod = sum(T[n, v]["window"]["net"] - T[n, "today"]["window"]["net"] for n in ns)
            cells.append(f"{pct(tot(ns, v, 'window', lambda m: m['items']['gen']) - tot(ns, 'today', 'window', lambda m: m['items']['gen']), base)}"
                         f" / {pct(mod, base)}")
        print(f"| {TITLE[v]} | the window's generated code | " + " | ".join(cells) + " |")
    print()
    print("The same against v0, the study's build with no branch gone across (its own cost against today: " +
          "; ".join(f"{run} {pct(tot(names, 'v0', run, lambda m: m['total']) - tot(names, 'today', run, lambda m: m['total']), tot(names, 'today', run, lambda m: m['total']))}"
                    for run in bd.RUNS) + ").\n")

    for run in bd.RUNS:
        print(f"### The {run}'s generated code by item, all 20: the change from today, measured / the model / off\n")
        print("| item | today | " + " | ".join(TITLE[v] for v in VARIANTS) + " |\n|---|---|" + "---|" * len(VARIANTS))
        for k in ("gen", *ITEMS):
            cells = []
            for v in VARIANTS:
                a = tot(names, v, run, lambda m: m["items"][k]) - tot(names, "today", run, lambda m: m["items"][k])
                mod = sum(model_items(T[n, v][run], T[n, "today"][run])[k] for n in names)
                cells.append(f"{a:+,} / {mod:+,.0f} / {a - mod:+,.0f}")
            title = {"gen": "generated code", "charge": "charge and js", "jump": "jumps of direct exits", "stores": "flag stores",
                     "back": "give-backs", "rest": "the rest (model: flag loads, dropped computation)"}[k]
            print(f"| {title} | {tot(names, 'today', run, lambda m: m['items'][k]):,} | " + " | ".join(cells) + " |")
        print()

    print("### Compiling, whole runs, all 20: measured, against today; the model's change / off\n")
    print("| | today | v0 | " + " | ".join(TITLE[v] for v in VARIANTS) + " |\n|---|---|---|" + "---|" * len(VARIANTS))
    ns = names

    def row(name, f, mod=None):
        base = f("today")
        cells = []
        for v in ("v0", *VARIANTS):
            x = f(v)
            cell = f"{x:,.0f} ({pct(x - base, base, 1)})"
            if mod and v in VARIANTS:
                cell += f"; model {mod(v):+,.0f}, off {x - base - mod(v):+,.0f}"
            cells.append(cell)
        print(f"| {name} | {base:,.0f} | " + " | ".join(cells) + " |")
    inst = lambda v: sum(len(p) for n in ns for p in paths[n, "v0" if v == "today" else v])  # noqa: E731
    blocks = lambda v: tot(ns, v, "whole", lambda m: m["blocks"])  # noqa: E731
    comp = lambda v: tot(ns, v, "whole", lambda m: m["phases"]["compiling"])  # noqa: E731
    disp = lambda v: tot(ns, v, "whole", lambda m: m["phases"]["dispatch"])  # noqa: E731
    size_ = lambda v: tot(ns, v, "whole", lambda m: m["bytes"])  # noqa: E731
    row("blocks", blocks, lambda v: sum(T[n, v]["whole"]["blocks"] - T[n, "today"]["whole"]["blocks"] for n in ns))
    row("guest instructions", inst, lambda v: sum(T[n, v]["whole"]["items"] - T[n, "today"]["whole"]["items"] for n in ns))
    row("compiling, host instructions (the rule's lookups in it)", comp, lambda v: sum(made(v, ns, "whole")[k] for k in (0, 2)))
    row("dispatch (the marks in it)", disp, lambda v: sum(made(v, ns, "whole")[k] for k in (1, 3)))
    row("compiling a block", lambda v: comp(v) / blocks(v))
    row("compiling a guest instruction", lambda v: comp(v) / inst(v))
    row("code, bytes", size_, lambda v: sum(sum(x * (T[n, v]["whole"][k] - T[n, "today"]["whole"][k]) for x, k in
                                            zip(size, ("blocks", "items", "memory", "exits"))) for n in ns))
    row("code bytes a block", lambda v: size_(v) / blocks(v))
    print()
    print("The model's parts, whole runs, all 20 (compiling, dispatch, lookups, marks):")
    for v in VARIANTS:
        print(f"- {TITLE[v]}: " + ", ".join(f"{x:+,.0f}" for x in made(v, ns, "whole")) + "; tries "
              f"{sum(T[n, v]['whole']['tries'] for n in ns):,} (measured "
              f"{sum(int(re.search(r'\btries (\d+)', (out / f'{n}.{v}.line').read_text()).group(1)) for n in ns):,}), direct exits "
              f"{sum(T[n, v]['whole']['exits'] for n in ns):,} (today's {sum(T[n, 'today']['whole']['exits'] for n in ns):,})")
    print()

    print("### Compiling's growth, by group: blocks, guest instructions, compiling\n")
    print("| variant | " + " | ".join(g for g, _ in groups) + " |\n|---|" + "---|" * len(groups))
    for v in VARIANTS:
        cells = []
        for _, g in groups:
            f = lambda w, k: sum((len(paths[n, w]) if k == 0 else sum(map(len, paths[n, w]))) for n in g)  # noqa: E731
            cm = lambda w: tot(g, w, "whole", lambda m: m["phases"]["compiling"])  # noqa: E731
            cells.append(f"{pct(f(v, 0) - f('v0', 0), f('v0', 0), 1)}, {pct(f(v, 1) - f('v0', 1), f('v0', 1), 1)}, "
                         f"{pct(cm(v) - cm('today'), cm('today'), 1)}")
        print(f"| {TITLE[v]} | " + " | ".join(cells) + " |")
    print()

    print("### Granules of 16 bytes, the whole runs' blocks, all 20\n")
    print("| | a block: mean, 90 %, most | in several blocks | blocks a granule: mean, most | copies an instruction |\n|---|---|---|---|---|")
    for v, title in (("v0", "today"), *TITLE.items()):
        per, of, dist, items = [], collections.Counter(), set(), 0
        for n in names:
            prog = by[n].prog
            for p in paths[n, v]:
                g = {a >> 4 for pc in p for a in range(pc, prog[pc].next, 2)}
                per.append(len(g))
                of.update((n, x) for x in g)
                dist |= {(n, pc) for pc in p}
                items += len(p)
        per.sort()
        print(f"| {title} | {sum(per) / len(per):.2f}, {per[len(per) * 9 // 10]}, {per[-1]} | "
              f"{100 * sum(x > 1 for x in of.values()) / len(of):.1f} % | {sum(of.values()) / len(of):.2f}, {max(of.values())} | "
              f"{items / len(dist):.2f} |")
    print()

    print("### How the blocks end, all 20: the blocks compiled / the window's block entries\n")
    ends = {v: (collections.Counter(), collections.Counter()) for v in ("v0", *VARIANTS)}
    for v in ends:
        for n in names:
            e = M[n, "today" if v == "v0" else v, "window"]["entries"]
            for p in paths[n, v]:
                k = end_of(by[n], p)
                ends[v][0][k] += 1
                ends[v][1][k] += e.get(p[0], 0)
    print("| | today | " + " | ".join(TITLE[v] for v in VARIANTS) + " |\n|---|---|" + "---|" * len(VARIANTS))
    for k in sorted({k for v in ends for k in ends[v][0]}):
        print(f"| {k} | " + " | ".join(f"{pct(ends[v][0][k], sum(ends[v][0].values()), 1)[1:]} / "
                                       f"{pct(ends[v][1][k], sum(ends[v][1].values()), 1)[1:]}" for v in ends) + " |")
    print("| block entries in the window | " + " | ".join(f"{sum(ends[v][1].values()):,}" for v in ends) + " |")
    print("| guest instructions a block | " + " | ".join(
        f"{sum(len(p) for n in names for p in paths[n, v]) / sum(len(paths[n, v]) for n in names):.2f}" for v in ends) + " |\n")

    print("### Per benchmark: window net, whole run net, the window's generated code: measured / the model\n")
    print("| benchmark | " + " | ".join(f"{v} window | {v} whole | {v} generated code" for v in VARIANTS) + " |\n|---|" + "---|" * 6)
    for n in names:
        cells = []
        for v in VARIANTS:
            for run in bd.RUNS:
                base = M[n, "today", run]["total"]
                mod = T[n, v][run]["net"] - T[n, "today"][run]["net"] + sum(made(v, (n,), run))
                cells.append(f"{pct(M[n, v, run]['total'] - base, base)} / {pct(mod, base)}")
            base = M[n, "today", "window"]["total"]
            cells.append(f"{pct(M[n, v, 'window']['items']['gen'] - M[n, 'today', 'window']['items']['gen'], base)} / "
                         f"{pct(T[n, v]['window']['net'] - T[n, 'today']['window']['net'], base)}")
        print(f"| {n} | " + " | ".join(cells) + " |")
    up = {v: sum(M[n, v, "whole"]["total"] < M[n, "today", "whole"]["total"] for n in names) for v in VARIANTS}
    print(f"\nBenchmarks whose whole run gets cheaper: {up}.")


if __name__ == "__main__":
    match sys.argv[1:]:
        case ["guest", runners, elfs, out]:
            guest(runners, elfs, out)
        case ["report", profiles, seam, elfs, out]:
            report(profiles, seam, elfs, out)
        case _:
            sys.exit(__doc__)
