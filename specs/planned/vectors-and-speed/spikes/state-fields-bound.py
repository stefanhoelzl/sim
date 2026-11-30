#!/usr/bin/env -S uv run --no-project --script
"""Bounds of feature 6's two changes from feature 5's profiles (spikes/state-fields-bound.md): evidence, not a tool
of x.

  state-fields-bound.py OUT [BENCH]    OUT is the directory of `overhead.py collect`; the bench window of every
                                       benchmark. BENCH, a results JSON of `./x bench`, adds the stall bound: each
                                       benchmark's host IPC turns its window's instructions into cycles.

It reuses overhead.py's parsing and classification and adds, for each executed run of flag stores, its case, its
host instructions today and in the packed layout (best and realistic), and whether rax holds a live value there;
for each flag load group, today's and the packed layout's count; and, for narrow fields, the DWORD reads of a state
word whose last write in the block is a byte `setcc`.
"""
import collections, importlib.util, json, pathlib, re, sys

HERE = pathlib.Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("overhead", HERE.parent / "overhead" / "overhead.py")
ov = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ov)

FLAGS = ov.FLAGS  # n, z, c, v
AH_FLAGS = ("n", "z", "c")  # lahf: SF bit 7, ZF bit 6, CF bit 0 of AH; V in AL (seto al)
CASES = ["all four from EFLAGS, C normal", "all four from EFLAGS, C inverted", "mixed: EFLAGS and constants",
         "mixed: EFLAGS, others in their words", "single flag", "constant"]
RAX = {"rax", "eax", "ax", "al", "ah"}
SAVE_RAX = 2  # realistic: mov ecx,eax before and mov eax,ecx after, where rax is live
SCAN_LIMIT = 400  # instructions followed by the liveness scan, over jumps


# ---- the packed store's cost ----

VARIANTS = {"C": False, "NOT C": True}  # the packed word's bit 8 holds C (the design note), or NOT C (x86's borrow)


def packed_cost(host, inverted, consts, c_inv):
    """(best, realistic, uses rax) of storing, in the packed layout, the flags HOST from EFLAGS (C inverted if
    INVERTED) and the constants CONSTS {flag: value}; every other flag stays in the word and must be kept. C_INV:
    the word holds NOT C, so a `cmc` is needed where CF holds C."""
    hz = [f for f in AH_FLAGS if f in host]
    k0 = [f for f in AH_FLAGS if consts.get(f) is False]
    k1 = [f for f in AH_FLAGS if consts.get(f) is True]
    kept = [f for f in AH_FLAGS if f not in host and f not in consts]
    v = "host" if "v" in host else "const" if "v" in consts else "kept"
    if not hz:
        # No lahf: the AH byte by immediates on memory, V by its own byte.
        if not kept and (k0 or k1) and v == "const":
            return 1, 1, False  # mov WORD [w], imm
        ah = (1 if not kept and (k0 or k1) else (1 if k0 else 0) + (1 if k1 else 0))
        vb = 0 if v == "kept" else 1  # seto BYTE [w] or mov BYTE [w], imm
        return ah + vb, ah + vb, False
    cmc = 1 if "c" in hz and inverted != c_inv else 0
    if kept:
        if len(hz) == 1:
            # setcc cl ; [shl cl, bit] ; and BYTE [w+1], ~bit ; or BYTE [w+1], cl: no lahf, no rax
            ah = 3 + (0 if hz == ["c"] else 1) + (1 if k0 else 0) + (1 if k1 else 0)
            vb = 0 if v == "kept" else 1
            return ah + vb, ah + vb, False
        # lahf ; [cmc] ; and ah, m ; [or ah, ones] ; and BYTE [w+1], ~m ; or BYTE [w+1], ah ; V by its own byte
        n = 1 + cmc + 1 + (1 if k1 else 0) + 2 + (0 if v == "kept" else 1)
        return n, n, True
    # lahf ; [cmc] ; [and ah, mask] ; [or ah, ones] ; [seto al | mov al, imm] ; mov [w], ax | mov [w+1], ah
    base = 1 + cmc + (1 if k1 else 0) + (0 if v == "kept" else 1) + 1
    best = base + (1 if k0 else 0)  # the mask only where a constant 0 must clear a bit
    real = base + 1  # `and ah, 0xC1`: AF, PF, and bit 1 cleared for every reader
    return best, real, True


