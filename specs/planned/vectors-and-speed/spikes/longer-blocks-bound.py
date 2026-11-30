#!/usr/bin/env -S uv run --no-project --script
"""Feature 10's bound (longer-blocks-bound.md): blocks that go on across direct branches. Evidence, not a tool of x.

  longer-blocks-bound.py collect SEAM ITEMS ELF_DIR OUT   the items of every block, compiling at caps, the traces
  longer-blocks-bound.py report PROFILES OUT ELF_DIR      the report's numbers, as Markdown

SEAM and ITEMS are the example `profile` built with longer-blocks-bound.patch, which is not part of the tree, ITEMS with
SIM_ITEMS set at the build: it writes, for each block compiled, `B pc word max items refill`, and for each instruction
`I pc next cost reads written live memory writes_pc ends itstate from to before after` (flags as NZCV, the host code's
offsets, the flags' places as `Boundary::word`). SIM_CAP=n sets the block cap of both. `profile ELF MAP TRACE` runs one
instruction at a time and writes the pc of each. PROFILES is overhead.py collect's output on the unpatched tree.
"""
import array, collections, heapq, pathlib, re, subprocess, sys

sys.dont_write_bytecode = True
HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "overhead"))
import overhead as ov  # noqa: E402

CAPS = (1, 3, 8, 16, 48)
DETAIL = ("coremark", "aha-mont64", "nsichneu", "st")
RUNS = ("window", "whole")
ALL = 15  # N, Z, C, V as the bits 1, 2, 4, 8
COND_READS = (2, 4, 1, 8, 6, 9, 11, 0)  # by cond >> 1
COND_LOADS = (1, 1, 1, 1, 4, 2, 3, 0)  # the instructions of flags.rs test_words beside the jcc
CONDS = {c: i for i, cs in enumerate(
    ["eq", "ne", "cs hs", "cc lo", "mi", "pl", "vs", "vc", "hi", "ls", "ge", "lt", "gt", "le", "al"]) for c in cs.split()}
BRANCHES = ("cond", "cbz", "itb")


# ---- collect ----

def collect(profile, items, elf_dir, out):
    out, profile, items = (pathlib.Path(p).resolve() for p in (out, profile, items))
    out.mkdir(parents=True, exist_ok=True)

    def go(argv, env):
        return subprocess.run(argv, cwd=out, env={"PATH": "/usr/bin:/bin", **env}, check=True, capture_output=True,
                              text=True, timeout=ov.TIMEOUT)

    for elf in sorted(pathlib.Path(elf_dir).resolve().glob("*.elf")):
        for cap in CAPS:
            stem, env = f"{elf.stem}.{cap}", {"SIM_CAP": str(cap)}
            go(["valgrind", "--tool=callgrind", "--smc-check=all", f"--callgrind-out-file={stem}.cg", profile, elf,
                f"{stem}.map"], env)
            r = go([items, elf, f"{stem}.items.map"], env)
            (out / f"{stem}.items").write_text(r.stderr)
        go([profile, elf, f"{elf.stem}.trace.map", f"{elf.stem}.trace"], {"SIM_CAP": "1"})
        print(elf.stem, flush=True)


# ---- the guest code ----

class Insn:
    """An instruction: its kind, target, and length from the ELF; if a block holds it, its effects from the seam."""

    def __init__(self, pc, size):
        self.pc, self.next, self.kind, self.target, self.cond, self.in_it = pc, pc + size, "seq", None, None, False
        self.known, self.cost, self.reads, self.written, self.memory, self.itstate = False, 1, 0, 0, False, 0
        self.places, self.clobber, self.drops, self.headroom, self.bkpt = {}, False, 0, 0, None


