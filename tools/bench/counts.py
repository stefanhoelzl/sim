"""The measuring code of `./x bench` and the gate's speed check (specs/planned/vectors-and-speed/bench-tools.md): one
callgrind run per benchmark of the runner examples/profile on the gate's ELFs, in the window only.

The generated code's instructions are the counts at the block map's addresses, every other one is Rust's (the engine's
stubs too). The failed store forwardings are counted without a trace (spikes/bench-estimate.md, "Second step"): a state
access (relative to a pinned register, without an index) is at the same place always, the context's through rsp less
the stack's depth, which the count follows from each block's start (specs/planned/lean-code/budget-register.md), so a
load's fate is the first store, backwards, that touches any of its bytes: it fails if that store doesn't hold them all.
Inside a basic block that store is known; before it, each predecessor counts with its share of the entries, and theirs
before, up to HISTORY basic blocks. A guest access touches no state, and an entry from Rust finds no store.
Every figure is the same under any machine load, as long as the code and the tools are."""
import concurrent.futures.process, dataclasses, os, re, shutil

import build
import common
from common import BenchError

WINDOW = "profile::window"  # the runner's function between the triggers
PINNED = {"state": "r14", "context": "rsp"}  # the pinned registers whose accesses the count knows
HISTORY = 64  # basic blocks a load looks back
BALANCE_ROUNDS = 200
CYCLES_PER_INSTRUCTION, CYCLES_PER_FORWARDING = 0.259, 11  # the estimate's weights, fitted on one CPU (Risks)
RUN_TIMEOUT = 600  # seconds, of each external command of a run
IMAGE = 0x10000000  # the address objdump gives the disassembled image
GAP = b"\x90" * 16  # NOPs after each block: what its trailing zeros swallow isn't the next block's first instruction
OUT = common.ROOT / "target/bench/counts"
SIZES = {"BYTE": 1, "WORD": 2, "DWORD": 4, "QWORD": 8, "XMMWORD": 16}
STACK_MOVE = re.compile(r"lea rsp,\[rsp([+-]0x[0-9a-f]+)\]")  # a stage, its end, an exit's drop, a call's padding
READ_ONLY = {"cmp", "test", "bt", "push", "call", "jmp", "mul", "div", "idiv"}  # a first memory operand is only read
WRITE_ONLY = re.compile(r"v?mov|set|pop")  # a first memory operand is only written


def estimate(generated, forwardings):
    """The estimated cycles of GENERATED instructions of generated code with FORWARDINGS failed store forwardings."""
    return round(CYCLES_PER_INSTRUCTION * generated + CYCLES_PER_FORWARDING * forwardings)


# The inputs

def parse_callgrind(text):
    """({address: instructions}, {source: {target: times taken}}, total) of the callgrind file TEXT. The instruction
    counts are exact; the jump counts are not, so they only start the flow (balance)."""
    count, taken, prev, pending, total, named = {}, {}, 0, None, None, False

    def at(token):
        return prev if token == "*" else prev + int(token, 0) if token[0] in "+-" else int(token, 0)

    for line in text.splitlines():
        if line[:1].isdigit() or line[:1] in ("+", "-", "*"):
            parts = line.split()
            prev = at(parts[0])
            if pending is None:
                count[prev] = count.get(prev, 0) + (int(parts[2]) if len(parts) > 2 else 0)
            elif pending != "call":  # a call's line holds the callee's instructions
                times, target = pending
                taken.setdefault(prev, {})
                taken[prev][target] = taken[prev].get(target, 0) + times
            pending = None
        elif line.startswith("calls="):
            pending = "call"
        elif line.startswith(("jump=", "jcnd=")):
            times, target = line[5:].split()[:2]
            pending = int(times.split("/")[0]), at(target)
        elif line.startswith("positions:") and line.split()[1:] != ["instr", "line"]:
            raise BenchError(f"callgrind: {line}: not by instruction")
        elif line.startswith("events:") and line.split()[1:] != ["Ir"]:
            raise BenchError(f"callgrind: {line}: not the instructions alone")
        elif line.startswith("totals:"):
            total = int(line.split()[1])
        elif line.startswith(("fn=", "cfn=")):
            named |= WINDOW in line
    if not named:
        raise BenchError(f"callgrind saw no function {WINDOW}: the runner has no such symbol, or never called it")
    if not total:
        raise BenchError("callgrind counted an empty window")
    if sum(count.values()) != total:
        raise BenchError(f"callgrind's file holds {sum(count.values())} instructions, its total is {total}")
    return count, taken, total