def case_of(host, consts):
    if not host:
        return "constant"
    if len(host) + len(consts) == 1:
        return "single flag"
    if len(host) == 4:
        return None  # C normal or inverted, by the caller
    if len(host) + len(consts) == 4:
        return "mixed: EFLAGS and constants"
    return "mixed: EFLAGS, others in their words"


# ---- rax liveness ----

REG = re.compile(r"\b(rax|eax|ax|al|ah)\b")
WRITE_ONLY = {"mov", "movzx", "movsx", "movsxd", "lea", "pop", "lzcnt", "tzcnt", "popcnt", "movabs"}
READS_RAX = {"cdq", "cqo", "cdqe", "cwde", "div", "idiv", "mul", "sahf", "cmpxchg", "call", "xlat"}


def rax_effect(i):
    """'read', 'kill', or None for instruction I."""
    if i.mn in READS_RAX or (i.mn == "imul" and len(i.ops) == 1):
        return "read"
    m = ov.MEM.search(i.text)
    if m and REG.search(m.group(1)):
        return "read"
    if any(REG.search(o) for o in i.ops[1:]):
        return "read"
    dst = i.op(0)
    if dst in RAX:
        if dst in ("eax", "rax") and (i.mn in WRITE_ONLY or (i.mn in ("xor", "sub") and i.op(1) == dst)):
            return "kill"
        if i.mn in WRITE_ONLY or i.mn.startswith("set") or i.mn == "lahf":
            return None  # a partial write: the rest of rax is kept
        return "read"
    return None


def rax_live(blocks, start, k):
    """Whether rax is read before written on some path from instruction K of the block at START: True, False, or
    'unknown' where the scan leaves the known code or its limit."""
    todo, seen, steps, unknown = [(start, k)], set(), 0, False
    while todo:
        b, k = todo.pop()
        insns = blocks[b]
        while True:
            if (b, k) in seen:
                break
            seen.add((b, k))
            steps += 1
            if steps > SCAN_LIMIT:
                return "unknown"
            if k >= len(insns):
                break
            i = insns[k]
            e = rax_effect(i)
            if e == "read":
                return True
            if e == "kill":
                break
            if i.mn.startswith("j"):
                t = i.imm(0)
                if t is None:  # jmp rcx, jmp [table]: the target block's entry reads no scratch register
                    break
                index = {x.addr: n for n, x in enumerate(insns)}
                if t in index:
                    nxt = (b, index[t])
                elif t in blocks:
                    nxt = (t, 0)
                else:
                    unknown = True
                    nxt = None
                if i.mn == "jmp":
                    if nxt:
                        todo.append(nxt)
                    break
                if nxt:
                    todo.append(nxt)
            if i.mn == "ret":
                break
            k += 1
    return "unknown" if unknown else False


# ---- the flag loads ----

# kind: (today, {variant: packed}), each in host instructions; the packed sequences in the comments.
LOADS = {
    # mov ah,[w+1] ; sahf ; cmc, then ja | mov ah,[w+1] ; sahf, then ja (CF already NOT C)
    "HI: mov, mov, xor, and": (4, {"C": 3, "NOT C": 2}),
    "GT: mov, xor, or": (3, {"C": 3, "NOT C": 3}),  # mov ax,[w] ; add al,0x7f ; sahf, then jg
    "GE: mov, xor": (2, {"C": 3, "NOT C": 3}),  # mov ax,[w] ; add al,0x7f ; sahf, then jge
    "one flag: cmp [w],0": (1, {"C": 1, "NOT C": 1}),  # test BYTE [w+1], bit | cmp BYTE [w], 0
    "carry in, C: bt [c],0": (1, {"C": 1, "NOT C": 2}),  # bt WORD [w],8 | bt WORD [w],8 ; cmc
    "carry in, NOT C: bt [c],0 ; cmc": (2, {"C": 2, "NOT C": 1}),  # bt WORD [w],8 ; cmc | bt WORD [w],8
    # movzx r,BYTE [w+1] ; and r,1 | movzx r,BYTE [w+1] ; and r,1 ; xor r,1
    "carry value: mov r,[c]": (1, {"C": 2, "NOT C": 3}),
}


