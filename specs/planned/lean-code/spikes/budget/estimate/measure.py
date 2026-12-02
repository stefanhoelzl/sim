#!/usr/bin/env -S uv run --no-project --script
"""measure.py ROOT RUNNERS ELF_DIR OUT JOBS VARIANT...: per benchmark of the gate's ELFs, in the window, deterministic
counts of RUNNERS/profile-<variant>, written to OUT/<variant>.json. One callgrind run each, with Valgrind's cache
simulation, address-space randomization off (setarch -R), an empty environment, and work paths of one length:

- generated, rust, forwardings, loads, stores: as tools/bench/counts.py (its functions, on the Ir column);
- i1, i1_gen: L1-I misses of the window, and of the generated code's addresses;
- ll, ll_gen: last-level misses (instruction and data, read and write), the same two ways; d1: L1-D misses;
- near<N>: loads of a state or context word (counts.py's places) whose youngest store to any of their bytes holds them
  all and lies at most N instructions back on the path (counts.py's predecessor shares), for N in NEAR;
- rmw<N>: of these, the loads of a read-modify-write whose store is also a read-modify-write's (the budget's chain).

The cache: I1 and D1 32 KiB, 8 ways, 64-byte lines; the last level 1 MiB, 8 ways, 64-byte lines (Zen 4's L1-I, L1-D,
and L2; its 16 MiB L3 slice holds every window's code and data, so Valgrind's one last level is the L2).
The context through rsp (variant 6): the place of `[rsp + d]` is d less the depth that the block's own `lea rsp`, `sub
rsp`, `add rsp`, `push`, and `pop` made since its start. The depth is 0 at each block's start (a block of the block
map, not a basic block: the depth holds across its conditional jumps) and after each unconditional jump (a cold path's
own depth is not known; such code runs rarely). An access below the context (a staged LDM's slots) is no state access,
as in the variants where rsp is no pinned register."""
import concurrent.futures, json, pathlib, re, shutil, sys

ROOT = pathlib.Path(sys.argv[1])
sys.dont_write_bytecode = True
sys.path.insert(0, str(ROOT / "tools/bench"))
import common, counts  # noqa: E402

CACHE = ["--I1=32768,8,64", "--D1=32768,8,64", "--LL=1048576,8,64"]
NEAR = (16, 64, 256)
EVENTS = ["Ir", "Dr", "Dw", "I1mr", "D1mr", "D1mw", "ILmr", "DLmr", "DLmw"]


def parse(text):
    """({address: [event counts]}, {source: {target: times}}, totals) of a callgrind file with EVENTS, as
    counts.parse_callgrind reads one with Ir alone."""
    cost, taken, prev, pending, totals = {}, {}, 0, None, None

    def at(token):
        return prev if token == "*" else prev + int(token, 0) if token[0] in "+-" else int(token, 0)

    for line in text.splitlines():
        if line[:1].isdigit() or line[:1] in ("+", "-", "*"):
            parts = line.split()
            prev = at(parts[0])
            if pending is None:
                c = cost.setdefault(prev, [0] * len(EVENTS))
                for k, v in enumerate(parts[2:]):
                    c[k] += int(v)
            elif pending != "call":
                times, target = pending
                taken.setdefault(prev, {})
                taken[prev][target] = taken[prev].get(target, 0) + times
            pending = None
        elif line.startswith("calls="):
            pending = "call"
        elif line.startswith(("jump=", "jcnd=")):
            times, target = line[5:].split()[:2]
            pending = int(times.split("/")[0]), at(target)
        elif line.startswith("events:") and line.split()[1:] != EVENTS:
            raise common.BenchError(f"callgrind: {line}")
        elif line.startswith("totals:"):
            totals = [int(v) for v in line.split()[1:]]
    if sum(c[0] for c in cost.values()) != totals[0]:
        raise common.BenchError("callgrind's Ir sum is not its total")
    return cost, taken, totals


