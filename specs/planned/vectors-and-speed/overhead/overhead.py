#!/usr/bin/env -S uv run --no-project --script
"""The translator's overhead profile (specs/planned/vectors-and-speed/overhead-profile.md): evidence, not a tool of x.

  overhead.py collect PROFILE ELF_DIR OUT    callgrind runs of the example `profile` on every ELF of ELF_DIR
  overhead.py report OUT                     the phase split and the generated code's categories, as Markdown
  overhead.py hot OUT BENCHMARK ELF          the ten hottest blocks of the window, guest and host code

`collect` runs valgrind's callgrind twice per benchmark, the whole run and the bench window
(`--toggle-collect=*profile::window*`), each with `--dump-instr=yes` and `--smc-check=all` (the default ignores changed
code in a file's map, as the arena's is); each run writes its block map. The files go
to OUT/<benchmark>.{whole,window}.{cg,map}. `report` and `hot` read them and disassemble the block map's code with
objdump; the field offsets come from the map (the example's offset_of!), none is written here.
"""
import collections, json, pathlib, re, subprocess, sys

TIMEOUT = 900  # seconds, of each external command
ARM_OBJDUMP = pathlib.Path.home() / ".cache/sim-dev/bin/arm-none-eabi-objdump"
TWO = ("coremark", "nsichneu")  # the backlog's two
FLAGS = ("n", "z", "c", "v")
UNMAPPED = ("r8", "r9", "r10", "r11", "r12")
BLOCK_CAP = 48  # translator.md, BLOCK_CAP

PHASES = ["start and ELF load", "compiling", "dispatch", "stubs", "generated code", "slow paths"]
CATEGORIES = ["guest work", "flag stores", "flag loads", "R8-R12 loads", "R8-R12 stores", "ITSTATE stores",
              "other state words", "region checks", "alignment checks", "access moves", "LDM staging",
              "indirect table", "exits", "budget checks", "slow-path glue"]


def run(argv, cwd=None):
    """The stdout of ARGV; a failure exits with its last line."""
    r = subprocess.run([str(a) for a in argv], cwd=cwd, stdin=subprocess.DEVNULL, capture_output=True, text=True,
                       timeout=TIMEOUT)
    if r.returncode:
        sys.exit(f"{argv[0]}: exit {r.returncode}: {(r.stderr or r.stdout).strip().splitlines()[-1:]}")
    return r.stdout


# ---- collect ----

def collect(profile, elf_dir, out):
    out.mkdir(parents=True, exist_ok=True)
    profile = pathlib.Path(profile).resolve()
    for elf in sorted(pathlib.Path(elf_dir).glob("*.elf")):
        for kind, extra in (("whole", []), ("window", ["--toggle-collect=*profile::window*"])):
            stem = f"{elf.stem}.{kind}"
            run(["valgrind", "--tool=callgrind", "--smc-check=all", "--dump-instr=yes", *extra,
                 f"--callgrind-out-file={stem}.cg", profile, elf.resolve(), f"{stem}.map"], cwd=out)
        print(elf.stem, flush=True)


# ---- the callgrind file ----