def parse_map(text):
    """[(start, code)] of the blocks of the block map TEXT, sorted; BenchError unless its pinned registers are PINNED."""
    pinned, blocks = {}, []
    for word, *rest in (line.split() for line in text.splitlines() if line.strip()):
        if word == "pinned":
            pinned[rest[0]] = rest[1]
        elif word == "block":
            blocks.append((int(rest[0], 16), bytes.fromhex(rest[3])))
    if pinned != PINNED:
        raise BenchError(f"the block map pins {pinned}, the path count knows {PINNED}")
    if not blocks:
        raise BenchError("the block map holds no block")
    return sorted(blocks)


@dataclasses.dataclass
class Instruction:
    """An instruction of the generated code: its address, the next one's, its mnemonic, its direct jump's target, and
    its state access (state_access) or None."""
    at: int
    after: int
    mnemonic: str
    target: int | None
    access: tuple | None


def memory():
    """The memory operand relative to one of PINNED's registers: its size, its register, and what follows."""
    return re.compile(r"(?:(\w+) PTR )?\[(" + "|".join(PINNED.values()) + r")([^\]]*)\]")


def state_access(text, count, depth):
    """(loads, stores, (base, first byte, bytes)) of the access of the objdump line TEXT relative to a pinned register,
    rsp at DEPTH bytes below the context, or None: none, an indexed one, which touches no state word at a fixed place,
    or one below the context (a stage's word). BenchError for one that executed (COUNT) and is of no known form."""
    if not (m := memory().search(text)) or (words := text.split())[0] in ("lea", "nop"):
        return None
    size, base, rest = m.groups()
    if "*" in rest or re.search(r"[+-][a-z]", rest):
        return None
    if size not in SIZES or not re.fullmatch(r"([+-]0x[0-9a-f]+)?", rest):
        if count:
            raise BenchError(f"a state access of no known form: {text}")
        return None
    place = base, int(rest or "0", 0) - (depth if base == "rsp" else 0), SIZES[size]
    if place[1] < 0:
        return None
    mnemonic, operands = words[0], " ".join(words[1:]).split(",")
    if "[" not in operands[0] or mnemonic in READ_ONLY or (mnemonic == "imul" and len(operands) == 1):
        return True, False, place
    return not WRITE_ONLY.match(mnemonic), True, place


def moved(words, depth, count):
    """The depth after the instruction WORDS at DEPTH: a `lea rsp`, a push, or a pop move it. BenchError for another
    change of rsp that executed (COUNT)."""
    text = " ".join(words)
    if m := STACK_MOVE.fullmatch(text):
        return depth - int(m[1], 16)
    if words[0] in ("push", "pop"):
        return depth + (8 if words[0] == "push" else -8)
    if count and len(words) > 1 and words[1].startswith("rsp,"):
        raise BenchError(f"a change of rsp of no known form: {text}")
    return depth


def disassemble(blocks, count, work):
    """[Instruction] of the BLOCKS at their addresses, by objdump (a file in WORK); BenchError where an address that
    executed (COUNT) isn't an instruction's first byte. The stack's depth is 0 at a block's start; an instruction after
    a jump or a return has the depth of the first jump of its block to it, else 0 (an exit's cold path)."""
    image, places = b"", []  # places: (offset in the image, the block's address, its bytes)
    for start, code in blocks:
        places.append((len(image), start, len(code)))
        image += code + GAP
    raw = work / "code.bin"
    raw.write_bytes(image)
    text = common.run(["objdump", "-D", "-b", "binary", "-mi386:x86-64", "-M", "intel", "--insn-width=16",
                       f"--adjust-vma={IMAGE:#x}", raw], timeout=RUN_TIMEOUT)
    instructions, k, block = [], 0, None
    for line in text.splitlines():
        parts = line.split("\t")
        if len(parts) < 3 or not (head := parts[0].strip()).endswith(":"):
            continue
        offset = int(head[:-1], 16) - IMAGE
        while k + 1 < len(places) and offset >= places[k + 1][0]:
            k += 1
        begin, start, size = places[k]
        if offset >= begin + size:
            continue  # the gap
        insn = parts[2].split("#")[0].strip()
        words, at = insn.split() or [""], start + offset - begin
        while words[0].startswith(("rex", "data16")) and len(words) > 1:
            words = words[1:]
        target = None
        if words[0].startswith("j") and words[-1].startswith("0x"):
            target = int(words[-1], 16) - IMAGE - offset + at
        n = count.get(at, 0)
        if n and words[0] in ("", "(bad)"):
            continue
        if block != k:
            block, depth, entry, falls = k, 0, {}, True
        if not falls:
            depth = entry.get(at, 0)
        instructions.append(Instruction(at, at + len(parts[1].split()), words[0], target,
                                        state_access(" ".join(words), n, depth)))
        if target is not None and at < target < start + size:
            entry.setdefault(target, depth)
        depth, falls = moved(words, depth, n), words[0] not in ("jmp", "ret")
    known = {i.at for i in instructions}
    for start, code in blocks:
        if bad := next((a for a in range(start, start + len(code)) if count.get(a) and a not in known), None):
            raise BenchError(f"the executed address {bad:#x} is no instruction of objdump's disassembly")
    return instructions


