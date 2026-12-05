"""The split of features 7 and 8 (specs/planned/memory-access/measurement.md, "The split"; slow-path.md, "The split"):
the host instructions of every access of one benchmark's window, in the parts of the path, from the product's own
callgrind run.

  uv run --no-project python -I split.py RUN RUNNER

RUN holds `callgrind.out` and `map` of the runner RUNNER (`profile` or `bench-machine-profile`, built with
CARGO_PROFILE_RELEASE_DEBUG=line-tables-only) under bench.py's callgrind command; the result is RUN/split.json.

Generated code: each call site from its first flag store to its `jc`, and the code test after a store instruction and
the stage, matched by mnemonic and operand. Rust: every instruction under the call tree of the helpers' instances,
`read` and `write`, mapped through its inline chain (addr2line -i) to the innermost frame inside a part's range; the
target's code is the RAM's and the flash's built into the tree's leaves, and every function called through a target's
function pointer or of the peripheral API, and what it calls. An instruction no range holds is unattributed; a run with
more than 5 % of its access cost so ends with an error, since the ranges are stale."""
import argparse, collections, json, pathlib, re, subprocess, sys

PARTS = ("saves", "call", "flags", "instant", "alignment", "lookup", "target", "code", "stage")
GAP = b"\x90" * 16
IMAGE = 0x10000000
TIMEOUT = 600
MOST_UNATTRIBUTED = 5  # percent of the access cost (measurement.md, the spike's bound)
FLAG_FIELDS = ("n", "z", "c", "v", "itstate")
FLASH = 0x0800_0000  # the CPU-only machine's flash base, which today's cold path checks second
# The Rust parts at the tip's lines: (part, file, first line, last line). Within one frame the narrowest range wins.
RANGES = [
    ("call", "crates/sim-engine/src/native.rs", 560, 580),  # read, the helper of a load
    ("call", "crates/sim-engine/src/native.rs", 617, 646),  # write, the helper of a store
    ("call", "crates/sim-engine/src/native.rs", 589, 606),  # read_unaligned, the load's cold path
    ("call", "crates/sim-engine/src/native.rs", 656, 685),  # write_cold, transfers: the store's cold path
    ("call", "crates/sim-engine/src/native.rs", 527, 549),  # entered
    ("call", "crates/sim-engine/src/native.rs", 452, 497),  # split_read, split_write, ended: the split's cold path
    ("call", "crates/sim-engine/src/native.rs", 441, 446),  # faulted, cold
    ("call", "crates/sim-engine/src/native.rs", 423, 435),  # failed, fault
    ("instant", "crates/sim-engine/src/native.rs", 401, 413),
    ("alignment", "crates/sim-isa-armv8m/src/translate/mod.rs", 637, 639),  # Armv8m::align
    ("alignment", "crates/sim-isa-armv8m/src/memory_map.rs", 28, 36),  # align
    ("alignment", "crates/sim-isa-armv8m/src/memory_map.rs", 43, 52),  # unaligned, inlined
    ("alignment", "crates/sim/src/exec/access.rs", 123, 244),  # Transfers: split, until, read, write
    ("alignment", "crates/sim/src/memory.rs", 538, 577),  # Transfer::new, widest, next
    ("lookup", "crates/sim/src/memory.rs", 786, 816),  # Bus::read, Bus::write
    ("lookup", "crates/sim/src/memory/tree.rs", 83, 125),  # the tree: Node, leaf, none, split, find
    ("lookup", "crates/sim/src/memory.rs", 628, 700),  # Leaf, ReadLeaf, WriteLeaf, PeekLeaf
    ("lookup", "crates/sim/src/memory.rs", 720, 731),  # read_at
    ("lookup", "crates/sim/src/memory.rs", 736, 747),  # write_at
    ("lookup", "crates/sim/src/memory.rs", 482, 499),  # Window::of, offset
    ("target", "crates/sim/src/memory.rs", 279, 429),  # RAM's and flash's reads and writes, built into the leaves
    ("code", "crates/sim-engine/src/code.rs", 51, 54),  # Area::bit
    ("code", "crates/sim-engine/src/code.rs", 108, 129),  # Code::area, covers, the bits' test
    ("code", "crates/sim-engine/src/code.rs", 151, 159),  # Code::changed
    ("code", "crates/sim-engine/src/code.rs", 181, 215),  # the core's write, write_marked
    ("code", "crates/sim/src/memory.rs", 705, 715),  # peek_at, which the bus's peek in write_marked reaches
    ("code", "crates/sim/src/memory.rs", 822, 831),  # the bus's peek, which write_marked calls
]
# The calls of a target's function that aren't built in: read_at's and write_at's.
POINTER_CALL = ("crates/sim/src/memory.rs", (730, 746))
HELPERS = ("sim_engine::native::read::<", "sim_engine::native::write::<")  # an instance per form of an access
# A model's function of the peripheral API, which a call LTO left without a line reaches: a target's.
MODEL = " as sim::memory::MemoryMapped>::"
SPLIT = (
    "sim_engine::native::read_unaligned::<",
    "sim_engine::native::write_cold::<",
    "sim_engine::native::split_read::<",
    "sim_engine::native::split_write::<",
    "sim_isa_armv8m::memory_map::unaligned",
)  # the split accesses' cold functions
PAGE = 0x1000