class Profile:
    """A callgrind file: the self cost of each instruction address, each function's self cost, and the inclusive
    cost of each call edge."""

    def __init__(self, path):
        self.addr = collections.Counter()
        self.fn_self = collections.Counter()
        self.edges = collections.Counter()
        names, fn, cfn, npos, prev, call, self.total = {}, None, None, 1, [0], False, None

        def name(spec):
            m = re.match(r"\((\d+)\)(?: (.*))?$", spec)
            if not m:
                return spec
            if m.group(2) is not None:
                names[m.group(1)] = m.group(2)
            return names[m.group(1)]

        for line in open(path):
            line = line.rstrip("\n")
            if not line or line[0] == "#":
                continue
            if line[0].isdigit() or line[0] in "+-*":
                parts, pos = line.split(), []
                for k in range(npos):
                    tok = parts[k]
                    pos.append(prev[k] if tok == "*" else prev[k] + int(tok, 0) if tok[0] in "+-" else int(tok, 0))
                prev = pos
                cost = int(parts[npos]) if len(parts) > npos else 0
                if call:
                    self.edges[fn, cfn] += cost
                    call = False
                else:
                    self.fn_self[fn] += cost
                    self.addr[pos[0]] += cost
            elif line.startswith("fn="):
                fn = name(line[3:])
            elif line.startswith("cfn="):
                cfn = name(line[4:])
            elif line.startswith("calls="):
                call = True
            elif line.startswith("positions:"):
                npos = len(line.split()) - 1
                prev = [0] * npos
            elif line.startswith("totals:"):
                self.total = int(line.split()[1])
        assert sum(self.addr.values()) == self.total, (path, sum(self.addr.values()), self.total)

    def functions(self, pattern):
        """The functions whose name matches PATTERN."""
        return {f for f in self.fn_self if f and re.search(pattern, f)} | \
               {c for (_, c) in self.edges if c and re.search(pattern, c)}

    def inclusive(self, pattern):
        """The inclusive cost of the functions matching PATTERN, counted at their calls from other functions."""
        fns = self.functions(pattern)
        return sum(cost for (f, c), cost in self.edges.items() if c in fns and f not in fns)


# ---- the block map ----

class BlockMap:
    def __init__(self, path):
        self.fields, self.blocks = {}, []
        for line in open(path):
            word, *rest = line.split()
            if word == "cycles":
                self.cycles, self.window_cycles = int(rest[0]), int(rest[1])
            elif word == "arena":
                self.arena = (int(rest[0], 16), int(rest[1], 16))
            elif word == "field":
                self.fields[int(rest[1])] = rest[0]
            elif word == "block":
                start, end, pc = (int(x, 16) for x in rest[:3])
                self.blocks.append((start, end, pc, bytes.fromhex(rest[3])))


# ---- disassembly and classification ----

MEM = re.compile(r"\[([^\]]+)\]")


class Insn:
    def __init__(self, addr, text):
        self.addr = addr
        self.text = text = text.split("#")[0].strip()
        toks = text.split()
        while toks and toks[0].startswith(("rex", "data16", "bnd", "notrack")):
            toks.pop(0)
        self.mn = toks[0] if toks else ""
        self.ops = " ".join(toks[1:]).split(",") if len(toks) > 1 else []
        self.base = self.index = None
        self.disp = 0
        m = MEM.search(text)
        if m:
            for term in re.findall(r"[+-]?[^+-]+", m.group(1)):
                t = term.lstrip("+")
                if "*" in t:
                    self.index = t.split("*")[0]
                elif re.fullmatch(r"-?0x[0-9a-f]+|-?\d+", t):
                    self.disp += int(t, 0)
                elif self.base is None:
                    self.base = t
        self.mem_dst = bool(self.ops) and "[" in self.ops[0]

    def op(self, k):
        return self.ops[k].strip() if len(self.ops) > k else ""

    def imm(self, k):
        try:
            return int(self.op(k), 0)
        except ValueError:
            return None


def disassemble(code, start, cache):
    """The instructions of CODE at host address START (objdump, Intel syntax)."""
    key = (start, code)
    if key not in cache:
        path = cache["dir"] / f"{start:x}.bin"
        path.write_bytes(code)
        out = run(["objdump", "-D", "-b", "binary", "-mi386:x86-64", "-M", "intel", f"--adjust-vma={start:#x}", path])
        path.unlink()
        insns = []
        for line in out.splitlines():
            parts = line.split("\t")
            m = re.match(r"\s*([0-9a-f]+):$", parts[0])
            if m and len(parts) >= 3:
                insns.append(Insn(int(m.group(1), 16), parts[2]))
        cache[key] = insns
    return cache[key]


R32 = {"eax", "ecx", "edx", "ebx", "ebp", "esi", "edi", "r8d", "r9d", "r10d", "r11d", "r12d", "r13d"}


def is_host_read(i):
    return i.base == "rdx" and i.index == "rcx" and not i.mem_dst