def load_groups(insns, labels, fields):
    """(kind, first index) of each group of flag loads."""
    def f(x):
        return fields.get(insns[x].disp) if 0 <= x < len(insns) and insns[x].base == "r14" \
            and insns[x].index is None else None
    out, k = [], 0
    while k < len(insns):
        if not labels[k].startswith("flag loads"):
            k += 1
            continue
        i = insns[k]
        if i.mn == "mov" and f(k) == "c" and f(k + 1) == "z":
            kind, size = "HI: mov, mov, xor, and", 4
        elif i.mn == "mov" and f(k) == "n" and f(k + 1) == "v" and insns[k + 1].mn == "xor":
            if f(k + 2) == "z" and insns[k + 2].mn == "or":
                kind, size = "GT: mov, xor, or", 3
            else:
                kind, size = "GE: mov, xor", 2
        elif i.mn == "cmp":
            kind, size = "one flag: cmp [w],0", 1
        elif i.mn == "bt" and k + 1 < len(insns) and insns[k + 1].mn == "cmc":
            kind, size = "carry in, NOT C: bt [c],0 ; cmc", 2
        elif i.mn == "bt":
            kind, size = "carry in, C: bt [c],0", 1
        elif i.mn == "mov" and f(k) == "c":
            kind, size = "carry value: mov r,[c]", 1
        else:
            sys.exit(f"an unknown flag load at {i.addr:#x}: {i.text}")
        out.append((kind, k))
        k += size
    return out


# ---- narrow fields ----

TESTS = {"cmp", "bt", "test"}


def is_read(i):
    return i.mn in TESTS or not i.mem_dst


def store_wide_reads(insns, fields):
    """(index, 'in block' | 'first in block', field) of each DWORD read of a state word whose last write before it
    in the block, in address order, is a byte setcc ('in block'), or, for a flag's word, that has no write before
    it in the block ('first in block': its last write was in an earlier block)."""
    out = []
    for k, i in enumerate(insns):
        if i.base != "r14" or i.index is not None or i.disp not in fields or "DWORD" not in i.text or not is_read(i):
            continue
        last = None
        for j in range(k - 1, -1, -1):
            x = insns[j]
            if x.base == "r14" and x.index is None and x.disp == i.disp and not is_read(x):
                last = x
                break
        if last is None:
            if fields[i.disp] in FLAGS:
                out.append((k, "first in block", fields[i.disp]))
        elif last.mn.startswith("set"):
            out.append((k, "in block", fields[i.disp]))
    return out


# ---- per benchmark ----

def counters():
    return collections.Counter()