def run(cmd, stdin=None):
    r = subprocess.run(cmd, input=stdin, capture_output=True, text=True, timeout=TIMEOUT)
    if r.returncode:
        sys.exit(f"split: {cmd[0]}: {r.stderr.strip().splitlines()[-1:] or r.returncode}")
    return r.stdout


# The callgrind file

def parse_callgrind(text):
    """(self, edges, total): self {fn: {address: instructions}}, edges [(caller, call address, callee, inclusive)],
    fn = (object, name); total the file's."""
    names = {"ob": {}, "fn": {}}
    own, edges = collections.defaultdict(dict), []
    obj = cobj = fn = cfn = None
    prev, pending, total = 0, None, None

    def name(kind, value):
        m = re.match(r"\((\d+)\)(?: (.*))?$", value)
        if not m:
            return value
        if m[2] is not None:
            names[kind][m[1]] = m[2]
        return names[kind][m[1]]

    def at(token):
        return prev if token == "*" else prev + int(token, 0) if token[0] in "+-" else int(token, 0)

    for line in text.splitlines():
        if line and (line[0].isdigit() or line[0] in "+-*"):
            parts = line.split()
            prev = at(parts[0])
            cost = int(parts[2]) if len(parts) > 2 else 0
            if pending is None:
                own[obj, fn][prev] = own[obj, fn].get(prev, 0) + cost
            else:
                edges.append(((obj, fn), prev, (cobj or obj, cfn), cost))
                cobj = None
            pending = None
        elif line.startswith("ob="):
            obj = name("ob", line[3:])
        elif line.startswith("cob="):
            cobj = name("ob", line[4:])
        elif line.startswith("fn="):
            fn = name("fn", line[3:])
        elif line.startswith("cfn="):
            cfn = name("fn", line[4:])
        elif line.startswith("calls="):
            pending = True
        elif line.startswith(("jump=", "jcnd=")):
            pending = None
        elif line.startswith("totals:"):
            total = int(line.split()[1])
    return own, edges, total


# The generated code

def parse_map(text):
    fields, blocks = {}, []
    for word, *rest in (line.split() for line in text.splitlines() if line.strip()):
        if word == "field":
            fields[rest[0]] = int(rest[1])
        elif word == "block":
            blocks.append((int(rest[0], 16), bytes.fromhex(rest[3])))
    return fields, sorted(blocks)


def disassemble(blocks, work):
    """[(address, text)] of the generated code, in address order, prefixes dropped."""
    image, places = b"", []
    for start, code in blocks:
        places.append((len(image), start, len(code)))
        image += code + GAP
    raw = work / "code.bin"
    raw.write_bytes(image)
    text = run(["objdump", "-D", "-b", "binary", "-mi386:x86-64", "-M", "intel", "--insn-width=16",
                f"--adjust-vma={IMAGE:#x}", str(raw)])
    raw.unlink()
    out, k = [], 0
    for line in text.splitlines():
        parts = line.split("\t")
        if len(parts) < 3 or not (head := parts[0].strip()).endswith(":"):
            continue
        offset = int(head[:-1], 16) - IMAGE
        while k + 1 < len(places) and offset >= places[k + 1][0]:
            k += 1
        begin, start, size = places[k]
        if offset >= begin + size:
            continue
        words = parts[2].split("#")[0].split()
        while words and words[0].startswith(("rex", "data16")) and len(words) > 1:
            words = words[1:]
        out.append((start + offset - begin, " ".join(words)))
    return out