def is_jmp(insns, k):
    """Whether instruction K is an unconditional jump to an address."""
    return 0 <= k < len(insns) and insns[k].mn == "jmp" and insns[k].imm(0) is not None


def is_budget(i, mn):
    """Whether I is MN (`sub` or `add`) of a constant in the budget's word (block.rs begin, give_back)."""
    return i.mn == mn and i.base == "r15" and i.index is None and i.mem_dst and i.imm(1) is not None


def is_exit(insns, k):
    """Whether instruction K is the jump of a direct exit: chained, out of the block or to its start, or to the cold
    path that asks to chain it (block.rs exit_direct, Cold::Unchained)."""
    if not is_jmp(insns, k):
        return False
    target = insns[k].imm(0)
    if not insns[0].addr < target <= insns[-1].addr:
        return True
    at = next((j for j, i in enumerate(insns) if i.addr == target), None)
    return at is not None and at + 1 < len(insns) and insns[at + 1].mn == "lea" and insns[at + 1].base == "rip"


def classify(insns, fields):
    """A label 'category/pattern' for each instruction; the patterns are the report's list."""
    n = len(insns)
    label = [None] * n

    def mark(k, what):
        if 0 <= k < n and label[k] is None:
            label[k] = what

    def field(i):
        return fields.get(i.disp) if i.base == "r14" and i.index is None else None

    for k, i in enumerate(insns):
        nxt = insns[k + 1] if k + 1 < n else None
        # The indirect table (block.rs exit_indirect): mov ecx,eax; shr; and; shl; cmp [r15+rcx+t],eax; jne;
        # jmp [r15+rcx+t+8].
        if i.mn == "cmp" and i.base == "r15" and i.index == "rcx":
            for j in range(k - 4, k + 3):
                mark(j, "indirect table/lookup")
        # The budget: sub [r15+budget], max; js partial at a block's start (block.rs begin); add [r15+budget], max - cost
        # at an exit that costs less (give_back).
        if is_budget(i, "sub"):
            mark(k, "budget checks/sub [r15+budget], max")
            mark(k + 1, "budget checks/js partial")
        if is_budget(i, "add"):
            mark(k, "budget checks/add [r15+budget], max - cost")
        if is_exit(insns, k):
            mark(k, "exits/jmp to the next block (chained)")
        # The region check (memory.rs check): lea ecx,[rax-base]; cmp ecx,last; ja.
        if i.mn == "lea" and i.op(0) == "ecx" and i.base == "rax" and i.index is None and nxt \
                and nxt.mn == "cmp" and nxt.op(0) == "ecx" and k + 2 < n and insns[k + 2].mn == "ja":
            for j, what in ((k, "lea ecx,[rax-base]"), (k + 1, "cmp ecx,last"), (k + 2, "ja")):
                mark(j, f"region checks/{what}")
        if i.mn == "mov" and i.op(0).startswith("r") and i.op(0)[1:].isalpha() and i.base == "r15" \
                and i.index is None and "QWORD" in i.text:
            mark(k, "region checks/mov r64,[r15+region host address]")
        if is_host_read(i) and nxt and nxt.mn == "jmp" and nxt.imm(0) is not None:
            mark(k + 1, "region checks/jmp back from the flash path")
        # The alignment check: test eax,1|3; jne.
        if i.mn == "test" and i.op(0) in R32 and i.imm(1) in (1, 3) and nxt and nxt.mn in ("jne", "jnz"):
            mark(k, "alignment checks/test r32,1|3")
            mark(k + 1, "alignment checks/jne")
        # The slow-path call (block.rs slow_call).
        if i.mn == "call":
            mark(k - 1, "slow-path glue/movabs rax,function")
            mark(k, "slow-path glue/call rax")
        if i.mn in ("push", "pop"):
            mark(k, "slow-path glue/push, pop of the map")
        if i.mn == "lea" and i.op(0) == "rsp" and i.disp in (8, -8):
            mark(k, "slow-path glue/lea rsp,[rsp+-8]")
        if i.mn == "mov" and i.op(0) == "rdi" and i.op(1) == "r15":
            mark(k - 1, "slow-path glue/mov edx,access")
            mark(k - 2, "slow-path glue/mov esi,eax")
            mark(k, "slow-path glue/mov rdi,r15")
        if i.mn == "bt" and i.op(0) == "rax" and i.imm(1) == 32:
            mark(k, "slow-path glue/bt rax,32")
            mark(k + 1, "slow-path glue/jc fault")
            if k + 2 < n and insns[k + 2].mn == "jmp":
                mark(k + 2, "slow-path glue/jmp back")
        if i.mn == "mov" and i.op(0) == "ecx" and i.op(1) == "edx" and nxt and nxt.mn in ("push", "mov"):
            mark(k, "slow-path glue/mov ecx,edx")
        # LDM's stage (memory.rs load_multiple).
        if (i.mn == "lea" and i.op(0) == "rsp" and i.disp in (64, -64)) or (i.base == "rsp" and i.mn == "mov"):
            mark(k, "LDM staging/the stage's frame and words")
        # The exits' cold code (block.rs leave, write_cold).
        if i.base == "r15" and i.mem_dst and i.mn == "mov":
            mark(k, "exits/mov [r15+pc|reason|patch]")
        if i.mn == "movabs" and i.op(0) == "rcx" or (i.mn == "mov" and i.op(0) == "rcx" and i.imm(1) is not None):
            mark(k, "exits/mov rcx,exit stub")
        if i.mn == "jmp" and i.op(0) == "rcx":
            mark(k, "exits/jmp rcx")
        if i.mn == "lea" and i.op(0) == "rax" and i.base == "rip":
            mark(k, "exits/lea rax,[after the jump]")

    for k, i in enumerate(insns):
        if label[k]:
            continue
        f = field(i)
        prev = insns[k - 1] if k else None
        ahead = [label[j] or "" for j in range(k + 1, min(n, k + 4))]
        if f in FLAGS:
            label[k] = "flag stores/" + ("setcc [r14+flag]" if i.mn.startswith("set") else "mov [r14+flag],imm") \
                if i.mem_dst else "flag loads/" + i.mn
        elif f in UNMAPPED:
            label[k] = "R8-R12 stores/mov [r14+r],r32" if i.mem_dst else "R8-R12 loads/" + i.mn
        elif f == "itstate" and i.mem_dst:
            label[k] = "ITSTATE stores/mov [r14+itstate],imm"
        elif f is not None:
            label[k] = f"other state words/{f}"
        elif i.mn in ("mov", "xchg") and i.op(0) in ("eax", "edx") and (i.op(1) in R32 or i.mn == "xchg") \
                and any(a.startswith(("region checks/lea", "alignment checks")) for a in ahead):
            nxt = insns[k + 1]
            dead = i.op(0) == "eax" and nxt.mn == "lea" and nxt.op(0) == "eax" and nxt.base != "rax"
            label[k] = "access moves/" + ("mov eax,r32 the next lea overwrites (dead)" if dead
                                          else "mov eax|edx,r32 before an access")
        elif i.mn == "mov" and i.op(1) == "eax" and prev is not None and is_host_read(prev):
            label[k] = "access moves/mov r32,eax after a load"
        elif i.mn == "mov" and i.op(0) == "eax" and i.op(1) in R32 and \
                any(a.startswith(("budget", "exits", "indirect table")) for a in ahead[:1]):
            label[k] = "exits/mov eax,target"
        else:
            label[k] = "guest work/" + i.mn

    # The look-ahead rule of the flag stores: the first instruction after a run of flag and ITSTATE stores says why.
    k = 0
    while k < n:
        if not label[k].startswith(("flag stores", "ITSTATE stores")):
            k += 1
            continue
        j = k
        while j < n and label[j].startswith(("flag stores", "ITSTATE stores")):
            j += 1
        later = [label[x] for x in range(j, min(n, j + 4))]
        stored = {field(insns[x]) for x in range(k, j) if label[x].startswith("flag stores")}
        if j == n or label[j].startswith(("budget checks", "exits")) or field(insns[j]) in ("exception", "t"):
            why = "before an exit"
        elif any(x.startswith(("region checks", "alignment checks", "access moves", "LDM staging")) for x in later):
            why = "before an access"
        elif is_jmp(insns, j) or is_jmp(insns, k - 1):
            why = "before other flag-changing code (a condition's join)"
        elif field(insns[j]) in FLAGS:
            why = "before other flag-changing code (a test of the flags' words)"
        elif stored <= {"c", "v"}:
            why = "before other flag-changing code (a setter that keeps C or V)"
        else:
            why = "around a clobbering scope"
        for x in range(k, j):
            if label[x].startswith("flag stores"):
                label[x] = f"flag stores/{why}: {label[x].split('/', 1)[1]}"
        k = j
    return label