def analyze(out, bench, cache):
    prof, bmap = ov.Profile(out / f"{bench}.window.cg"), ov.BlockMap(out / f"{bench}.window.map")
    fields = bmap.fields
    blocks = {start: ov.disassemble(code, start, cache) for start, end, pc, code in bmap.blocks}
    r = {"window": prof.total, "generated": 0, "today": counters(), "execs": counters(), "rax": counters(),
         "rax_cost": 0, "loads_today": counters(), "pairs": counters(), "split_runs": 0, "reads_as_stores": 0}
    for v in VARIANTS:
        r[f"best {v}"], r[f"real {v}"], r[f"loads {v}"] = counters(), counters(), counters()
    for start, end, pc, code in bmap.blocks:
        if not any(prof.addr.get(a, 0) for a in range(start, end)):
            continue
        insns = blocks[start]
        labels = ov.classify(insns, fields)
        count = [prof.addr.get(i.addr, 0) for i in insns]
        r["generated"] += sum(count)
        # overhead.py labels an instruction whose first operand is a flag word a store; cmp and bt only read it.
        for x, i in enumerate(insns):
            if labels[x].startswith("flag stores") and i.mn in TESTS:
                labels[x] = "flag loads/" + i.mn
                r["reads_as_stores"] += count[x]
        k = 0
        while k < len(insns):
            if not labels[k].startswith("flag stores"):
                k += 1
                continue
            j, run, n = k, [], count[k]
            while j < len(insns) and labels[j].startswith(("flag stores", "ITSTATE stores")):
                if count[j] != n:  # a jump enters the run here: the rest is a run of its own
                    r["split_runs"] += 1
                    break
                if labels[j].startswith("flag stores"):
                    run.append(j)
                j += 1
            if n:
                host, consts, inverted = set(), {}, False
                for x in run:
                    i, f = insns[x], fields[insns[x].disp]
                    if i.mn.startswith("set"):
                        host.add(f)
                        inverted |= f == "c" and i.mn == "setae"
                    else:
                        consts[f] = i.imm(1) == 1
                case = case_of(host, consts) or \
                    ("all four from EFLAGS, C inverted" if inverted else "all four from EFLAGS, C normal")
                r["today"][case] += n * len(run)
                r["execs"][case] += n
                live = None
                for v, c_inv in VARIANTS.items():
                    best, real, uses_rax = packed_cost(host, inverted, consts, c_inv)
                    if uses_rax and live is None:
                        live = rax_live(blocks, start, j)
                    save = SAVE_RAX if uses_rax and live is not False else 0
                    r[f"best {v}"][case] += best * n
                    r[f"real {v}"][case] += (real + save) * n
                    if v == "C":
                        r["rax_cost"] += save * n
                state = "not used" if live is None else "unknown" if live == "unknown" else \
                    "live" if live else "dead"
                r["rax"][f"{case}: rax {state}"] += n
            k = j
        for kind, x in load_groups(insns, labels, fields):
            today, packed = LOADS[kind]
            r["loads_today"][kind] += today * count[x]
            for v in VARIANTS:
                r[f"loads {v}"][kind] += packed[v] * count[x]
        for x, where, f in store_wide_reads(insns, fields):
            r["pairs"][f"{where}: {f}"] += count[x]
    return r


def pct(a, b):
    return f"{100 * a / b:+.2f} %" if b else "-"


def delta(r, key, base):
    return sum(r[key].values()) - sum(r[base].values())