# The path count

@dataclasses.dataclass
class BasicBlock:
    """A basic block that executed: its first address, its state accesses (loads, stores, place, count), its count, and
    its last instruction."""
    first: int
    count: int
    last: Instruction
    accesses: list


def basic_blocks(instructions, starts, count):
    """The BasicBlocks of INSTRUCTIONS that executed (COUNT); one also begins at each of STARTS."""
    found, jumped = [], True
    for i in instructions:
        n = count.get(i.at, 0)
        if not n:
            jumped = True
            continue
        if jumped or i.at in starts:
            found.append(BasicBlock(i.at, n, i, []))
        found[-1].last = i
        if i.access:
            found[-1].accesses.append((*i.access, n))
        jumped = i.mnemonic.startswith("j")
    return found


def balance(edges, leaving, arriving):
    """The flow on EDGES {(source, target): start} with LEAVING[source] and ARRIVING[target]: proportional fitting,
    exact where the counts decide the flow, else the start's proportions (source None: free)."""
    flow = dict(edges)
    for _ in range(BALANCE_ROUNDS):
        for end, want in ((0, leaving), (1, arriving)):
            sums = {}
            for edge, n in flow.items():
                sums[edge[end]] = sums.get(edge[end], 0.0) + n
            for edge in flow:
                if edge[end] is not None and sums[edge[end]]:
                    flow[edge] *= want[edge[end]] / sums[edge[end]]
    return flow


def predecessors(blocks, taken, count):
    """Per basic block of BLOCKS its [(predecessor, share of its entries)]; an entry from Rust has none."""
    index, edges = {b.first: k for k, b in enumerate(blocks)}, {}
    for k, b in enumerate(blocks):
        seen = taken.get(b.last.at, {})
        targets = {t: min(n, b.count) for t, n in seen.items()}
        if b.last.target is not None:
            targets.setdefault(b.last.target, 0)
        if b.last.mnemonic not in ("jmp", "ret"):
            targets[b.last.after] = targets.get(b.last.after, 0) + max(0, b.count - sum(seen.values()))
        for target, n in targets.items():
            if target in index:
                edges[k, index[target]] = n + 1e-3 * b.count
    for k in range(len(blocks)):
        edges[None, k] = 1e-3
    flow = balance(edges, [count[b.last.at] for b in blocks], [b.count for b in blocks])
    preds = [[] for _ in blocks]
    for (source, target), n in flow.items():
        if source is not None:
            preds[target].append((source, n / blocks[target].count))
    return preds


def fails(store, load):
    """Whether the store at the place STORE fails the load at LOAD; None where it doesn't touch it."""
    (base, first, size), (load_base, load_first, load_size) = store, load
    if base != load_base or first + size <= load_first or load_first + load_size <= first:
        return None
    return not (first <= load_first and load_first + load_size <= first + size)


def last_word(accesses, place):
    """What the last store of ACCESSES that touches PLACE says (fails), or None."""
    for _, store, at, _ in reversed(accesses):
        if store and (verdict := fails(at, place)) is not None:
            return verdict
    return None