# ---- report ----

def analyze(out, bench, kind, cache):
    prof, bmap = Profile(out / f"{bench}.{kind}.cg"), BlockMap(out / f"{bench}.{kind}.map")
    first = bmap.blocks[0][0]
    stubs = sum(c for a, c in prof.addr.items() if bmap.arena[0] <= a < first)
    in_blocks = sum(c for a, c in prof.addr.items() if first <= a < bmap.blocks[-1][1])
    assert sum(c for a, c in prof.addr.items() if bmap.blocks[-1][1] <= a < bmap.arena[1]) == 0
    categories, patterns, per_block = collections.Counter(), collections.Counter(), []
    for start, end, pc, code in bmap.blocks:
        costs = [prof.addr.get(a, 0) for a in range(start, end)]
        if not any(costs):
            continue
        insns = disassemble(code, start, cache)
        labels = classify(insns, bmap.fields)
        counted = 0
        for i, lab in zip(insns, labels):
            c = prof.addr.get(i.addr, 0)
            counted += c
            categories[lab.split("/")[0]] += c
            patterns[lab] += c
        assert counted == sum(costs), (bench, kind, hex(start), counted, sum(costs))
        per_block.append((sum(costs), start, end, pc, insns, labels))
    compiling = prof.inclusive(r"^<sim_isa_armv8m::Armv8m>::write_block") + \
        prof.inclusive(r"^<sim::exec::block::BlockOut>::finish$")
    slow = prof.inclusive(r"sim_engine::native::slow_(load|store)$")
    if kind == "whole":
        total = prof.total - prof.inclusive(r"^profile::write_map$")
        loop = prof.inclusive(r"^profile::run$")
        cycles = bmap.cycles
    else:
        total = loop = prof.total
        cycles = bmap.window_cycles
    phases = {"start and ELF load": total - loop, "compiling": compiling, "slow paths": slow, "stubs": stubs,
              "generated code": in_blocks, "dispatch": loop - compiling - slow - stubs - in_blocks}
    assert sum(categories.values()) == in_blocks
    return {"total": total, "cycles": cycles, "phases": phases, "categories": dict(categories),
            "patterns": dict(patterns), "blocks": len(bmap.blocks),
            "cpu_only": prof.inclusive(r"^sim_model_cortex_m::testing::cpu_only$")}, per_block