def rsp_depths(instructions, code_starts):
    """Rewrite the place of each rsp-relative access of INSTRUCTIONS to the context offset (the module's text)."""
    depth, jumped = 0, True
    for i in instructions:
        if jumped or i.at in code_starts:
            depth = 0
        if i.access and i.access[2][0] == "rsp":
            loads, stores, (base, first, size) = i.access
            i.access = (loads, stores, (base, first - depth, size)) if first >= depth else None
        text = i.text
        if m := re.fullmatch(r"lea\s+rsp,\[rsp([+-]0x[0-9a-f]+)?\]", text):
            depth -= int(m[1] or "0", 0)
        elif m := re.fullmatch(r"(sub|add)\s+rsp,(0x[0-9a-f]+)", text):
            depth += int(m[2], 16) * (1 if m[1] == "sub" else -1)
        elif text.startswith("push"):
            depth += 8
        elif text.startswith("pop"):
            depth -= 8
        jumped = i.mnemonic in ("jmp", "ret")


def blocks_with_positions(instructions, starts, count):
    """[(first, count, last instruction, length, [(index, loads, stores, place, n)])] of the executed basic blocks."""
    found, jumped = [], True
    for i in instructions:
        n = count.get(i.at, 0)
        if not n:
            jumped = True
            continue
        if jumped or i.at in starts:
            found.append(counts.BasicBlock(i.at, n, i, []))
            found[-1].length = 0
        b = found[-1]
        b.last = i
        if i.access:
            b.accesses.append((b.length, *i.access, n))
        b.length += 1
        jumped = i.mnemonic.startswith("j")
    return found


def near(blocks, preds, limits):
    """{limit: (loads forwarded from a store at most LIMIT instructions back on the path, the read-modify-write chain's
    share of them: a read-modify-write's load from a read-modify-write's store)} for each of LIMITS."""
    top = max(limits)
    total, rmw, open_loads = dict.fromkeys(limits, 0.0), dict.fromkeys(limits, 0.0), {}
    for k, b in enumerate(blocks):
        for j, (pos, load, store, place, n) in enumerate(b.accesses):
            if not load:
                continue
            for qpos, qload, qstore, qplace, _ in reversed(b.accesses[:j]):
                if qstore and (fail := counts.fails(qplace, place)) is not None:
                    for limit in limits:
                        if not fail and pos - qpos <= limit:
                            total[limit] += n
                            rmw[limit] += n * (store and qload)
                    break
            else:
                open_loads.setdefault(place, []).append((k, pos, store, n))
    for place, where in open_loads.items():
        last = []  # per block: (distance of its last store to PLACE from its end, success, success of an rmw) or None
        for b in blocks:
            mine = None
            for pos, load, store, at, _ in reversed(b.accesses):
                if store and (fail := counts.fails(at, place)) is not None:
                    mine = b.length - pos, float(not fail), float((not fail) and load)
                    break
            last.append(mine)
        if all(m is None for m in last):
            continue
        # ok[r][k] (okr[r][k]): the share of the paths back from block k's end whose youngest store to PLACE is at most
        # r instructions back and holds the load's bytes (and is a read-modify-write's)
        ok, okr = [], []
        passing = [(k, b.length, preds[k]) for k, b in enumerate(blocks) if last[k] is None and preds[k]]
        for r in range(top + 1):
            a, ar = [0.0] * len(blocks), [0.0] * len(blocks)
            for k, m in enumerate(last):
                if m is not None and m[0] <= r:
                    a[k], ar[k] = m[1], m[2]
            for k, length, ps in passing:
                if r >= length:
                    b0, b1 = ok[r - length], okr[r - length]
                    a[k] = sum(s * b0[p] for p, s in ps)
                    ar[k] = sum(s * b1[p] for p, s in ps)
            ok.append(a)
            okr.append(ar)
        for k, pos, is_rmw, n in where:
            for limit in limits:
                if limit >= pos:
                    total[limit] += n * sum(s * ok[limit - pos][p] for p, s in preds[k])
                    if is_rmw:
                        rmw[limit] += n * sum(s * okr[limit - pos][p] for p, s in preds[k])
    return {limit: (total[limit], rmw[limit]) for limit in limits}