def main(argv):
    if len(argv) not in (1, 2):
        sys.exit(__doc__)
    out = pathlib.Path(argv[0])
    cache = {"dir": out}
    benches = sorted(p.name.split(".")[0] for p in out.glob("*.window.cg"))
    res = {b: analyze(out, b, cache) for b in benches}
    total = {}
    for r in res.values():
        for key, v in r.items():
            total[key] = total[key] + v if key in total else (counters() + v if isinstance(v, dict) else v)
    cols = [(b, res[b]) for b in ov.TWO] + [(f"all {len(benches)}", total)]
    head = "| | " + " | ".join(n for n, _ in cols) + " |\n" + "|---" * (len(cols) + 1) + "|"
    print("## The flag stores by case\n\nExecuted runs; host instructions today; packed with C, best / realistic; "
          "packed with NOT C, best / realistic.\n")
    print(head)
    for case in CASES:
        print(f"| {case} | " + " | ".join(
            f"{r['execs'][case]:,}; {r['today'][case]:,}; {r['best C'][case]:,} / {r['real C'][case]:,}; "
            f"{r['best NOT C'][case]:,} / {r['real NOT C'][case]:,}" for _, r in cols) + " |")
    print("\n## rax at the runs (executed runs)\n")
    print(head)
    for key in sorted(total["rax"]):
        print(f"| {key} | " + " | ".join(f"{r['rax'][key]:,}" for _, r in cols) + " |")
    print("\n## The packed stores' change in host instructions\n")
    print(head)
    for v in VARIANTS:
        for name in ("best", "real"):
            for base, label in (("generated", "of the generated code"), ("window", "of the window")):
                print(f"| packed with {v}, {name}, {label} | " + " | ".join(
                    f"{delta(r, f'{name} {v}', 'today'):+,} ({pct(delta(r, f'{name} {v}', 'today'), r[base])})"
                    for _, r in cols) + " |")
    print(f"| saving rax, in the realistic rows | " + " | ".join(f"{r['rax_cost']:,}" for _, r in cols) + " |")
    print(f"| flag stores today | " + " | ".join(f"{sum(r['today'].values()):,}" for _, r in cols) + " |")
    print(f"| generated code / window | " + " | ".join(f"{r['generated']:,} / {r['window']:,}" for _, r in cols)
          + " |")
    print(f"| runs split where a jump enters them | " + " | ".join(f"{r['split_runs']}" for _, r in cols) + " |")
    print(f"| cmp, bt of a flag word that overhead.py counts as flag stores | " +
          " | ".join(f"{r['reads_as_stores']:,}" for _, r in cols) + " |")
    print("\n## The flag loads\n\nHost instructions today; packed with C; packed with NOT C.\n")
    print(head)
    for kind in LOADS:
        print(f"| {kind} | " + " | ".join(
            f"{r['loads_today'][kind]:,}; {r['loads C'][kind]:,}; {r['loads NOT C'][kind]:,}" for _, r in cols) + " |")
    for v in VARIANTS:
        for base, label in (("generated", "of the generated code"), ("window", "of the window")):
            print(f"| change, packed with {v}, {label} | " + " | ".join(
                f"{delta(r, f'loads {v}', 'loads_today'):+,} ({pct(delta(r, f'loads {v}', 'loads_today'), r[base])})"
                for _, r in cols) + " |")
    print("\n## Narrow fields: executed DWORD reads of a state word after a byte setcc to it\n")
    print(head)
    for key in sorted(total["pairs"]):
        print(f"| {key} | " + " | ".join(f"{r['pairs'][key]:,}" for _, r in cols) + " |")
    print(f"| in block, all | " + " | ".join(
        f"{sum(c for k, c in r['pairs'].items() if k.startswith('in block')):,}" for _, r in cols) + " |")
    print("\n## Per benchmark: stores and loads together, the change as a share of the window\n")
    print("| benchmark | window | with C: best | with C: realistic | with NOT C: best | with NOT C: realistic "
          "| in-block pairs |\n|---|---|---|---|---|---|---|")
    for b in benches + ["all"]:
        r = total if b == "all" else res[b]
        cells = []
        for v in VARIANTS:
            for name in ("best", "real"):
                d = delta(r, f"{name} {v}", "today") + delta(r, f"loads {v}", "loads_today")
                cells.append(f"{d:+,} ({pct(d, r['window'])})")
        pairs = sum(c for k, c in r["pairs"].items() if k.startswith("in block"))
        print(f"| {b} | {r['window']:,} | " + " | ".join(cells) + f" | {pairs:,} |")
    if len(argv) == 2:
        stall_bound(res, json.loads(pathlib.Path(argv[1]).read_text())["runs"])


STALL = (11, 15)  # cycles of a failed store forwarding: Zen 4 about 11 (Agner Fog, microarchitecture.pdf §24.17)


def stall_bound(res, runs):
    """Each benchmark's in-block pairs times STALL cycles, against its window's cycles at its host IPC."""
    print("\n## Narrow fields: the stall bound\n\nThe window's cycles are its host instructions over the host IPC "
          "of the benchmark's `./x bench` run.\n")
    print("| benchmark | host IPC | window cycles | in-block pairs | at 11 cycles | at 15 cycles |\n"
          "|---|---|---|---|---|---|")
    tc = tp = 0
    for b, r in res.items():
        ipc = runs[b]["emu_instructions"] / runs[b]["emu_cycles"]
        c = r["window"] / ipc
        p = sum(v for k, v in r["pairs"].items() if k.startswith("in block"))
        tc, tp = tc + c, tp + p
        print(f"| {b} | {ipc:.2f} | {c:,.0f} | {p:,} | " +
              " | ".join(f"{100 * s * p / c:.1f} %" for s in STALL) + " |")
    print(f"| all | | {tc:,.0f} | {tp:,} | " + " | ".join(f"{100 * s * tp / tc:.1f} %" for s in STALL) + " |")


if __name__ == "__main__":
    main(sys.argv[1:])
