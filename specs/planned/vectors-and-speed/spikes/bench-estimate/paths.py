#!/usr/bin/env -S uv run --no-project --script
"""Failed store forwardings from one callgrind run, no trace: paths.py RUNNERS ELFS OUT JOBS [VARIANT...]. Evidence.

callgrind (--collect-jumps=yes, the window only) gives the count of every host instruction and every jump, the chained
exits' included. The generated code's accesses relative to r14 and r15 are at the same place always, so a load's fate is
the first store, backwards, that touches any of its bytes: it fails if that store doesn't hold them all. Inside a basic
block that store is known; before it, each predecessor counts with its share of the entries (a first-order Markov
chain), and theirs before, up to ROUNDS basic blocks. A guest's access (any other base, or an index) touches no state.
One JSON per variant: {benchmark: {"ir": the generated code's instructions, "fails": {rounds: expected failures},
"cpu", "wall"}}.
"""
import concurrent.futures, json, os, pathlib, resource, subprocess, sys, time

import static  # accesses()

ROUNDS = (0, 1, 2, 4, 8, 16, 32, 64)


def counts(path):
    """(instruction counts, {source: {target: taken}}, sources that always jump) of a callgrind file. Callgrind's
    instruction counts are exact; its jump counts are not (a jump taken 7681 of 6789 times), so they only start the
    flow (balance)."""
    count, taken, always, ran, prev, pending = {}, {}, set(), {}, 0, None

    def at(tok):
        return prev if tok == "*" else prev + int(tok, 0) if tok[0] in "+-" else int(tok, 0)

    for line in open(path):
        c = line[0]
        if c.isdigit() or c in "+-*":
            parts = line.split()
            prev = at(parts[0])
            if pending is None:
                count[prev] = count.get(prev, 0) + (int(parts[2]) if len(parts) > 2 else 0)
            elif pending:
                n, target, total = pending
                edges = taken.setdefault(prev, {})
                edges[target] = edges.get(target, 0) + n
                if total is None:
                    always.add(prev)
                else:
                    ran[prev] = ran.get(prev, 0) + total
            pending = None
        elif line.startswith("calls="):
            pending = ()
        elif line.startswith("jump="):
            n, target = line[5:].split()[:2]
            pending = int(n), at(target), None
        elif line.startswith("jcnd="):
            n, target = line[5:].split()[:2]
            pending = int(n.split("/")[0]), at(target), int(n.split("/")[1])
        elif line.startswith("positions:"):
            assert line.split()[1:] == ["instr", "line"], line
    return count, taken, always


def balance(edges, out, into, rounds=200):
    """The flow on EDGES {(source, target): start} with OUT[source] leaving and INTO[target] arriving: proportional
    fitting, exact where the counts decide the flow, else the start's proportions (source None: free)."""
    flow = dict(edges)
    for _ in range(rounds):
        for k, want in ((0, out), (1, into)):
            sums = {}
            for e, n in flow.items():
                sums[e[k]] = sums.get(e[k], 0.0) + n
            for e in flow:
                if e[k] is not None and sums[e[k]]:
                    flow[e] *= want[e[k]] / sums[e[k]]
    return flow