def pct(a, b, digits=1):
    return f"{100 * a / b:.{digits}f} %" if b else "-"


def table_phases(rows, whole):
    lines = ["| | " + " | ".join(name for name, _ in rows) + " |", "|---" * (len(rows) + 1) + "|"]
    lines.append("| guest cycles | " + " | ".join(f"{r['cycles']:,}" for _, r in rows) + " |")
    lines.append("| host instructions | " + " | ".join(f"{r['total']:,}" for _, r in rows) + " |")
    lines.append("| per guest cycle | " + " | ".join(f"{r['total'] / r['cycles']:.2f}" for _, r in rows) + " |")
    for p in PHASES:
        lines.append(f"| {p} | " + " | ".join(
            f"{r['phases'][p]:,} ({pct(r['phases'][p], r['total'])}, {r['phases'][p] / r['cycles']:.2f}/cycle)"
            for _, r in rows) + " |")
    if not whole:
        return "\n".join(lines)
    lines.append("| of the start: `cpu_only` | " + " | ".join(f"{r['cpu_only']:,}" for _, r in rows) + " |")
    lines.append("| blocks compiled (whole run) | " + " | ".join(f"{r['blocks']:,}" for _, r in rows) + " |")
    lines.append("| compiling per block (whole run) | " + " | ".join(
        f"{r['phases']['compiling'] / r['blocks']:,.0f}" for _, r in rows) + " |")
    return "\n".join(lines)