def called(text):
    """The address TEXT, `movabs rax,ADDRESS`, loads, or None."""
    m = re.match(r"movabs rax,(0x[0-9a-f]+)$", text)
    return int(m[1], 16) if m else None


def generated_parts(code, count, fields, helpers):
    """({part: instructions}, call sites [(address of call rax, executions)]) of the generated code CODE, whose calls
    are of the addresses HELPERS."""
    flag_at = {fields[f] for f in FLAG_FIELDS}
    flag_store = re.compile(r"(set\w+|mov) (?:BYTE|DWORD) PTR \[r14\+0x([0-9a-f]+)\],")
    part = {}
    sites = []

    def is_flag_store(text):
        m = flag_store.match(text)
        return bool(m) and int(m[2], 16) in flag_at

    for k, (address, text) in enumerate(code):
        if text != "call rax":
            continue
        if called(code[k - 1][1]) not in helpers:
            sys.exit(f"split: a call rax at {address:#x} calls no helper: {code[k - 1][1]}")
        sites.append((address, count.get(address, 0)))
        part[address] = "call"
        j = k - 1
        for want in ("movabs rax,", "mov r8,r15", ("mov rdi,rsp", "lea rdi,[rsp+"), "mov edx,", "mov esi,eax"):
            if not code[j][1].startswith(want):
                sys.exit(f"split: the call site at {address:#x} has {code[j][1]}, not {want}")
            part[code[j][0]] = "call"
            j -= 1
        if code[j][1] == "lea rsp,[rsp-0x8]":
            part[code[j][0]] = "saves"
            j -= 1
        while code[j][1].startswith("push "):
            part[code[j][0]] = "saves"
            j -= 1
        if code[j][1] == "mov ecx,edx":  # a store (block.rs, `write`), then its operand moves (memory.rs, `store`)
            part[code[j][0]] = "call"
            j -= 1
            if code[j][1] == "xchg edx,eax" or code[j][1] == "xchg eax,edx":
                part[code[j][0]] = "call"
                j -= 1
            elif code[j][1].startswith("mov eax,") and code[j - 1][1] == "mov edx,eax":
                part[code[j][0]] = part[code[j - 1][0]] = "call"
                j -= 2
            elif code[j][1].startswith("mov edx,"):
                part[code[j][0]] = "call"
                j -= 1
                if code[j][1].startswith("mov eax,") and not is_flag_store(code[j][1]):
                    part[code[j][0]] = "call"
                    j -= 1
        elif re.match(r"(lea eax,\[\w+(\+riz\*1)?[+-]0x[0-9a-f]+\]|mov eax,0x[0-9a-f]+)$", code[j][1]) and \
                (code[j - 1][1] == "lea rsp,[rsp-0x40]" or code[j - 2][1].startswith("jb ") and
                 re.match(r"mov DWORD PTR \[rsp(\+0x[0-9a-f]+)?\],eax$", code[j - 1][1])):
            part[code[j][0]] = "stage"  # a load of several words: the word's address, after the stage or the last word
            j -= 1
        if code[j][1] == "lea rsp,[rsp-0x40]":
            part[code[j][0]] = "stage"
            j -= 1
        while is_flag_store(code[j][1]):
            part[code[j][0]] = "flags"
            j -= 1
        # after the call
        j = k + 1
        if code[j][1] == "lea rsp,[rsp+0x8]":
            part[code[j][0]] = "saves"
            j += 1
        while code[j][1].startswith("pop "):
            part[code[j][0]] = "saves"
            j += 1
        if code[j][1] != "bt rax,0x20" or not code[j + 1][1].startswith("jb "):
            sys.exit(f"split: the call site at {address:#x} ends in {code[j][1]}, not bt and jc")
        part[code[j][0]] = part[code[j + 1][0]] = "call"
        j += 2
        if code[j][1] in ("movsx eax,al", "movsx eax,ax"):
            part[code[j][0]] = "call"
        elif re.match(r"mov DWORD PTR \[rsp(\+0x[0-9a-f]+)?\],eax$", code[j][1]):
            part[code[j][0]] = "stage"
    for k, (address, text) in enumerate(code):
        if address in part:
            continue
        if re.match(r"cmp BYTE PTR \[rsp(\+0x[0-9a-f]+)?\],0x0$", text) and k + 1 < len(code) and \
                code[k + 1][1].startswith("jne "):
            part[address] = part[code[k + 1][0]] = "code"
        elif text in ("lea rsp,[rsp+0x40]", "lea rsp,[rsp-0x40]") or \
                re.match(r"mov \w+,DWORD PTR \[rsp(\+0x[0-3]?[0-9a-f])?\]$", text):
            part[address] = "stage"
    sums = dict.fromkeys(PARTS, 0)
    for address, name in part.items():
        sums[name] += count.get(address, 0)
    return sums, sites


