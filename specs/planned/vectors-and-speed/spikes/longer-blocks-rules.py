#!/usr/bin/env -S uv run --no-project --script
"""Feature 10's bound, the rules against compiling the same guest code twice (longer-blocks-bound.md): evidence.

  longer-blocks-rules.py PROFILES OUT ELF_DIR    the section's numbers, as Markdown; the arguments of `report` of
                                                 longer-blocks-bound.py, whose model and data it uses
"""
import collections, importlib.util, pathlib, sys

sys.dont_write_bytecode = True
HERE = pathlib.Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("bound", HERE / "longer-blocks-bound.py")
bd = importlib.util.module_from_spec(spec)
spec.loader.exec_module(bd)

CAP = 48
LOOKUP = 67  # a cache lookup for an edge: a missed resume's 6 300 host instructions over 94 (early-exits.md, Risks)
MARK = 10  # assumed: to mark an instruction compiled, and to test a mark (d2, d3)
GROUPS = [("CoreMark", ("coremark",)), ("nsichneu", ("nsichneu",)), ("aha-mont64", ("aha-mont64",)), ("st", ("st",))]
RULES = {
    "a": "(a), the reference",
    "d1": "d1: no block starts at the target",
    "d2": "d2: and no compiled block holds it",
    "d3": "d3: d1, and at most one compiled block holds it",
    "d4": "d4: d1, and not along a backward branch",
}
VARIANTS = {"none": "B, BL", "static": "and conditionals, static guess", "fall": "and conditionals, fall-through"}


class Ordered(bd.Variant):
    """The blocks in the order the trace compiles them: what a block may go on into depends on the blocks before it."""

    def __init__(self, bench, rule, conds):
        self.bench, self.rule, self.conds = bench, rule, conds
        self.formed, self.parts, self.cost = {}, {}, {run: {} for run in bd.RUNS}
        self.copies, self.tries, self.flows = collections.Counter(), {}, []

    def denied(self, i, go):
        """Why the block doesn't go on from I to GO, if it doesn't."""
        if self.rule == "d4" and go <= i.pc and i.kind != "bl":
            return "backward"
        if self.rule != "a" and go in self.formed:
            return "start"
        if self.copies[go] > {"d2": 0, "d3": 1}.get(self.rule, 1 << 30):
            return "inside"
        return None

    def form(self, head):
        b, seen, pc = bd.Block(head), set(), head
        b.denied, b.edge, b.tries = None, None, 0
        while True:
            i = self.bench.prog.get(pc)
            if i is None:
                b.end, b.close = "direct", pc
                return b
            seen.add(pc)
            b.path.append(i)
            branch = i.kind in ("cond", "cbz")
            if i.kind == "seq":
                go, d = i.next, "next"
            elif i.kind in ("b", "bl"):
                go, d = i.target, "taken"
            elif branch and self.conds != "none":
                d = "taken" if self.conds == "static" and bd.static_guess(i) else "fall"
                go = i.target if d == "taken" else i.next
            else:
                b.dirs.append("both" if i.kind in bd.BRANCHES else "exit")
                b.end = "both" if i.kind in bd.BRANCHES else i.kind
                return b
            stop = go in seen or len(b.path) == CAP
            if go in seen:
                b.loop = go
            if not stop and i.kind != "seq":
                b.tries += 1
                b.denied = self.denied(i, go)
                stop = b.denied is not None
                b.edge = (i, go)
            if stop:
                b.dirs.append("both" if branch else d)
                b.end, b.close = ("both", None) if branch else ("direct", go)
                return b
            b.dirs.append(d)
            pc = go

    def add(self, h):
        b = self.formed[h] = self.form(h)
        self.copies.update({i.pc for i in b.path})
        b.live = bd.liveness(b)
        self.parts[h] = [(h, 0, len(b.path))]
        for run in bd.RUNS:
            p = self.bench.runs[run]["p"]
            self.cost[run][h] = bd.walk(self.bench, b, 0, len(b.path), lambda k: p.get(b.path[k].pc, 0.0), b.live)

    def sum(self, cost, ns):
        self.flows.append((cost, ns))
        return bd.Variant.sum(cost, ns)

    def count(self, t, h, w):
        super().count(t, h, w)
        t["tries"] += self.formed[h].tries

    def run(self, before=()):
        """The trace's order, after the blocks at BEFORE, in their order."""
        self.flows = []
        for h in before:
            self.add(h)
        t = self.traced()
        cost, ns = self.flows[0]  # the window
        t["denied"] = collections.Counter()
        for h, n in ns.items():
            b = self.formed[h]
            if b.denied:
                i, go = b.edge
                kind = {"bl": "BL", "b": "B"}.get(i.kind, "conditional") + (", backward" if go <= i.pc and i.kind != "bl" else "")
                t["denied"][kind, b.denied] += n * sum(q for u, q in cost[h].out if u == go)
        t["distinct"] = len(self.copies)
        t["granules"] = self.granules()
        return t