def failed_forwardings(blocks, preds):
    """The expected number of loads of BLOCKS that fail."""
    total, open_loads = 0.0, {}  # {place: [(basic block, count)] of the loads no store of their block decides}
    for k, b in enumerate(blocks):
        for j, (load, _, place, n) in enumerate(b.accesses):
            if load:
                verdict = last_word(b.accesses[:j], place)
                if verdict is None:
                    open_loads.setdefault(place, []).append((k, n))
                else:
                    total += verdict * n
    for place, where in open_loads.items():
        own = [last_word(b.accesses, place) for b in blocks]  # a block's own last word on the place
        entry = [0.0] * len(blocks)  # the share of the block's entries whose history fails the load
        for _ in range(HISTORY):
            out = [e if v is None else float(v) for v, e in zip(own, entry)]
            entry = [sum(share * out[p] for p, share in ps) for ps in preds]
        total += sum(n * entry[k] for k, n in where)
    return total


def analyse(callgrind, block_map, work):
    """The numbers of one run from its callgrind file's text and its block map's: {"generated", "rust" (instructions),
    "forwardings" (failed), "loads", "stores" (of state words), "estimate" (cycles)}. Files go to WORK."""
    count, taken, total = parse_callgrind(callgrind)
    code = parse_map(block_map)
    instructions = disassemble(code, count, work)
    starts = {start for start, _ in code} | {t for edges in taken.values() for t in edges}
    starts |= {i.target for i in instructions if i.target is not None}
    generated = sum(n for start, body in code for n in (count.get(a, 0) for a in range(start, start + len(body))))
    blocks = basic_blocks(instructions, starts, count)
    loads = sum(n for b in blocks for load, _, _, n in b.accesses if load)
    stores = sum(n for b in blocks for _, store, _, n in b.accesses if store)
    for name, n in (("instructions of generated code", generated), ("state loads", loads), ("state stores", stores)):
        if not n:
            raise BenchError(f"no {name} counted")
    forwardings = round(failed_forwardings(blocks, predecessors(blocks, taken, count)))
    return {"generated": generated, "rust": total - generated, "forwardings": forwardings, "loads": loads,
            "stores": stores, "estimate": estimate(generated, forwardings)}


# The runs

def measure(runner, elf, out):
    """The numbers (analyse) of RUNNER on ELF, run under callgrind with an empty environment in OUT/<benchmark>/."""
    work = out / elf.stem
    shutil.rmtree(work, ignore_errors=True)
    work.mkdir(parents=True)
    valgrind = shutil.which("valgrind")
    if valgrind is None:
        raise BenchError("no valgrind on the PATH (env/README.md)")
    cmd = [valgrind, "-q", "--tool=callgrind", "--smc-check=all", "--dump-instr=yes", "--collect-jumps=yes",
           f"--toggle-collect=*{WINDOW}*", "--callgrind-out-file=callgrind.out", runner, elf, "map"]
    r = common.finished(cmd, env={}, timeout=RUN_TIMEOUT, cwd=work, log=work / "stderr.txt")
    stops = re.search(r"^stops (\w*)$", r.stdout, re.M)
    try:
        if r.returncode and not stops:
            raise common.failure(cmd, r)
        common.verdict(elf.stem, list(stops[1]) if stops else [], work, build.COREMARK_ITERATIONS)
        if r.returncode:
            raise common.failure(cmd, r)
        return analyse((work / "callgrind.out").read_text(), (work / "map").read_text(), work)
    except common.RunFailed:  # it names the benchmark
        raise
    except BenchError as e:
        raise BenchError(f"{elf.stem}: {e}") from None


def jobs():
    """The runs at once: the build jobs of the gate's scope (`x` sets CARGO_BUILD_JOBS)."""
    return int(os.environ.get("CARGO_BUILD_JOBS") or 1)


def measure_all(runner, elf_dir, out=OUT):
    """{benchmark: its numbers} of RUNNER on the ELFs of ELF_DIR, jobs() at once."""
    try:
        with concurrent.futures.ProcessPoolExecutor(jobs()) as pool:
            runs = {b: pool.submit(measure, runner, elf_dir / f"{b}.elf", out) for b in common.BENCHMARKS}
            return {b: run.result() for b, run in runs.items()}
    except concurrent.futures.process.BrokenProcessPool:
        raise BenchError("a process of the runs died") from None


def tools():
    """What the numbers depend on beyond the code and the ELFs: {tool: its version}, and this counting code's sha256."""
    return {"rustc": common.run(["rustc", "--version"]).strip(), "cpu": common.cpuinfo().get("model name", ""),
            "libc": " ".join(os.confstr("CS_GNU_LIBC_VERSION").split()),
            "valgrind": common.run(["valgrind", "--version"]).strip(),
            "objdump": common.run(["objdump", "--version"]).splitlines()[0], "counting": common.sha256(__file__)}