def table_categories(rows):
    lines = ["| | " + " | ".join(name for name, _ in rows) + " |", "|---" * (len(rows) + 1) + "|"]
    for c in CATEGORIES:
        lines.append(f"| {c} | " + " | ".join(
            f"{r['categories'].get(c, 0):,} ({pct(r['categories'].get(c, 0), r['phases']['generated code'])})"
            for _, r in rows) + " |")
    return "\n".join(lines)


FLAG_STORES = ["before an exit", "before an access", "around a clobbering scope", "before other flag-changing code"]


def table_flag_stores(rows):
    lines = ["| before | " + " | ".join(name for name, _ in rows) + " |", "|---" * (len(rows) + 1) + "|"]
    for why in FLAG_STORES:
        cells = []
        for _, r in rows:
            v = sum(c for k, c in r["patterns"].items() if k.startswith(f"flag stores/{why}"))
            cells.append(f"{v:,} ({pct(v, r['phases']['generated code'])})")
        lines.append(f"| {why} | " + " | ".join(cells) + " |")
    return "\n".join(lines)


def table_patterns(rows):
    keys = sorted({k for _, r in rows for k in r["patterns"]})
    lines = ["| pattern | " + " | ".join(name for name, _ in rows) + " |", "|---" * (len(rows) + 1) + "|"]
    for k in keys:
        if k.startswith("guest work"):
            continue
        lines.append(f"| {k} | " + " | ".join(f"{r['patterns'].get(k, 0):,}" for _, r in rows) + " |")
    return "\n".join(lines)


def add(rows):
    total = {"total": 0, "cycles": 0, "phases": collections.Counter(), "categories": collections.Counter(),
             "patterns": collections.Counter(), "blocks": 0, "cpu_only": 0}
    for r in rows:
        for k in ("total", "cycles", "blocks", "cpu_only"):
            total[k] += r[k]
        for k in ("phases", "categories", "patterns"):
            total[k].update(r[k])
    return total


def report(out):
    out = pathlib.Path(out)
    cache = {"dir": out}
    benches = sorted(p.name.split(".")[0] for p in out.glob("*.whole.cg"))
    results = {kind: {b: analyze(out, b, kind, cache)[0] for b in benches} for kind in ("whole", "window")}
    (out / "summary.json").write_text(json.dumps(results, indent=1, sort_keys=True))
    for kind, title in (("whole", "The whole run"), ("window", "The bench window")):
        rows = [(b, results[kind][b]) for b in TWO] + [(f"all {len(benches)}", add(results[kind].values()))]
        print(f"### {title}: the phases\n\n{table_phases(rows, kind == 'whole')}\n")
        print(f"### {title}: inside the generated code\n\n{table_categories(rows)}\n")
        print(f"### {title}: the flag stores by the look-ahead rule\n\n{table_flag_stores(rows)}\n")
        print(f"### {title}: the patterns matched\n\n{table_patterns(rows)}\n")
    print("### Per benchmark, the whole run's phases\n")
    print("| benchmark | host instructions | per guest cycle | " + " | ".join(PHASES) + " |\n" +
          "|---" * (len(PHASES) + 3) + "|")
    for b in benches:
        r = results["whole"][b]
        print(f"| {b} | {r['total']:,} | {r['total'] / r['cycles']:.2f} | " +
              " | ".join(pct(r["phases"][p], r["total"], 2) for p in PHASES) + " |")
    print()
    print("### Per benchmark, the window\n")
    print("| benchmark | host instructions | per guest cycle | generated code | dispatch | compiling | "
          "flag stores | region checks | budget checks + exits |\n|---|---|---|---|---|---|---|---|---|")
    for b in benches:
        r = results["window"][b]
        g = r["phases"]["generated code"]
        print(f"| {b} | {r['total']:,} | {r['total'] / r['cycles']:.2f} | {pct(g, r['total'])} | "
              f"{pct(r['phases']['dispatch'], r['total'])} | {pct(r['phases']['compiling'], r['total'])} | "
              f"{pct(r['categories'].get('flag stores', 0), g)} | {pct(r['categories'].get('region checks', 0), g)} | "
              f"{pct(r['categories'].get('budget checks', 0) + r['categories'].get('exits', 0), g)} |")