def today(code, count, fields):
    """Today's inline path (translate/memory.rs:95-200 at 865aa8648, :62-200 at d17d639ff, whose context is at rsp and
    not r15) of the generated code CODE: per access site, the
    region check `lea ecx, [rax - base]`, `cmp`, `ja`, and on the inline path the region's base load and the access;
    before it the alignment test, a store's operand moves, and the flag stores. {"checks": the region checks'
    executions, "inline": the accesses' executions, "instructions": the inline path's instructions executed on
    accesses served inline, "cold": the checks that left the inline path}."""
    flag_at = {fields[f] for f in FLAG_FIELDS}
    flag_store = re.compile(r"(set\w+|mov) (?:BYTE|DWORD) PTR \[r14\+0x([0-9a-f]+)\],")
    access = re.compile(r"(mov|movzx|movsx) (\w+,(BYTE|WORD|DWORD) PTR \[rdx\+rcx\*1\]|(BYTE|WORD|DWORD) PTR "
                        r"\[rax\+rcx\*1\],\w+)$")
    checks = inline = instructions = flash = 0
    for k, (address, text) in enumerate(code):
        if not re.match(r"lea ecx,\[rax-0x[0-9a-f]+\]$", text) or not code[k + 1][1].startswith("cmp ecx,") or \
                not code[k + 2][1].startswith("ja "):
            continue
        if not (code[k + 3][1].startswith(("mov rdx,QWORD PTR [r15+", "mov rax,QWORD PTR [r15+",
                                           "mov rdx,QWORD PTR [rsp", "mov rax,QWORD PTR [rsp")) and
                access.match(code[k + 4][1])):
            sys.exit(f"split: today's site at {address:#x} has no base load and access: {code[k + 3][1]}")
        n = count.get(address, 0)
        if text == f"lea ecx,[rax-{FLASH:#x}]":  # the cold path's second check, of the flash
            flash += count.get(code[k + 4][0], 0)
            continue
        checks += n
        inline += count.get(code[k + 4][0], 0)
        served = n  # each access priced as if its first check hit
        before, j = 0, k - 1
        if code[j][1].startswith("jne ") and re.match(r"test eax,0x[13]$", code[j - 1][1]):
            before += 2
            j -= 2
        if re.match(r"mov edx,\w+$", code[j][1]) or code[j][1] in ("xchg edx,eax", "xchg eax,edx"):
            before += 1  # a store's operand moves
            j -= 1
            if re.match(r"mov eax,\w+$", code[j][1]):
                before += 1
                j -= 1
        elif re.match(r"mov eax,\w+$", code[j][1]) and code[j - 1][1] == "mov edx,eax":
            before += 2
            j -= 2
        while j >= 0 and (m := flag_store.match(code[j][1])) and int(m[2], 16) in flag_at:
            before += 1
            j -= 1
        instructions += served * (before + 5)
    return {"checks": checks, "ram": inline, "flash": flash, "instructions": instructions}


# Rust

def symbols(runner, name):
    """[(address, size)] of the functions of RUNNER whose names start with NAME."""
    found = [(int(parts[0], 16), int(parts[1], 16))
             for line in run(["nm", "-C", "--defined-only", "-S", str(runner)]).splitlines()
             if len(parts := line.split(None, 3)) == 4 and parts[3].startswith(name)]
    if not found:
        sys.exit(f"split: no symbol {name} in {runner}")
    return found