def pct(a, b, digits=2):
    return bd.pct(a, b, digits)


def main(profiles, out, elf_dir):
    names = sorted(p.name.split(".")[0] for p in pathlib.Path(profiles).glob("*.whole.cg"))
    benches = [bd.Bench(n, profiles, out, elf_dir) for n in names]
    print("## The fit and the baseline again, as longer-blocks-bound.py prints them\n")
    bd.baseline(benches)
    c, s, d = bd.compile_costs(benches)
    res = {}
    for b in benches:
        t = bd.Variant(b, False, False).traced()
        t["distinct"] = len({i["pc"] for k in b.order for i in k["items"]})
        assert t["whole"]["items"] == sum(len(k["items"]) for k in b.order), b.name
        res[b.name, "today"] = t
        first, events = b.trace()
        at = next(k for k, (pc, _) in enumerate(events) if b.prog[pc].bkpt == 1)
        configs = [(r, v) for r in RULES for v in VARIANTS]
        for cfg in configs:
            res[b.name, cfg] = Ordered(b, *cfg).run()
            # As if every one of today's heads had been reached before, from the last address to the first.
            res[b.name, cfg, "worst"] = Ordered(b, *cfg).run(sorted(b.blocks, reverse=True))
        b.events = (events[at][0], events[at:])
        for cfg in configs:
            res[b.name, cfg, "window first"] = Ordered(b, *cfg).run()
        b.events = None
        print(b.name, file=sys.stderr, flush=True)
    # The rule (a) of this script is longer-blocks-bound.py's: its blocks and instructions, whole runs.
    for v in VARIANTS:
        print(f"check, (a), {VARIANTS[v]}: "
              f"{sum(res[n, ('a', v)]['whole']['blocks'] for n in names):,} blocks, "
              f"{sum(res[n, ('a', v)]['whole']['items'] for n in names):,} instructions, generated code in the window "
              f"{sum(res[n, ('a', v)]['window']['net'] - res[n, 'today']['window']['net'] for n in names):+,.0f}")
    print()
    tables(benches, res, c, s, d)