def analyse(text, block_map, work):
    cost, taken, totals = parse(text)
    count = {a: c[0] for a, c in cost.items()}
    pinned = dict(line.split()[1:3] for line in block_map.splitlines() if line.startswith("pinned "))
    counts.PINNED = pinned
    counts.MEMORY = re.compile(r"(?:(\w+) PTR )?\[(" + "|".join(sorted(set(pinned.values()))) + r")([^\]]*)\]")
    code = counts.parse_map(block_map)
    texts, access = [], counts.state_access
    counts.state_access = lambda text, n: texts.append(text) or access(text, n)
    instructions = counts.disassemble(code, count, work)
    counts.state_access = access
    for i, text in zip(instructions, texts, strict=True):
        i.text = text
    starts = {start for start, _ in code} | {t for edges in taken.values() for t in edges}
    starts |= {i.target for i in instructions if i.target is not None}
    if "rsp" in pinned.values():
        rsp_depths(instructions, {start for start, _ in code})
    gen_addr = {a for start, body in code for a in range(start, start + len(body)) if a in cost}
    generated = sum(count[a] for a in gen_addr)
    ev = {e: k for k, e in enumerate(EVENTS)}
    gen = lambda *es: sum(cost[a][ev[e]] for a in gen_addr for e in es)  # noqa: E731
    tot = lambda *es: sum(totals[ev[e]] for e in es)  # noqa: E731
    blocks = counts.basic_blocks(instructions, starts, count)
    preds = counts.predecessors(blocks, taken, count)
    result = {"generated": generated, "rust": totals[0] - generated,
              "forwardings": round(counts.failed_forwardings(blocks, preds)),
              "loads": sum(n for b in blocks for load, _, _, n in b.accesses if load),
              "stores": sum(n for b in blocks for _, store, _, n in b.accesses if store),
              "i1": tot("I1mr"), "i1_gen": gen("I1mr"), "ll": tot("ILmr", "DLmr", "DLmw"),
              "ll_gen": gen("ILmr", "DLmr", "DLmw"), "d1": tot("D1mr", "D1mw"),
              "bytes": sum(len(body) for _, body in code)}
    pblocks = blocks_with_positions(instructions, starts, count)
    assert [b.first for b in pblocks] == [b.first for b in blocks]
    for limit, (n, r) in near(pblocks, preds, NEAR).items():
        result[f"near{limit}"], result[f"rmw{limit}"] = round(n), round(r)
    return result


def measure(runner, elf, work):
    shutil.rmtree(work, ignore_errors=True)
    work.mkdir(parents=True)
    cmd = ["setarch", "-R", shutil.which("valgrind"), "-q", "--tool=callgrind", "--cache-sim=yes", *CACHE,
           "--smc-check=all", "--dump-instr=yes", "--collect-jumps=yes", f"--toggle-collect=*{counts.WINDOW}*",
           "--callgrind-out-file=callgrind.out", runner, elf, "map"]
    r = common.finished(cmd, env={}, timeout=3600, cwd=work, log=work / "stderr.txt")
    stops = re.search(r"^stops (\w*)$", r.stdout, re.M)
    common.verdict(elf.stem, list(stops[1]) if stops else [], work, counts.build.COREMARK_ITERATIONS)
    if r.returncode:
        raise common.failure(cmd, r)
    result = analyse((work / "callgrind.out").read_text(), (work / "map").read_text(), work)
    (work / "callgrind.out").unlink()
    return result


if __name__ == "__main__":
    runners, elfs, out, jobs = pathlib.Path(sys.argv[2]), pathlib.Path(sys.argv[3]), pathlib.Path(sys.argv[4]), int(
        sys.argv[5])
    out.mkdir(parents=True, exist_ok=True)
    for v in sys.argv[6:]:
        with concurrent.futures.ProcessPoolExecutor(jobs) as pool:
            runs = {b: pool.submit(measure, runners / f"profile-{v}", elfs / f"{b}.elf", out / "w" / f"{v:_<5}" / b)
                    for b in common.BENCHMARKS}
            numbers = {b: run.result() for b, run in runs.items()}
        (out / f"{v}.json").write_text(json.dumps(numbers, indent=1))
        print(v, *(f"{k}={sum(n[k] for n in numbers.values())}" for k in numbers["coremark"]), flush=True)