def load_base(code, starts):
    """The address the runner is loaded at: the one from which every call site of CODE calls one of STARTS."""
    calls = {called(code[k - 1][1]) for k, (_, text) in enumerate(code) if text == "call rax"}
    bases = set.intersection(*({c - s for s in starts if c is not None and (c - s) % PAGE == 0} for c in calls))
    if len(bases) != 1:
        sys.exit(f"split: the calls of the generated code name {len(bases)} load addresses of the helpers")
    return bases.pop()


def chains(runner, addresses):
    """{address: [(file, line)] innermost first} by addr2line -i."""
    if not addresses:
        return {}
    text = run(["addr2line", "-a", "-i", "-e", str(runner)], "\n".join(f"{a:#x}" for a in addresses) + "\n")
    out, current = {}, None
    for line in text.splitlines():
        if line.startswith("0x"):
            current = int(line, 16)
            out[current] = []
        else:
            file, _, number = line.rpartition(":")
            number = number.split()[0]
            out[current].append((file, int(number) if number.isdigit() else 0))
    return out


def in_range(file, line):
    """The part of the narrowest range holding FILE:LINE, or None."""
    found = [(last - first, part) for part, f, first, last in RANGES if file.endswith(f) and first <= line <= last]
    return min(found)[1] if found else None


def prologue(runner, start, size):
    """The addresses of the pushes of the helper at START at its entry and its pops before each ret."""
    text = run(["objdump", "-d", "-M", "intel", f"--start-address={start:#x}", f"--stop-address={start + size:#x}",
                str(runner)])
    code = []
    for line in text.splitlines():
        parts = line.split("\t")
        if len(parts) >= 3 and parts[0].strip().endswith(":"):
            code.append((int(parts[0].strip()[:-1], 16), parts[2].split()[0] if parts[2].split() else ""))
    found = set()
    for address, mnemonic in code:
        if mnemonic != "push":
            break
        found.add(address)
    for k, (address, mnemonic) in enumerate(code):
        if mnemonic == "ret":
            j = k - 1
            while j >= 0 and code[j][1] == "pop":
                found.add(code[j][0])
                j -= 1
    return found


def rust_parts(own, edges, runner):
    """({part: instructions}, unattributed, the helpers' inclusive cost, {target function: instructions}, the tree's
    fns)."""
    helpers = {f for f in own if f[1] and any(h in f[1] for h in HELPERS)}
    inclusive = sum(cost for _, _, callee, cost in edges if callee in helpers)
    callees = collections.defaultdict(set)
    for caller, address, callee, _ in edges:
        callees[caller].add((address, callee))
    tree, todo = set(helpers), list(helpers)
    while todo:
        for _, callee in callees[todo.pop()]:
            if callee not in tree:
                tree.add(callee)
                todo.append(callee)
    # the target's functions: the callees of Described's pointer calls, and below them
    call_addresses = {address for f in tree for address, _ in callees[f]}
    call_chains = chains(runner, sorted(call_addresses))
    targets, todo, roots = set(), [], collections.Counter()
    pointer_calls = {address for address, chain in call_chains.items()
                     if any(file.endswith(POINTER_CALL[0]) and line in POINTER_CALL[1] for file, line in chain)}
    for f in tree:
        for address, callee in callees[f]:
            if (address in pointer_calls or MODEL in (callee[1] or "")) and callee not in targets:
                targets.add(callee)
                todo.append(callee)
    for caller, address, callee, cost in edges:
        if caller in tree and (address in pointer_calls or MODEL in (callee[1] or "")):
            roots[callee[1]] += cost
    while todo:
        for _, callee in callees[todo.pop()]:
            if callee not in targets:
                targets.add(callee)
                todo.append(callee)
    # A function the tree shares with callers outside it (memcpy, which the translator calls too) counts with the
    # share of its cost its calls from the tree have; only a leaf can be shared so.
    share = {}
    for f in tree - helpers:
        inside = sum(cost for caller, _, callee, cost in edges if callee == f and caller in tree)
        outside = sum(cost for caller, _, callee, cost in edges if callee == f and caller not in tree)
        if outside:
            if callees[f]:
                sys.exit(f"split: {f[1]} is called from outside helper's tree and calls others")
            share[f] = inside / (inside + outside)
    saves = set().union(*(prologue(runner, start, size) for start, size in symbols(runner, HELPERS)))
    sums, unattributed = dict.fromkeys(PARTS, 0), 0
    unexplained = collections.Counter()
    addresses = sorted({a for f in tree - targets for a in own[f]})
    chain_of = chains(runner, addresses)
    for f in tree:
        for address, n in own[f].items():
            n = round(n * share[f]) if f in share else n
            if f in targets:
                sums["target"] += n
                continue
            if f in helpers and address in saves:
                sums["saves"] += n
                continue
            part = next((p for file, line in chain_of.get(address, []) if (p := in_range(file, line))), None)
            if part is None:
                unattributed += n
                unexplained[f"{f[1]} {chain_of.get(address, [('?', 0)])[0]}"] += n
            else:
                sums[part] += n
    # Per function of the tree its entries (its first instruction's count) and its own instructions; and what the split
    # accesses run below the helper, the core's cold alignment and the cold path of the pieces.
    functions = {f[1]: [own[f][min(own[f])], sum(own[f].values())] for f in tree if own[f]}
    cold = sum(cost for caller, _, callee, cost in edges if caller in helpers and callee[1].startswith(SPLIT))
    return sums, unattributed, inclusive, dict(roots), sorted(f[1] for f in tree), unexplained, functions, cold