def one(tmp, cwd, elf, stem):
    began, before = time.monotonic(), resource.getrusage(resource.RUSAGE_CHILDREN)
    own = time.process_time()
    cg, mp, raw = (tmp / f"{stem}.{x}" for x in ("p.cg", "p.map", "p.bin"))
    r = subprocess.run(["/usr/bin/valgrind", "--tool=callgrind", "--smc-check=all", "--dump-instr=yes",
                        "--collect-jumps=yes", "--toggle-collect=*profile::window*", f"--callgrind-out-file={cg}",
                        "./profile", elf, mp], cwd=cwd, env={}, capture_output=True, text=True, timeout=600,
                       stdin=subprocess.DEVNULL)
    assert r.returncode == 0, (stem, r.stderr[-400:])
    count, taken, always = counts(cg)
    blocks = [(int(a, 16), int(b, 16), bytes.fromhex(h)) for a, b, _, h in
              (line.split()[1:] for line in open(mp) if line.startswith("block "))]
    lo, hi = blocks[0][0], blocks[-1][1]
    image = bytearray(b"\x90" * (hi - lo))
    for a, b, code in blocks:
        body = code.rstrip(b"\0")  # the zeros that align the next block, which would hide its first instructions
        image[a - lo:b - lo] = body + b"\x90" * (b - a - len(body))
    raw.write_bytes(image)
    text = subprocess.run(["objdump", "-D", "-b", "binary", "-mi386:x86-64", "-M", "intel", f"--adjust-vma={lo:#x}", raw],
                          capture_output=True, text=True, check=True, timeout=600).stdout
    for p in (cg, mp, raw):
        p.unlink()
    # The basic blocks of the executed instructions: [first, accesses, count, last, next]; an access is (load, store,
    # (base, first byte, size), count).
    starts = {a for a, _, _ in blocks} | {t for e in taken.values() for t in e}
    code = []  # (address, next address, mnemonic, jump target or None, text) of every instruction
    for line in text.splitlines():
        parts = line.split("\t")
        if len(parts) < 2 or not (head := parts[0].strip()).endswith(":"):
            continue
        addr = int(head[:-1], 16)
        if len(parts) < 3:  # the rest of a long instruction's bytes
            code[-1][1] += len(parts[1].split())
            continue
        insn = parts[2].split("#")[0].strip()
        words = insn.split()
        target = int(words[-1], 16) if words and words[0].startswith("j") and words[-1].startswith("0x") else None
        code.append([addr, addr + len(parts[1].split()), words[0] if words else "", target, insn])
        if target is not None:
            starts.add(target)
    bbs, cur, jumped = [], None, True
    for addr, after, mn, target, insn in code:
        n = count.get(addr, 0)
        if not n:
            jumped = True
            continue
        if jumped or addr in starts:
            bbs.append([addr, [], n, addr, after, "", None])
            cur = bbs[-1]
        cur[3:] = [addr, after, mn, target]
        acc = static.accesses(insn)
        if acc and acc[2][0] in ("r14", "r15"):
            cur[1].append((*acc, n))
        jumped = mn.startswith("j")
    index = {bb[0]: k for k, bb in enumerate(bbs)}
    edges = {}
    for k, bb in enumerate(bbs):
        seen = taken.get(bb[3], {})
        ran = max(1, bb[2])
        targets = {t: min(n, ran) for t, n in seen.items()}
        if bb[6] is not None:
            targets.setdefault(bb[6], 0)
        if not (bb[5] == "jmp" or bb[5] == "ret"):
            targets[bb[4]] = targets.get(bb[4], 0) + max(0, ran - sum(seen.values()))
        for t, n in targets.items():
            if t in index:
                edges[k, index[t]] = n + 1e-3 * ran
    for k in range(len(bbs)):
        edges[None, k] = 1e-3  # an entry from Rust
    flow = balance(edges, [count[bb[3]] for bb in bbs], [bb[2] for bb in bbs])
    preds = [[] for _ in bbs]  # (predecessor, share of this block's entries)
    for (q, k), n in flow.items():
        if q is not None:
            preds[k].append((q, n / bbs[k][2]))
    ir = sum(n for a, n in count.items() if lo <= a < hi)
    unknown = round(sum(n for (q, _), n in flow.items() if q is None))

    def touch(store, load):
        """None, or whether the store fails the load."""
        (b, s, n), (c, l, m) = store, load
        if b != c or s + n <= l or l + m <= s:
            return None
        return not (s <= l and l + m <= s + n)

    loads, inside = {}, 0  # {place: [(basic block, count)] of the loads no store of their block decides}
    for k, bb in enumerate(bbs):
        for j, (load, _, place, n) in enumerate(bb[1]):
            if not load:
                continue
            for _, store, at, _ in reversed(bb[1][:j]):
                if store and (v := touch(at, place)) is not None:
                    inside += v * n
                    break
            else:
                loads.setdefault(place, []).append((k, n))
    fails = dict.fromkeys(ROUNDS, float(inside))
    for place, where in loads.items():
        last = []  # each block's own last word on the place: None, or 0 or 1
        for bb in bbs:
            for _, store, at, _ in reversed(bb[1]):
                if store and (v := touch(at, place)) is not None:
                    last.append(float(v))
                    break
            else:
                last.append(None)
        p = [0.0] * len(bbs)
        out = [v if v is not None else 0.0 for v in last]
        for r in range(1, max(ROUNDS) + 1):
            p = [sum(w * out[q] for q, w in ps) for ps in preds]
            if r in fails:
                fails[r] += sum(n * p[k] for k, n in where)
            out = [v if v is not None else x for v, x in zip(last, p)]
    after = resource.getrusage(resource.RUSAGE_CHILDREN)
    cpu = after.ru_utime + after.ru_stime - before.ru_utime - before.ru_stime + time.process_time() - own
    return {"ir": ir, "fails": {str(r): round(v) for r, v in fails.items()}, "unknown_entries": unknown,
            "cpu": cpu, "wall": time.monotonic() - began}


def main(runners, elfs, out, jobs, *variants):
    runners, elfs, out = (pathlib.Path(p).resolve() for p in (runners, elfs, out))
    out.mkdir(parents=True, exist_ok=True)
    with concurrent.futures.ProcessPoolExecutor(int(jobs)) as pool:
        for v in variants or sorted(p.name for p in runners.iterdir()):
            t = time.monotonic()
            todo = {e.stem: pool.submit(one, out, runners / v, e, f"{v}.{e.stem}") for e in sorted(elfs.glob("*.elf"))}
            res = {b: f.result() for b, f in todo.items()}
            (out / f"{v}.json").write_text(json.dumps(res, sort_keys=True) + "\n")
            print(f"{v}: wall {time.monotonic() - t:.1f} s, CPU {sum(r['cpu'] for r in res.values()):.1f} s, "
                  f"load {os.getloadavg()[0]:.1f}", flush=True)


if __name__ == "__main__":
    main(*sys.argv[1:])