def tables(benches, res, c, s, d):
    by = {b.name: b for b in benches}
    groups = [*GROUPS, ("all 20", tuple(by))]

    def tot(ns, run, phase=None):
        return sum(by[n].summary[run]["phases"][phase] if phase else by[n].summary[run]["total"] for n in ns)

    def gen(cfg, ns, run, *how):
        return sum(res[(n, cfg, *how)][run]["net"] - res[n, "today"][run]["net"] for n in ns)

    def made(cfg, ns, run):
        """The change in compiling, dispatch, and the rule's own checks."""
        comp = disp = check = 0
        for n in ns:
            new, old = res[n, cfg][run], res[n, "today"][run]
            comp += sum(x * (new[k] - old[k]) for x, k in zip(c, ("blocks", "items", "memory", "exits")))
            disp += d[0] * (new["blocks"] - old["blocks"]) + d[1] * (new["chained"] - old["chained"])
            if cfg[0] != "a":
                check += LOOKUP * new["tries"] + MARK * new["items"] * (cfg[0] in ("d2", "d3"))
        return comp, disp, check

    def nets(cfg, ns):
        w = gen(cfg, ns, "window") + sum(made(cfg, ns, "window"))
        a = gen(cfg, ns, "whole") + sum(made(cfg, ns, "whole"))
        return w, a

    def many(cfg, ns, n):
        more = n - 1
        return pct(nets(cfg, ns)[1] + more * gen(cfg, ns, "window"),
                   tot(ns, "whole") + more * tot(ns, "window", "generated code"))

    for g, ns in groups:
        print(f"### {g}\n")
        print("In the order the trace compiles. `growth`: compiling, dispatch, and the rule's checks over the whole run; "
              "`windows`: how many windows' generated-code gain pays it (none: it is a saving); `left`: the generated code's "
              "gain in the window as a share of (a)'s with the static guess; `n windows`: the whole run with the window "
              "repeated n times.\n")
        print("| rule | variant | blocks | guest instructions | copies an instruction | compiling | growth | generated code, "
              "window | left | window net | whole run net | windows | 10 windows | 100 windows | granules a block: mean, 90 %, "
              "most | in several blocks | blocks a granule: mean, most |\n" + "|---" * 17 + "|")
        m0 = {k: sum(res[n, "today"]["whole"][k] for n in ns) for k in ("blocks", "items")}
        dist = sum(res[n, "today"]["distinct"] for n in ns)
        print(f"| today | | {m0['blocks']:,} | {m0['items']:,} | {m0['items'] / dist:.2f} | "
              f"{tot(ns, 'whole', 'compiling'):,} | | | | | | | | | | | |")
        ref = gen(("a", "static"), ns, "window")
        for r, rname in RULES.items():
            for v, vname in VARIANTS.items():
                cfg = r, v
                w, a = nets(cfg, ns)
                comp, disp, check = made(cfg, ns, "whole")
                gw = gen(cfg, ns, "window")
                m = {k: sum(res[n, cfg]["whole"][k] for n in ns) for k in ("blocks", "items")}
                dist = sum(res[n, cfg]["distinct"] for n in ns)
                grow = comp + disp + check
                per, of = [], collections.Counter()
                for n in ns:
                    p, o = res[n, cfg]["granules"]
                    per += p
                    of.update({(n, k): x for k, x in o.items()})
                per.sort()
                cell = "none" if grow <= 0 else f"{grow / -gw:.1f}" if gw < 0 else "never"
                print(f"| {rname} | {vname} | {pct(m['blocks'] - m0['blocks'], m0['blocks'], 1)} | "
                      f"{m['items']:,} ({pct(m['items'] - m0['items'], m0['items'], 1)}) | {m['items'] / dist:.2f} | "
                      f"{comp:+,.0f} ({pct(comp, tot(ns, 'whole', 'compiling'), 1)}) | {grow:+,.0f} | "
                      f"{pct(gw, tot(ns, 'window'))} | {100 * gw / ref:.0f} % | {pct(w, tot(ns, 'window'))} | "
                      f"{pct(a, tot(ns, 'whole'))} | {cell} | {many(cfg, ns, 10)} | {many(cfg, ns, 100)} | "
                      f"{sum(per) / len(per):.2f}, {per[len(per) * 9 // 10]}, {per[-1]} | "
                      f"{100 * sum(x > 1 for x in of.values()) / len(of):.1f} % | "
                      f"{sum(of.values()) / len(of):.2f}, {max(of.values())} |")
        print()
    print("### Per benchmark: the window net, the whole run net, the generated code in the window\n")
    show = [(r, v) for r in RULES for v in VARIANTS if r != "a"]
    for what, f in (("window net", lambda cfg, n: pct(nets(cfg, (n,))[0], tot((n,), "window"))),
                    ("whole run net", lambda cfg, n: pct(nets(cfg, (n,))[1], tot((n,), "whole"))),
                    ("generated code", lambda cfg, n: pct(gen(cfg, (n,), "window"), tot((n,), "window")))):
        print(f"| {what} | " + " | ".join(f"{r} {v}" for r, v in show) + " |\n|---" + "|---" * len(show) + "|")
        for n in by:
            print(f"| {n} | " + " | ".join(f(cfg, n) for cfg in show) + " |")
        print()
    print("### The order: what the rules refuse in the window, all 20\n")
    print("Executed direct edges along the block's direction where the rule, not the cap or the loop rule, ends the block; "
          "`start`: a block starts at the target, `inside`: a block holds it.\n")
    kinds = sorted({k for n in by for r in RULES for v in VARIANTS for k in res[n, (r, v)]["denied"]})
    print("| rule | variant | " + " | ".join(f"{k}: {w}" for k, w in kinds) + " |\n" + "|---" * (len(kinds) + 2) + "|")
    for cfg in show:
        t = collections.Counter()
        for n in by:
            t.update(res[n, cfg]["denied"])
        print(f"| {cfg[0]} | {VARIANTS[cfg[1]]} | " + " | ".join(f"{t[k]:,.0f}" for k in kinds) + " |")
    print("\n### The order: the generated code in the window, by what is compiled when the window starts\n")
    print("`in order`: the trace, with the start-up and the warm-up before the window; `window first`: nothing compiled at the "
          "window's start, as after a flush there. `bad`: a block at each of today's heads compiled beforehand, from the last "
          "address to the first, so that a forward target mostly starts a block already.\n")
    print("| rule | variant | " + " | ".join(f"{g}: in order, window first, bad" for g, _ in groups) +
          " | benchmarks that window first changes by over 0.5 points |\n" + "|---" * (len(groups) + 3) + "|")
    for cfg in [(r, v) for r in RULES for v in VARIANTS]:
        cells = [f"{pct(gen(cfg, ns, 'window'), tot(ns, 'window'))}, "
                 f"{pct(gen(cfg, ns, 'window', 'window first'), tot(ns, 'window'))}, "
                 f"{pct(gen(cfg, ns, 'window', 'worst'), tot(ns, 'window'))}" for _, ns in groups]
        moved = []
        for n in by:
            x = 100 * (gen(cfg, (n,), "window", "window first") - gen(cfg, (n,), "window")) / tot((n,), "window")
            if abs(x) > 0.5:
                moved.append(f"{n} {x:+.1f}")
        print(f"| {cfg[0]} | {VARIANTS[cfg[1]]} | " + " | ".join(cells) + f" | {', '.join(moved) or 'none'} |")


if __name__ == "__main__":
    if len(sys.argv) != 4:
        sys.exit(__doc__)
    main(*sys.argv[1:])