def main(argv):
    ap = argparse.ArgumentParser(prog="split")
    ap.add_argument("run", type=pathlib.Path)
    ap.add_argument("runner", type=pathlib.Path, nargs="?")
    ap.add_argument("--today", action="store_true", help="today's inline path, of a run of 865aa8648's ./x bench")
    a = ap.parse_args(argv)
    own, edges, total = parse_callgrind((a.run / "callgrind.out").read_text())
    fields, blocks = parse_map((a.run / "map").read_text())
    count = collections.Counter()
    for (obj, _), costs in own.items():
        if obj == "???":
            for address, n in costs.items():
                count[address] += n
    in_blocks = {x for start, body in blocks for x in range(start, start + len(body))}
    generated = sum(n for x, n in count.items() if x in in_blocks)
    code = disassemble(blocks, a.run)
    if a.today:
        result = {"window": total, "generated": generated, **today(code, count, fields)}
        (a.run / "today.json").write_text(json.dumps(result, indent=1) + "\n")
        print(f"{a.run.name}: {result['checks']} accesses, {result['ram']} RAM, {result['flash']} flash, "
              f"{result['instructions'] / max(result['checks'], 1):.2f} instructions each")
        return
    starts = [start for start, _ in symbols(a.runner, HELPERS)]
    base = load_base(code, starts)
    gen, sites = generated_parts(code, count, fields, {base + start for start in starts})
    rust, unattributed, inclusive, roots, tree, unexplained, functions, cold = rust_parts(own, edges, a.runner)
    accesses = sum(n for _, n in sites)
    parts = {p: gen[p] + rust[p] for p in PARTS}
    access_cost = sum(parts.values()) + unattributed
    result = {
        "window": total, "generated": generated, "rust": total - generated, "accesses": accesses,
        "sites": len(sites), "sites_executed": sum(1 for _, n in sites if n),
        "generated_parts": gen, "rust_parts": rust, "parts": parts, "unattributed": unattributed,
        "helper_inclusive": inclusive, "access_cost": access_cost,
        "outside": total - access_cost, "target_roots": roots, "tree": tree,
        "unexplained": dict(unexplained.most_common(20)), "helper_base": base, "functions": functions, "split_inclusive": cold,
    }
    (a.run / "split.json").write_text(json.dumps(result, indent=1) + "\n")
    share = 100 * unattributed / access_cost if access_cost else 0
    print(f"{a.run.name}: {accesses} accesses, {access_cost / max(accesses, 1):.1f} instructions each, "
          f"unattributed {share:.2f} %, helper's tree {sum(rust.values()) + unattributed} of {inclusive}")
    if share > MOST_UNATTRIBUTED:
        sys.exit(f"split: {share:.2f} % of the access cost is in no part: the ranges are stale")


if __name__ == "__main__":
    main(sys.argv[1:])