def program(elf):
    """Every instruction of the ELF's code, by its address."""
    prog, it_left = {}, 0
    for line in ov.run([ov.ARM_OBJDUMP, "-d", elf]).splitlines():
        p = line.split("\t")
        m = re.match(r"\s*([0-9a-f]+):$", p[0])
        if not m or len(p) < 3 or p[2].startswith("."):
            it_left = 0
            continue
        mn, ops = p[2].strip().split(".")[0], (p[3].split("@")[0].split("<")[0].strip() if len(p) > 3 else "")
        pc = int(m.group(1), 16)
        i = prog[pc] = Insn(pc, len(p[1].replace(" ", "")) // 2)
        i.in_it = it_left > 0
        i.memory = mn.startswith(("ldr", "str", "ldm", "stm", "push", "pop", "tb"))
        it_left = len(mn) - 1 if re.fullmatch(r"it[te]{0,3}", mn) else max(0, it_left - 1)
        base = mn[:-2] if i.in_it and mn[-2:] in CONDS and mn[:-2] in ("b", "bl", "bx", "blx", "pop") else mn
        if base == "b" or (base[0] == "b" and base[1:] in CONDS):
            i.target = int(ops.split()[0], 16)
            i.kind = "itb" if i.in_it else "b" if base == "b" else "cond"
            i.cond = None if base == "b" else CONDS[base[1:]]
        elif base == "bl":
            i.target, i.kind = int(ops.split()[0], 16), "itb" if i.in_it else "bl"
        elif base in ("cbz", "cbnz"):
            i.target, i.kind = int(ops.split(",")[1].split()[0], 16), "cbz"
        elif base in ("bx", "blx", "tbb", "tbh") or (base.startswith(("pop", "ldm")) and "pc}" in ops) \
                or (base.startswith(("ldr", "mov", "add")) and ops.startswith("pc")):
            i.kind = "indirect"
        elif base in ("bkpt", "svc", "udf", "cpsie", "cpsid", "msr"):
            i.kind = "end"
            i.bkpt = int(ops.strip("#"), 0) if base == "bkpt" else None
    return prog


KEEPS_EFLAGS = re.compile(r"mov|lea|set|j|shlx|shrx|sarx|rorx|mulx|pext|pdep|not|bswap|cmov|xchg|push|pop|nop|call|"
                          r"p[a-z]+[bwdq]$|cqo|cdq")


def bits(s):
    return sum(1 << i for i, c in enumerate(s) if c == "1")


def places(word):
    """The flags' places of a boundary's word: a word (M), EFLAGS (H), a constant (C) for each of N, Z, C, V."""
    return ["MHCC"[word >> 2 * i & 3] for i in range(4)]


def read_items(path):
    blocks = []
    for line in path.read_text().splitlines():
        f = line.split()
        if f[0] == "B":
            blocks.append({"pc": int(f[1], 16), "word": int(f[2], 16), "max": int(f[3]), "refill": int(f[5]), "items": []})
        elif f[0] == "I":
            blocks[-1]["items"].append({
                "pc": int(f[1], 16), "next": int(f[2], 16), "cost": int(f[3]), "reads": bits(f[4]), "written": bits(f[5]),
                "live": bits(f[6]), "memory": f[7] == "1", "writes_pc": f[8] == "1", "itstate": int(f[10]),
                "from": int(f[11]), "to": int(f[12]), "after": int(f[14])})
    return blocks


class Bench:
    """A benchmark today: its blocks with their entries and edges in each run, its program, and its window's trace."""

    def __init__(self, name, profiles, seam, elf_dir):
        self.events = None
        self.name, self.profiles, self.seam = name, pathlib.Path(profiles), pathlib.Path(seam)
        prog = self.prog = program(pathlib.Path(elf_dir) / f"{name}.elf")
        blocks = self.order = read_items(self.seam / f"{name}.48.items")
        cache = {"dir": self.profiles}
        bmap = ov.BlockMap(self.profiles / f"{name}.whole.map")
        assert [b["pc"] for b in blocks] == [b[2] for b in bmap.blocks], name
        assert len({b["pc"] for b in blocks}) == len(blocks), name  # a pc has one ITSTATE
        self.refill = blocks[0]["refill"]
        self.blocks = {b["pc"]: b for b in blocks}
        for b in blocks:
            for it in b["items"]:
                i = prog[it["pc"]]
                assert i.next == it["next"] and i.in_it == bool(it["itstate"] & 15), (name, hex(i.pc))
                assert it["writes_pc"] == (i.kind not in ("seq", "end")), (name, hex(i.pc), i.kind)
                i.known, i.cost, i.reads, i.written = True, it["cost"], it["reads"], it["written"]
                i.memory, i.itstate = it["memory"], it["itstate"]
        self.runs, self.summary = {}, {}
        for kind in RUNS:
            prof = ov.Profile(self.profiles / f"{name}.{kind}.cg")
            self.summary[kind], _ = ov.analyze(self.profiles, name, kind, cache)
            entries, taken, fall, stores, loads = {}, {}, {}, 0, 0
            for b, (start, end, pc, code) in zip(blocks, bmap.blocks):
                insns = ov.disassemble(code, start, cache)
                labels = ov.classify(insns, bmap.fields)
                b["insns"] = [(i.addr - start, i.mn) for i in insns]
                b["bytes"] = end - start
                entries[pc] = prof.addr.get(start, 0)
                cs = [prof.addr.get(i.addr, 0) for i, lab in zip(insns, labels) if lab.startswith("exits/jmp to the next")]
                last = prog[b["items"][-1]["pc"]]
                # The order of the exits in the code: a conditional's taken one, then the block's end.
                want = {"cond": 2, "cbz": 2, "itb": 2, "b": 1, "bl": 1, "seq": 1, "end": 0}.get(last.kind, int(last.in_it))
                assert len(cs) == want, (name, hex(pc), last.kind, cs)
                if last.kind in BRANCHES:
                    taken[pc], fall[pc] = cs
                elif last.kind in ("b", "bl"):
                    taken[pc] = cs[0]
                elif cs:
                    fall[pc] = cs[0]
                for i, lab in zip(insns, labels):
                    if lab.startswith("flag stores") and i.mn.startswith(("set", "mov")):
                        stores += prof.addr.get(i.addr, 0)
            t, f, into = collections.Counter(), collections.Counter(), collections.Counter()
            for pc, b in self.blocks.items():
                last = prog[b["items"][-1]["pc"]]
                into[last.target] += taken.get(pc, 0)
                into[last.next] += fall.get(pc, 0)
                if last.kind in BRANCHES or (last.kind == "indirect" and last.in_it):
                    t[last.pc] += entries[pc] - fall[pc]
                    f[last.pc] += fall[pc]
            src = {pc: n - into[pc] for pc, n in entries.items() if n != into[pc]}
            assert all(n > 0 for n in src.values()), name
            self.runs[kind] = {"entries": entries, "taken": taken, "fall": fall, "stores": stores, "src": src,
                               "p": {pc: t[pc] / (t[pc] + f[pc]) for pc in t if t[pc] + f[pc]},
                               "n": {pc: t[pc] + f[pc] for pc in t}}
        self.runs["window"]["p"] = {**self.runs["whole"]["p"], **self.runs["window"]["p"]}
        self.templates()

    def templates(self):
        """Each known instruction's effect on the flags' places, whether its code changes EFLAGS but no Arm flag, and the
        host instructions its code saves where no flag it writes is read."""
        dead, live = {}, {}
        for b in self.order:
            for it in b["items"]:
                i = self.prog[it["pc"]]
                host = [mn for at, mn in b["insns"] if it["from"] <= at < it["to"]]
                if it["written"] and it["live"]:
                    i.places = {f: places(it["after"])[f] for f in range(4) if it["written"] >> f & 1}
                    live[i.pc] = host
                else:
                    i.clobber |= i.kind == "seq" and not i.memory and any(not KEEPS_EFLAGS.match(mn) for mn in host)
                    if it["written"]:
                        dead[i.pc] = host
            last = self.prog[b["items"][-1]["pc"]]
            if last.kind == "indirect":
                last.headroom = max(0, b["max"] - sum(it["cost"] for it in b["items"]) - self.refill)
        for pc, host in live.items():
            i = self.prog[pc]
            core = [mn for mn in host if not mn.startswith("set")]
            if pc in dead:
                i.drops = max(0, len(core) - len(dead[pc]))
            elif len(core) == 1 and core[0] in ("cmp", "test"):
                i.drops = 1
            else:
                i.drops = core.count("test")

    def trace(self):
        """The first pc, and the whole run's instructions that end a block today or may end one, each with the next pc."""
        if self.events:
            return self.events
        pcs = array.array("I")
        pcs.frombytes((self.seam / f"{self.name}.trace").read_bytes())
        kinds = {pc for pc, i in self.prog.items() if i.kind not in ("seq", "b", "bl")}
        pcs.append(0)  # after the last, BKPT #0
        self.events = pcs[0], [(a, b) for a, b in zip(pcs, pcs[1:]) if a in kinds]
        return self.events


# ---- the new blocks ----

class Block:
    """PATH, the direction taken at each instruction, how it ends, and where it closes."""

    def __init__(self, head):
        self.head, self.path, self.dirs, self.end, self.close, self.loop = head, [], [], "stop", None, None


def static_guess(i):
    return i.kind == "cond" and i.target <= i.pc


def form(bench, head, inline, conds, rule, cap, guess):
    """The block at HEAD. `end`: 'both', the two exits of its last instruction; 'direct', a jump to the pc `close`;
    'back', a jump inside it to the index `close` (rule b); else its last instruction's, as today."""
    b, seen, pc = Block(head), {}, head
    while True:
        i = bench.prog.get(pc)
        if i is None:
            b.end, b.close = "direct", pc
            return b
        seen.setdefault(pc, len(b.path))
        b.path.append(i)
        full = len(b.path) == cap
        if i.kind == "seq":
            go, d = i.next, "next"
        elif i.kind in ("b", "bl"):
            go, d = i.target, "taken"
            if not inline:
                b.dirs.append(d)
                b.end, b.close = "direct", go
                return b
        elif i.kind in ("cond", "cbz") and conds:
            d = "taken" if guess(i) else "fall"
            go = i.target if d == "taken" else i.next
        elif i.kind in BRANCHES:
            b.dirs.append("both")
            b.end = "both"
            return b
        else:
            b.dirs.append("exit")
            b.end = i.kind
            return b
        closed = rule != "c" and go in seen
        if closed:
            b.loop = seen[go]
            if rule == "b" and seen[go] > 0:
                b.dirs.append(d)
                b.end, b.close = "back", seen[go]
                return b
        if closed or full:
            branch = i.kind in BRANCHES
            b.dirs.append("both" if branch else d)
            b.end, b.close = ("both", None) if branch else ("direct", go)
            return b
        b.dirs.append(d)
        pc = go


def liveness(b):
    """The flags the instructions write that the block reads, as mod.rs's pass: an inlined B or BL passes them on, an
    inlined conditional is a side exit."""
    live, out = ALL, [0] * len(b.path)
    for k in range(len(b.path) - 1, -1, -1):
        i = b.path[k]
        out[k] = live
        if i.kind in ("b", "bl") and k < len(b.path) - 1:
            continue
        live = ALL if i.in_it or i.memory or i.kind != "seq" else live & ~i.written & ALL | i.reads
    return out


class Cost:
    """The host instructions of one entry of a path at its head: the charge, the give-backs, the exits' jumps, the flag
    stores, the flag loads of condition tests, and (negative) the flag computation dropped; of these, the give-backs and
    stores on side exits. `out` holds the direct exits taken, (target, probability)."""

    def __init__(self):
        self.charge, self.back, self.jump, self.stores, self.loads, self.dropped = 2.0, 0.0, 0.0, 0.0, 0.0, 0.0
        self.sides, self.side_back, self.side_stores, self.exit_stores = 0.0, 0.0, 0.0, 0.0
        self.out, self.exits = [], 0


def walk(bench, b, lo, hi, prob, live):
    """The cost of PATH[lo:hi] of B from its entry at lo, the flags in their words there; PROB gives the probability that
    the instruction at an index branches."""
    c, loc, r = Cost(), ["M"] * 4, 1.0
    path, dirs, refill = b.path, b.dirs, bench.refill
    cyc, at = 0, {}
    for k in range(lo, hi):
        i, d = path[k], dirs[k]
        cyc += i.cost
        if i.kind in BRANCHES:
            if d != "taken":
                at[k, "taken"] = cyc + refill
            if d != "fall":
                at[k, "fall"] = cyc
            if d == "taken":
                cyc += refill
        elif i.kind in ("b", "bl"):
            cyc += refill
        elif i.kind == "indirect":
            at[k, "indirect"], at[k, "most"], at[k, "fall"] = cyc + refill, cyc + refill + i.headroom, cyc
    if dirs[hi - 1] not in ("both", "exit") or path[hi - 1].kind == "end":
        at["end"] = cyc
    most = max(at.values())

    def pending():
        return sum(x in "HC" for x in loc)

    def store(const=True):
        for f in range(4):
            if loc[f] == "H" or (loc[f] == "C" and const):
                c.stores += r
            if loc[f] != "C" or const:
                loc[f] = "M"

    def leave(q, key, target, side=False):
        c.exits += 1
        if q:
            c.back += q * (at[key] < most)
            c.jump += q
            c.stores += q * pending()
            c.exit_stores += q * pending()
            c.out.append((target, q))
            if side:
                c.sides += q
                c.side_back += q * (at[key] < most)
                c.side_stores += q * pending()

    def test(cond):
        need = [f for f in range(4) if COND_READS[cond >> 1] >> f & 1]
        if need and not (all(loc[f] == "C" for f in need) or all(loc[f] in "HB" for f in need)):
            store()
            c.loads += r * COND_LOADS[cond >> 1]

    for k in range(lo, hi):
        i, d = path[k], dirs[k]
        if i.in_it and i.itstate:
            test(i.itstate >> 4)
        if i.kind in BRANCHES:
            if i.kind == "cond":
                test(i.cond)
            elif i.kind == "cbz":
                store(const=False)
            q = prob(k) if r else 0.0
            if d == "both":
                leave(r * q, (k, "taken"), i.target)
                leave(r * (1 - q), (k, "fall"), i.next)
                r = 0.0
            elif d == "taken":
                leave(r * (1 - q), (k, "fall"), i.next, True)
                r *= q
            else:
                leave(r * q, (k, "taken"), i.target, True)
                r *= 1 - q
        elif i.kind == "indirect":
            if i.memory:
                store()
            q = r * (prob(k) if i.in_it and r else 1.0)
            c.back += q * (at[k, "indirect"] < most)
            c.stores += q * pending()
            if i.in_it:
                leave(r - q, (k, "fall"), i.next)
            r = 0.0
        elif i.kind == "end":
            c.stores += r * pending()
            c.back += r * (at["end"] < most)
            r = 0.0
        elif i.kind == "seq":
            if i.memory:
                store()
            if i.written and live[k] and i.in_it:
                store()
            elif i.written and live[k]:
                to = i.places or {f: "H" for f in range(4) if i.written >> f & 1}
                if any(x != "C" for x in to.values()):
                    for f in range(4):
                        if f not in to and loc[f] != "C":
                            c.stores += r * (loc[f] == "H")
                            loc[f] = "M"
                for f, x in to.items():
                    loc[f] = x
                    c.stores += r * (x == "M")  # Carry::Stored
            elif i.written and not i.in_it:
                c.dropped -= r * i.drops
                if i.clobber:
                    store(const=False)
            elif i.clobber and not i.memory:
                store(const=False)
    if hi < len(path) or b.end == "back":  # the fall into, or the jump back to, a loop's head inside the block (rule b)
        c.back += r * (at["end"] < most)
        c.stores += r * pending()
        c.jump += r * (hi == len(path))
        if r:
            c.out.append((("v", b.head), r))
    elif b.end == "direct":
        leave(r, "end", b.close)
    return c


def solve(sources, rows):
    """The entries x of each node, x = SOURCES + x P, by elimination in the order of the degree. ROWS[h] is P's row and
    the probability to leave for good."""
    out = {h: {k: v for k, v in o.items() if v} for h, (o, _) in rows.items()}
    sink, x = {h: s for h, (_, s) in rows.items()}, {h: float(sources.get(h, 0)) for h in rows}
    inn = {h: set() for h in rows}
    for h, o in out.items():
        for k in o:
            inn[k].add(h)
    ids = {h: n for n, h in enumerate(rows)}
    heap = [(len(inn[h]) * len(out[h]), ids[h], h) for h in rows]
    heapq.heapify(heap)
    gone, steps = set(), []
    while heap:
        d, n, h = heapq.heappop(heap)
        if h in gone:
            continue
        o = out[h]
        if len(inn[h]) * len(o) != d:
            heapq.heappush(heap, (len(inn[h]) * len(o), n, h))
            continue
        gone.add(h)
        o.pop(h, None)
        inn[h].discard(h)
        stay = sum(o.values()) + sink[h] or 1.0  # 1 less the self edge
        preds = []
        for k in inn[h]:
            w = out[k].pop(h)
            preds.append((k, w))
            for t, v in o.items():
                out[k][t] = out[k].get(t, 0.0) + w * v / stay
                inn[t].add(k)
            sink[k] += w * sink[h] / stay
        for t, v in o.items():
            inn[t].discard(h)
            x[t] += x[h] * v / stay
        steps.append((h, stay, preds))
    res = {}
    for h, stay, preds in reversed(steps):
        res[h] = (x[h] + sum(res[k] * w for k, w in preds)) / stay
    return res


FIELDS = ("charge", "back", "jump", "stores", "loads", "dropped", "sides", "side_back", "side_stores", "exit_stores")
NET = ("charge", "back", "jump", "stores", "loads", "dropped")


class Variant:
    """The blocks of one variant, loop rule, and cap, formed from today's heads on, with their entries and costs: the
    edges independent, and, for the window, in the order of the trace."""

    def __init__(self, bench, inline, conds, rule="a", cap=48, oracle=False):
        self.bench = bench
        whole = bench.runs["whole"]
        self.args = (inline, conds, rule, cap, (lambda i: whole["p"][i.pc] > 0.5 if i.pc in whole["p"] else
                                                static_guess(i)) if oracle is True else (lambda i: False) if oracle else static_guess)
        self.formed, self.parts, self.cost = {}, {}, {run: {} for run in RUNS}
        work = list(whole["src"])
        while work:
            h = work.pop()
            if h not in self.formed:
                self.add(h)
                work += [t for k, *_ in self.parts[h] for t, _ in self.cost["whole"][k].out if isinstance(t, int)]
        self.x, self.total = {}, {}
        for run in RUNS:
            rows = {}
            for key, c in self.cost[run].items():
                o = collections.Counter()
                for t, p in c.out:
                    o[t] += p
                rows[key] = (o, max(0.0, 1 - sum(o.values())))
            # A head only the whole run reaches has no row in the window, nor entries.
            self.x[run] = solve(bench.runs[run]["src"], rows)
            self.total[run] = self.sum(self.cost[run], self.x[run])

    def add(self, h):
        b = self.formed[h] = form(self.bench, h, *self.args)
        live = b.live = liveness(b)
        n = len(b.path)
        self.parts[h] = [(h, 0, b.close), (("v", h), b.close, n)] if b.end == "back" else [(h, 0, n)]
        if not n:
            self.parts[h] = []
        for key, lo, hi in list(self.parts[h]):
            if key != h and not any(t == key for t, _ in self.cost["whole"][h].out):
                self.parts[h].pop()  # never reached
                continue
            for run in RUNS:
                p = self.bench.runs[run]["p"]
                self.cost[run][key] = walk(self.bench, b, lo, hi, lambda k: p.get(b.path[k].pc, 0.0), live)

    @staticmethod
    def sum(cost, x):
        t = collections.Counter()
        for key, c in cost.items():
            for f in FIELDS:
                t[f] += x.get(key, 0) * getattr(c, f)
            t["entries"] += x.get(key, 0) * (isinstance(key, int) or 0)
        t["net"] = sum(t[f] for f in NET)
        return t

    def traced(self):
        """Each run's costs, and what it compiles and chains, in the order of the trace."""
        first, events = self.bench.trace()
        n, took, seen = [collections.Counter() for _ in "012"], [collections.Counter() for _ in "012"], {}

        def decisions(key):
            """The path's branches from the part's start: (index, instruction, direction); where it goes at its end; and
            whether it stays in the block there."""
            h = key if isinstance(key, int) else key[1]
            if h not in self.formed:
                self.add(h)
            b = self.formed[h]
            lo, hi = next((lo, hi) for k, lo, hi in self.parts[h] if k == key)
            ds = [(k, b.path[k], b.dirs[k]) for k in range(lo, hi) if b.path[k].kind not in ("seq", "b", "bl")]
            inside = hi < len(b.path) or b.end == "back"
            return ds, (("v", h) if inside else b.close), inside

        steps, key, e, count, phase = {}, first, 0, len(events), 0
        nn, tk = n[0], took[0]
        while e < count:
            s = steps.get(key)
            if s is None:
                s = steps[key] = decisions(key)
                seen[key] = phase
            nn[key] += 1
            ds, go, inside = s
            exit_at = None if inside else "end"
            for k, i, d in ds:
                if e == count:
                    go = exit_at = None
                    break
                pc, to = events[e]
                e += 1
                assert pc == i.pc, (self.bench.name, hex(pc), hex(i.pc))
                t = i.target == to if i.kind in BRANCHES else to != i.next if i.in_it else True
                tk[key, k, t] += 1
                if d in ("both", "exit") or t != (d == "taken"):
                    go, exit_at = to, (k, t) if i.kind in BRANCHES or not t else None
                    if i.bkpt is not None:
                        phase = i.bkpt
                        nn, tk = n[phase], took[phase]
                    break
            if exit_at is not None:
                seen.setdefault((key, exit_at, "chained"), phase)
            key = go
        self.executed = [k for k in seen if isinstance(k, int)]
        res = {}
        for run in RUNS:
            phases = (1,) if run == "window" else (0, 1, 2)
            ns, cost = sum((n[p] for p in phases), collections.Counter()), {}
            tt = sum((took[p] for p in phases), collections.Counter())
            for key in ns:
                h = key if isinstance(key, int) else key[1]
                b = self.formed[h]
                lo, hi = next((lo, hi) for k, lo, hi in self.parts[h] if k == key)
                cost[key] = walk(self.bench, b, lo, hi, lambda k: tt[key, k, True] / max(
                    1, tt[key, k, True] + tt[key, k, False]), b.live)
            t = self.sum(cost, ns)
            for key, p in seen.items():
                if p in phases and isinstance(key, int):
                    self.count(t, key, 1)
                elif p in phases and key[-1] == "chained":
                    t["chained"] += 1
            res[run] = t
        return res

    def count(self, t, h, w):
        """Adds W times the block at H to the blocks, instructions, accesses, and direct exits compiled."""
        b = self.formed[h]
        t["blocks"] += w
        t["items"] += w * len(b.path)
        t["cold"] += w * sum(not i.known for i in b.path)
        t["memory"] += w * sum(i.memory for i in b.path)
        t["exits"] += w * sum(self.cost["whole"][k].exits for k, *_ in self.parts[h])

    def made(self, run):
        """The blocks, instructions, accesses, and direct exits compiled, and the edges chained, in RUN, in expectation."""
        t, xw, xa = collections.Counter(), self.x["window"], self.x["whole"]

        def first(whole, window):
            if run == "whole":
                return min(1.0, whole)
            return min(1.0, window) * (1 - min(1.0, max(0.0, whole - window)))

        for h, b in self.formed.items():
            if not b.path:
                continue
            self.count(t, h, first(xa[h], xw[h]))
            for k, *_ in self.parts[h]:
                for n, (tgt, p) in enumerate(self.cost["whole"][k].out):
                    if isinstance(tgt, int):
                        ps = sum(q for u, q in self.cost["window"][k].out if u == tgt)
                        t["chained"] += first(xa[k] * p, xw[k] * ps)
        return t

    def granules(self):
        """The 16-byte granules of each block the trace executes, and of each granule the number of blocks on it."""
        per, of = [], collections.Counter()
        for h in self.executed:
            b = self.formed[h]
            if b.path:
                g = {a >> 4 for i in b.path for a in range(i.pc, i.next, 2)}
                per.append(len(g))
                of.update(g)
        return per, of

    def lengths(self):
        """The entries of the window by how the block's hot path ends."""
        ends = collections.Counter()
        for h, b in self.formed.items():
            if not b.path:
                continue
            x, cap = self.x["window"].get(h, 0), len(b.path) == self.args[3]
            why = "the cap" if cap and b.end in ("direct", "both") else "a loop, its head the block's start" if b.loop == 0 else \
                "a loop, its head inside" if b.loop else \
                {"both": "a conditional", "direct": "a branch"}.get(b.end, "an indirect branch")
            ends[why] += x
        return ends


def regress(rows, y):
    """Least squares of Y on the columns of ROWS, by the normal equations."""
    n = len(rows[0])
    a = [[sum(r[i] * r[j] for r in rows) for j in range(n)] + [sum(r[i] * v for r, v in zip(rows, y))] for i in range(n)]
    for i in range(n):
        piv = max(range(i, n), key=lambda k: abs(a[k][i]))
        a[i], a[piv] = a[piv], a[i]
        for k in range(n):
            if k != i:
                m = a[k][i] / a[i][i]
                a[k] = [u - m * v for u, v in zip(a[k], a[i])]
    return [a[i][n] / a[i][i] for i in range(n)]


# ---- the report ----

def pct(a, b, digits=2):
    return f"{100 * a / b:+.{digits}f} %"


def compile_costs(benches):
    """Compiling, dispatch, and the code's bytes of the whole run, by least squares over the caps and the benchmarks."""
    rows, compiling, dispatch, size, drows, check = [], [], [], [], [], collections.Counter()
    for b in benches:
        for cap in CAPS:
            prof = ov.Profile(b.seam / f"{b.name}.{cap}.cg")
            bmap = ov.BlockMap(b.seam / f"{b.name}.{cap}.map")
            blocks = read_items(b.seam / f"{b.name}.{cap}.items")
            n = len(blocks)
            items = sum(len(k["items"]) for k in blocks)
            mem = sum(i["memory"] for k in blocks for i in k["items"])
            exits = sum({"cond": 2, "cbz": 2, "itb": 2, "b": 1, "bl": 1, "seq": 1}.get(b.prog[k["items"][-1]["pc"]].kind, 0)
                        for k in blocks)
            rows.append((n, items, mem, exits))
            comp = prof.inclusive(r"^<sim_isa_armv8m::Armv8m>::write_block") + \
                prof.inclusive(r"^<sim::exec::block::BlockOut>::finish$")
            compiling.append(comp)
            size.append(bmap.blocks[-1][1] - bmap.blocks[0][0])
            if cap == 48:
                check["seam"] += comp
                check["tree"] += b.summary["whole"]["phases"]["compiling"]
        t = Variant(b, False, False).made("whole")
        drows.append((t["blocks"], t["chained"], 1))
        dispatch.append(b.summary["whole"]["phases"]["dispatch"])
    compiling = [x * check["tree"] / check["seam"] for x in compiling]
    c, s, d = regress(rows, compiling), regress(rows, size), regress(drows, dispatch)
    fit = [sum(x * y for x, y in zip(r, c)) for r in rows]
    worst = max(abs(f / y - 1) for f, y, r in zip(fit, compiling, rows))
    print("### What compiling costs\n\nLeast squares over the 20 benchmarks at the caps "
          f"{', '.join(map(str, CAPS))} (the whole run; {len(rows)} points):\n")
    print("| | a block | an instruction | more for an access | a direct exit |\n|---|---|---|---|---|")
    print("| compiling, host instructions | " + " | ".join(f"{x:,.0f}" for x in c) + " |")
    print("| code, bytes | " + " | ".join(f"{x:,.1f}" for x in s) + " |\n")
    print(f"The fit is within {100 * worst:.1f} % of each point, {100 * (sum(fit) / sum(compiling) - 1):+.1f} % in all; the "
          f"patch makes compiling at cap 48 {pct(check['seam'] - check['tree'], check['tree'])}, which the numbers leave out. At cap 48 today's "
          f"{sum(len(b.order) for b in benches):,} blocks hold "
          f"{sum(len(k['items']) for b in benches for k in b.order):,} instructions.")
    print(f"Dispatch: {d[0]:,.0f} a block, {d[1]:,.0f} a chained edge, {d[2]:,.0f} a run (least squares over the 20).\n")
    return c, s, d


def check_today(benches, todays):
    print("### The model against the measured counts, today's blocks\n")
    print("| | charge and js | give-backs | jumps of direct exits | flag stores |\n|---|---|---|---|---|")
    for run in RUNS:
        m, t = collections.Counter(), collections.Counter()
        for b, v in zip(benches, todays):
            pat = b.summary[run]["patterns"]
            m["charge"] += pat["budget checks/sub [r15+budget], max"] + pat["budget checks/js partial"]
            m["back"] += pat.get("budget checks/add [r15+budget], max - cost", 0)
            m["jump"] += pat["exits/jmp to the next block (chained)"]
            m["stores"] += b.runs[run]["stores"]
            t.update(v.total[run])
        print(f"| {run}, measured | " + " | ".join(f"{m[k]:,}" for k in ("charge", "back", "jump", "stores")) + " |")
        print(f"| {run}, model | " + " | ".join(f"{t[k]:,.0f}" for k in ("charge", "back", "jump", "stores")) + " |")
    print()


EVENTS = ("overwrites all four flags", "an access", "a clobber", "a test of a flag", "an exit", "the end of the known code")


def first_event(bench, pc):
    """What the code from PC does first with the flags that are in EFLAGS there, through B and BL; the flags it overwrote
    before it."""
    killed, n = 0, 0
    while True:
        i = bench.prog.get(pc)
        n += 1
        if i is None or not i.known or n > 96:
            return 5, killed
        if i.memory:
            return 1, killed
        if i.in_it or i.kind == "cond" or (i.kind == "seq" and i.reads):
            return 3, killed
        if i.kind in ("b", "bl"):
            pc = i.target
            continue
        if i.kind == "cbz":
            return 2, killed
        if i.kind != "seq":
            return 4, killed
        if i.written:
            killed |= i.written
            if killed == ALL:
                return 0, killed
            if any(x != "C" for x in i.places.values()) or i.clobber:
                return 2, killed  # a setter that keeps a flag stores it first
        elif i.clobber:
            return 2, killed
        pc = i.next


def edge_tables(benches):
    print("### The exits executed, by kind\n")
    kinds = ("B", "BL", "conditional taken", "conditional not taken", "CBZ or CBNZ taken", "CBZ or CBNZ not taken",
             "branch in an IT block", "the cap", "indirect or end")
    tables = {}
    for run in RUNS:
        rows = []
        for names in (("coremark",), ("aha-mont64",), ("nsichneu",), ("st",), None):
            t = collections.Counter()
            for b in benches:
                if names and b.name not in names:
                    continue
                r = b.runs[run]
                for pc, bl in b.blocks.items():
                    last, e = b.prog[bl["items"][-1]["pc"]], r["entries"][pc]
                    tk, fl = r["taken"].get(pc, 0), r["fall"].get(pc, 0)
                    if last.kind in ("b", "bl"):
                        t["B" if last.kind == "b" else "BL"] += tk
                    elif last.kind == "cond":
                        t["conditional taken"] += tk
                        t["conditional not taken"] += fl
                    elif last.kind == "cbz":
                        t["CBZ or CBNZ taken"] += tk
                        t["CBZ or CBNZ not taken"] += fl
                    elif last.kind == "itb":
                        t["branch in an IT block"] += tk + fl
                    elif last.kind == "seq":
                        t["the cap"] += fl
                    else:
                        t["indirect or end"] += e
            rows.append(t)
        tables[run] = rows
        print(f"The {'bench window' if run == 'window' else 'whole run'}:\n")
        print("| | CoreMark | aha-mont64 | nsichneu | st | all 20 |\n|---|---|---|---|---|---|")
        for k in kinds:
            print(f"| {k} | " + " | ".join(f"{t[k]:,} ({100 * t[k] / sum(t.values()):.1f} %)" for t in rows) + " |")
        print("| all | " + " | ".join(f"{sum(t.values()):,}" for t in rows) + " |\n")
    print("### The static guess (backward taken, forward not)\n")
    print("| | executed | right | a perfect static choice | the hits by kind: backward, forward, CBZ |\n"
          "|---|---|---|---|---|")
    for name in (*DETAIL, None):
        for run in RUNS:
            n = right = best = 0
            by = {k: [0, 0] for k in ("backward", "forward", "CBZ")}
            for b in benches:
                if name and b.name != name:
                    continue
                for pc, k in b.runs[run]["n"].items():
                    i = b.prog[pc]
                    if i.kind not in ("cond", "cbz"):
                        continue
                    p = b.runs[run]["p"].get(pc, 0)
                    hit = k * (p if static_guess(i) else 1 - p)
                    n, right, best = n + k, right + hit, best + k * max(p, 1 - p)
                    d = by["CBZ" if i.kind == "cbz" else "backward" if static_guess(i) else "forward"]
                    d[0], d[1] = d[0] + hit, d[1] + k
            print(f"| {name or 'all 20'}, {run} | {n:,} | {100 * right / n:.1f} % | {100 * best / n:.1f} % | " +
                  ", ".join(f"{100 * h / k:.1f} % of {k:,}" if k else "none" for h, k in by.values()) + " |")
    print("\n### What each edge's successor does first with the flags\n")
    print("Edges executed in the bench window, all 20, and the flag stores that today's code makes on them (the flags only in "
          "EFLAGS or constant at the exit); `go`: those of them the successor overwrites before that event.\n")
    print("| successor first | B and BL edges | their stores | go | conditional edges along the guess | their stores | go | "
          "against the guess | their stores |\n|---|---|---|---|---|---|---|---|---|")
    t = collections.defaultdict(collections.Counter)
    for b in benches:
        r, v = b.runs["window"], Variant(b, False, False)
        for pc, bl in b.blocks.items():
            last = b.prog[bl["items"][-1]["pc"]]
            if last.kind not in ("b", "bl", "cond", "cbz"):
                continue
            loc = end_places(v.formed[pc], v.formed[pc].live)
            for cnt, target, tk in ((r["taken"].get(pc, 0), last.target, True), (r["fall"].get(pc, 0), last.next, False)):
                if not cnt:
                    continue
                ev, killed = first_event(b, target)
                along = last.kind in ("b", "bl") or tk == static_guess(last)
                col = 0 if last.kind in ("b", "bl") else 1 if along else 2
                t[ev][col, "n"] += cnt
                t[ev][col, "s"] += cnt * sum(x in "HC" for x in loc)
                t[ev][col, "g"] += cnt * sum(x in "HC" and killed >> f & 1 for f, x in enumerate(loc))
    tot = collections.Counter()
    for ev in range(6):
        tot.update(t[ev])
    for name, c in [*((EVENTS[ev], t[ev]) for ev in range(6)), ("all", tot)]:
        print(f"| {name} | " + " | ".join(f"{c[k]:,}" for k in (
            (0, "n"), (0, "s"), (0, "g"), (1, "n"), (1, "s"), (1, "g"), (2, "n"), (2, "s"))) + " |")
    print()


def end_places(b, live):
    """The flags' places at the exits of B, one of today's blocks, as `walk` has them there."""
    loc = ["M"] * 4
    for k, i in enumerate(b.path):
        if i.memory:
            loc = ["M"] * 4
        if i.kind == "cond":
            need = [f for f in range(4) if COND_READS[i.cond >> 1] >> f & 1]
            if not (all(loc[f] == "C" for f in need) or all(loc[f] in "HB" for f in need)):
                loc = ["M"] * 4
        elif i.kind == "cbz":
            loc = ["C" if x == "C" else "M" for x in loc]
        elif i.kind == "seq" and i.written and live[k] and not i.in_it:
            to = i.places or {f: "H" for f in range(4) if i.written >> f & 1}
            if any(x != "C" for x in to.values()):
                loc = [x if x == "C" or f in to else "M" for f, x in enumerate(loc)]
            for f, x in to.items():
                loc[f] = x
        elif i.in_it or i.clobber:
            loc = ["C" if x == "C" and not i.in_it else "M" for x in loc]
    return loc


def loop_tables(benches):
    print("### Loops: the cycles of the edge graph\n")
    print("Each executed edge to its own or an earlier pc (of a direct branch), by the shortest cycle of executed direct "
          "edges through it, in instructions; the bench window.\n")
    print("| | back edges executed | own block: to 48 | several blocks: to 48 | 49 to 96 | longer | none (a call or return in "
          "between) |\n|---|---|---|---|---|---|---|")
    total = collections.Counter()
    for b in [*benches, None]:
        t = collections.Counter()
        if b is None:
            t = total
        else:
            r = b.runs["window"]
            graph, back = collections.defaultdict(list), []
            for pc, bl in b.blocks.items():
                last, n = b.prog[bl["items"][-1]["pc"]], len(bl["items"])
                for cnt, tgt in ((r["taken"].get(pc, 0), last.target), (r["fall"].get(pc, 0), last.next)):
                    if cnt and tgt in b.blocks:
                        graph[pc].append((tgt, n))
                        if tgt <= last.pc and last.kind != "bl":
                            back.append((pc, tgt, cnt, n))
            for pc, tgt, cnt, n in back:
                dist, heap = {tgt: 0}, [(0, tgt)]
                while heap:
                    d, u = heapq.heappop(heap)
                    if d > dist[u] or d > 4096:
                        continue
                    for v, w in graph[u]:
                        if d + w < dist.get(v, 1 << 30):
                            dist[v] = d + w
                            heapq.heappush(heap, (d + w, v))
                t["n"] += cnt
                if pc == tgt:
                    t["own"] += cnt
                elif pc not in dist:
                    t["none"] += cnt
                else:
                    size = dist[pc] + n
                    t["48" if size <= 48 else "96" if size <= 96 else "more"] += cnt
            total.update(t)
        if b is None or b.name in DETAIL:
            n = max(1, t["n"])
            print(f"| {b.name if b else 'all 20'} | {t['n']:,} | " + " | ".join(
                f"{t[k]:,} ({100 * t[k] / n:.1f} %)" for k in ("own", "48", "96", "more", "none")) + " |")
    print()


CONFIGS = [(inl, "conds" if c else "B, BL", rule, cap) for inl, c in ((True, False), (True, True))
           for rule in "abc" for cap in (48, 96)]
FALL = (True, "conds", "a", 48)


def label(c):
    return f"{'B, BL' if c[1] == 'B, BL' else 'and conditionals'} | ({c[2]}) | {c[3]}"


def report(profiles, seam, elf_dir):
    names = sorted(p.name.split(".")[0] for p in pathlib.Path(profiles).glob("*.whole.cg"))
    benches = [Bench(n, profiles, seam, elf_dir) for n in names]
    baseline(benches)
    todays = [Variant(b, False, False) for b in benches]
    check_today(benches, todays)
    c, s, d = compile_costs(benches)
    edge_tables(benches)
    loop_tables(benches)
    res = {}
    for b, t in zip(benches, todays):
        tt = t.traced()
        assert (tt["whole"]["blocks"], tt["whole"]["items"]) == (len(b.order), sum(len(k["items"]) for k in b.order)), b.name
        res[b.name, "today"] = {"granules": t.granules(), "ends": t.lengths(), "traced": tt}
        for cfg, oracle in [(c, o) for c in CONFIGS for o in (False, True)] + [(FALL, "fall")]:
            v = Variant(b, True, cfg[1] == "conds", cfg[2], cfg[3], oracle)
            free = {run: (v.total[run], v.made(run)) for run in RUNS}
            ends, vt, row = v.lengths(), None if oracle else v.traced(), {}
            for run in RUNS:
                row[run] = r = {"today": t.total[run]}
                for how, new, old in (("free", free[run], (t.total[run], t.made(run))),
                                      ("order", vt and (vt[run], vt[run]), (tt[run], tt[run]))):
                    if new is None:
                        continue
                    dm = {k: new[1][k] - old[1][k] for k in ("blocks", "items", "memory", "exits", "chained")}
                    r[how] = {
                        "delta": {f: new[0][f] - old[0][f] for f in (*FIELDS, "net", "entries")},
                        "compile": sum(x * dm[k] for x, k in zip(c, dm)),
                        "dispatch": d[0] * dm["blocks"] + d[1] * dm["chained"],
                        "bytes": sum(x * dm[k] for x, k in zip(s, dm)), "made": new[1], "made0": old[1]}
            row["ends"] = ends
            if vt:
                row["granules"] = v.granules()
            res[b.name, cfg, oracle] = row
        b.events = None
        print(b.name, file=sys.stderr, flush=True)
    print("### What compiling and dispatch cost today: the fit, in order, against the measured counts\n")
    for run in RUNS:
        m = [res[b.name, CONFIGS[0], False][run]["order"]["made0"] for b in benches]
        est = sum(x * r[k] for r in m for x, k in zip(c, ("blocks", "items", "memory", "exits")))
        disp = sum(d[0] * r["blocks"] + d[1] * r["chained"] + (d[2] if run == "whole" else 0) for r in m)
        ph = [b.summary[run]["phases"] for b in benches]
        print(f"- {run}: compiling {est:,.0f} against {sum(x['compiling'] for x in ph):,}; dispatch {disp:,.0f} against "
              f"{sum(x['dispatch'] for x in ph):,}; {sum(r['blocks'] for r in m):,.0f} blocks, "
              f"{sum(r['chained'] for r in m):,.0f} edges chained.")
    print()
    tables(benches, res)


def baseline(benches):
    base = dict(re.findall(r'^"([\w-]+)" = (\d+)', pathlib.Path("speed-baseline.toml").read_text(), re.M))
    worst = sorted((abs(b.summary["window"]["total"] / int(base[b.name]) - 1), b.name) for b in benches)[::-1]
    a, p = sum(b.summary["window"]["total"] for b in benches), sum(map(int, base.values()))
    print("### The collection against speed-baseline.toml\n")
    print(f"All 20, callgrind's window {a:,}, the baseline {p:,} ({pct(a - p, p, 3)}); the largest differences: " +
          ", ".join(f"{n} {pct(x, 1, 3)}" for x, n in worst[:4]) + " (absolute).\n")


def tables(benches, res):
    by = {b.name: b for b in benches}
    groups = [("CoreMark", ("coremark",)), ("aha-mont64", ("aha-mont64",)), ("nsichneu", ("nsichneu",)), ("st", ("st",)),
              ("all 20", tuple(by))]

    def total(names, run):
        return sum(by[n].summary[run]["total"] for n in names)

    def code(how):
        return lambda r, run: r[run][how]["delta"]["net"]

    def real(how):
        return lambda r, run: r[run][how]["delta"]["net"] + r[run][how]["compile"] + r[run][how]["dispatch"]

    def best(r, run):
        x = r[run]["free"]["delta"]
        return x["net"] - x["side_back"] - x["side_stores"]

    def table(run, rows):
        for what, oracle, f in rows:
            print(f"| {what}: variant | loop rule | cap | " + " | ".join(g for g, _ in groups) + " |\n" + "|---" *
                  (len(groups) + 3) + "|")
            for cfg in CONFIGS:
                print(f"| {label(cfg)} | " + " | ".join(
                    pct(sum(f(res[n, cfg, oracle], run) for n in names), total(names, run)) for _, names in groups) + " |")
            print()

    for run, title in (("window", "The bench window"), ("whole", "The whole run")):
        print(f"### {title}: the net, percent of its host instructions\n")
        print("Best: each conditional guessed as its majority goes, edges independent, the side exits' give-backs and flag "
              "stores free, compiling as today. Realistic: the static guess; compiling and dispatch counted; first with the "
              "edges independent, then in the trace's order. Generated code: the same without compiling and dispatch.\n")
        table(run, (("best", True, best), ("realistic, independent edges", False, real("free")),
                    ("realistic, in order", False, real("order")),
                    ("generated code, independent edges", False, code("free")),
                    ("generated code, in order", False, code("order")),
                    ("generated code, the majority's guess, independent edges", True, code("free"))))
    print("### Guesses: generated code in the window, variant 3, rule (a), cap 48, percent of the window\n")
    print("| guess | " + " | ".join(g for g, _ in groups) + " |\n" + "|---" * (len(groups) + 1) + "|")
    for what, o in (("backward taken, forward not", False), ("always on to the next instruction", "fall"),
                    ("each conditional's majority", True)):
        print(f"| {what} | " + " | ".join(
            pct(sum(code("free")(res[n, FALL, o], "window") for n in ns), total(ns, "window")) for _, ns in groups) + " |")
    print()
    for gname, ns in groups:
        print(f"### {gname}, the window, in order: host instructions by where they go, the static guess\n")
        print("| variant | loop rule | cap | block entries | charge | give-backs | jumps | flag stores | flag loads | "
              "computation dropped | side exits | their give-backs | their stores | net |\n" + "|---" * 14 + "|")
        t0 = collections.Counter()
        for n in ns:
            t0.update(res[n, CONFIGS[0], False]["window"]["today"])
        cols = ("entries", "charge", "back", "jump", "stores", "loads", "dropped", "sides", "side_back", "side_stores", "net")
        print("| today | | | " + " | ".join(f"{t0[k]:,.0f}" for k in cols) + " |")
        for cfg in CONFIGS:
            if cfg[1] != "conds" and cfg[2] != "a":
                continue  # (b) and (c) are the same: no cycle of B and BL alone
            t = collections.Counter()
            for n in ns:
                t.update(res[n, cfg, False]["window"]["order"]["delta"])
            print(f"| {label(cfg)} | " + " | ".join(f"{t[k]:+,.0f}" for k in cols) + " |")
        print()
    print("### The growth: the whole run, in order, the static guess\n")
    print("`windows`: how many times the window's gain in generated code pays for the whole run's growth of compiling and "
          "dispatch; the gate's window runs once.\n")
    print("| | variant | loop rule | cap | blocks | instructions | never executed | compiling | dispatch | code bytes | "
          "generated code | net | windows |\n" + "|---" * 13 + "|")
    for gname, ns in groups:
        m0 = collections.Counter()
        for n in ns:
            m0.update(res[n, CONFIGS[0], False]["whole"]["order"]["made0"])
        comp0 = sum(by[n].summary["whole"]["phases"]["compiling"] for n in ns)
        bytes0 = sum(b["bytes"] for n in ns for b in by[n].order)
        print(f"| {gname} | today | | | {m0['blocks']:,.0f} | {m0['items']:,.0f} | 0 % | {comp0:,} | | {bytes0:,} | | | |")
        for cfg in CONFIGS:
            if cfg[1] != "conds" and cfg[2] != "a":
                continue
            rs = [res[n, cfg, False]["whole"]["order"] for n in ns]
            gain = -sum(res[n, cfg, False]["window"]["order"]["delta"]["net"] for n in ns)
            m = {k: sum(r["made"][k] for r in rs) for k in ("blocks", "items", "cold")}
            comp, disp, net = (sum(f(r) for r in rs) for f in (
                lambda r: r["compile"], lambda r: r["dispatch"], lambda r: r["delta"]["net"]))
            print(f"| {gname} | {label(cfg)} | {pct(m['blocks'] - m0['blocks'], m0['blocks'], 1)} | "
                  f"{pct(m['items'] - m0['items'], m0['items'], 1)} | {100 * m['cold'] / m['items']:.1f} % | "
                  f"{comp:+,.0f} ({pct(comp, comp0, 1)}) | {disp:+,.0f} | "
                  f"{pct(sum(r['bytes'] for r in rs), bytes0, 1)} | {net:+,.0f} | {net + comp + disp:+,.0f} | "
                  f"{(comp + disp) / gain:.1f} |")
    print("\n### Per benchmark, in order and at best, percent\n")
    show = [c for c in CONFIGS if c[3] == 48 and (c[1] == "conds" or c[2] == "a")]
    for what, oracle, f, runs in (("realistic, in order", False, real("order"), RUNS),
                                  ("generated code, in order", False, code("order"), RUNS[:1]), ("best", True, best, RUNS)):
        for run in runs:
            print(f"| {what}, {run} | " + " | ".join(label(c).replace(" | ", " ") for c in show) + " |\n|---" + "|---" *
                  len(show) + "|")
            for b in benches:
                print(f"| {b.name} | " + " | ".join(
                    pct(f(res[b.name, c, oracle], run), b.summary[run]["total"]) for c in show) + " |")
            print()
    print("### Guest granules of 16 bytes: the blocks executed in the whole run, all 20, in order\n")
    print("| variant | loop rule | cap | blocks | granules a block, mean | median | 90 % | most | granules in several "
          "blocks | blocks a granule, mean | most |\n" + "|---" * 11 + "|")
    uniq = ["today", *(c for c in CONFIGS if c[1] == "conds" or c[2] == "a")]
    for cfg in uniq:
        per, share, cnt, summ, most = [], 0, 0, 0, 0
        for b in benches:
            p, of = (res[b.name, "today"] if cfg == "today" else res[b.name, cfg, False])["granules"]
            per += p
            share += sum(v > 1 for v in of.values())
            cnt, summ, most = cnt + len(of), summ + sum(of.values()), max(most, *of.values())
        per.sort()
        print(f"| {'today | | ' if cfg == 'today' else label(cfg)} | {len(per):,} | {sum(per) / len(per):.2f} | "
              f"{per[len(per) // 2]} | {per[len(per) * 9 // 10]} | {per[-1]} | {100 * share / cnt:.1f} % | {summ / cnt:.2f} | "
              f"{most} |")
    print("\n### How the hot paths end: block entries of the window, all 20, the static guess, independent edges\n")
    whys = ("a conditional", "a branch", "an indirect branch", "a loop, its head the block's start", "a loop, its head inside",
            "the cap")
    print("| variant | loop rule | cap | " + " | ".join(whys) + " |\n" + "|---" * 9 + "|")
    for cfg in uniq:
        e = collections.Counter()
        for b in benches:
            e.update((res[b.name, "today"] if cfg == "today" else res[b.name, cfg, False])["ends"])
        print(f"| {'today | | ' if cfg == 'today' else label(cfg)} | " + " | ".join(
            f"{e[w]:,.0f} ({100 * e[w] / sum(e.values()):.1f} %)" for w in whys) + " |")


def main(argv):
    match argv:
        case ["collect", profile, items, elf_dir, out]:
            collect(profile, items, elf_dir, out)
        case ["report", profiles, seam, elf_dir]:
            report(profiles, seam, elf_dir)
        case _:
            sys.exit(__doc__)


if __name__ == "__main__":
    main(sys.argv[1:])