# ---- the hottest blocks ----

ARM_CONDS = {"eq", "ne", "cs", "hs", "cc", "lo", "mi", "pl", "vs", "vc", "hi", "ls", "ge", "lt", "gt", "le", "al"}
ENDS = {"b", "bl", "blx", "bx", "cbz", "cbnz", "tbb", "tbh", "bkpt", "svc", "udf", "cpsie", "cpsid", "msr", "wfi",
        "wfe"}


def ends_block(mn, ops):
    m = mn.split(".")[0]
    return m in ENDS or (m[0] == "b" and m[1:] in ARM_CONDS) or re.match(r"pc\b", ops) is not None or \
        (m.startswith(("pop", "ldm")) and "pc" in ops)


def guest_code(elf, pc):
    """The guest instructions of the block at PC: up to and including the first branch or pc write, at most the
    cap (the stated heuristic)."""
    out = run([ARM_OBJDUMP, "-d", f"--start-address={pc:#x}", f"--stop-address={pc + 4 * BLOCK_CAP:#x}", elf])
    lines = []
    for line in out.splitlines():
        parts = line.split("\t")
        if re.match(r"\s*[0-9a-f]+:$", parts[0]) and len(parts) >= 3:
            mn, ops = parts[2].strip(), parts[3].split(";")[0].strip() if len(parts) > 3 else ""
            lines.append(f"{parts[0].strip()} {mn} {ops}")
            if ends_block(mn, ops) or len(lines) == BLOCK_CAP:
                break
    return lines


def hot(out, bench, elf):
    out = pathlib.Path(out)
    cache = {"dir": out}
    _, per_block = analyze(out, bench, "window", cache)
    prof = Profile(out / f"{bench}.window.cg")
    total = sum(cost for cost, *_ in per_block)
    print(f"# {bench}: the ten hottest blocks of the bench window\n")
    for rank, (cost, start, end, pc, insns, labels) in enumerate(sorted(per_block, reverse=True)[:10], 1):
        guest = guest_code(elf, pc)
        cats = collections.Counter()
        counts = {i.addr: prof.addr.get(i.addr, 0) for i in insns}
        for i, lab in zip(insns, labels):
            cats[lab.split("/")[0]] += counts[i.addr]
        entries = counts[insns[0].addr]
        print(f"## {rank}. pc {pc:#x}: {cost:,} host instructions ({pct(cost, total)} of the generated code), "
              f"{entries:,} entries, {cost / max(entries, 1):.1f} per entry, {len(guest)} guest instructions\n")
        print("Shares: " + ", ".join(f"{c} {pct(v, cost)}" for c, v in cats.most_common() if v) + "\n")
        print("```text\n" + "\n".join(guest) + "\n```\n")
        print("```text")
        skipped = 0
        for i, lab in zip(insns, labels):
            if counts[i.addr] == 0:
                skipped += 1
                continue
            print(f"{counts[i.addr]:>10,}  {i.addr:x}  {i.text:<48} {lab}")
        print(f"({skipped} instructions not executed: cold paths and padding)\n```\n")


def main(argv):
    match argv:
        case ["collect", profile, elf_dir, out]:
            collect(profile, elf_dir, pathlib.Path(out))
        case ["report", out]:
            report(out)
        case ["hot", out, bench, elf]:
            hot(out, bench, elf)
        case _:
            sys.exit(__doc__)


if __name__ == "__main__":
    main(sys.argv[1:])
