#!/usr/bin/env -S uv run --no-project --script
"""A cheap stand-in for the trace: static.py RUNNERS ELFS OUT [JOBS], evidence, not a tool of x.

Per variant and benchmark, callgrind's count per host address in the window (about 2 s a benchmark), and inside each
compiled block, in address order, the loads of a state or stack word (base r14, r15, or rsp, no index) whose youngest
store in the block doesn't hold all their bytes: each counts as often as the load ran. It misses every store in an
earlier block and every guest access. OUT/static.json: {variant: {benchmark: count}}.
"""
import concurrent.futures, json, pathlib, re, subprocess, sys

SIZES = {"BYTE": 1, "WORD": 2, "DWORD": 4, "QWORD": 8, "XMMWORD": 16}
MEM = re.compile(r"(BYTE|WORD|DWORD|QWORD|XMMWORD) PTR \[(r14|r15|rsp)([+-]0x[0-9a-f]+)?\]")
NO_LOAD = re.compile(r"^(mov|set\w+|movaps|movups|movd|movq)$")


def accesses(text):
    """(loads, stores, (base, first, size)) of an objdump line, or None."""
    toks = text.split()
    while toks and toks[0].startswith(("rex", "data16")):
        toks.pop(0)
    if not toks or not (m := MEM.search(text)) or toks[0] in ("lea", "nop"):
        return None
    place = m[2], int(m[3] or "0", 0), SIZES[m[1]]
    if "PTR [" not in " ".join(toks[1:]).split(",")[0] or toks[0] in ("cmp", "test", "bt", "push", "call", "jmp"):
        return True, False, place
    return not NO_LOAD.match(toks[0]), True, place


def one(tmp, cwd, elf, stem):
    cg, mp, raw = (tmp / f"{stem}.{x}" for x in ("s.cg", "s.map", "s.bin"))
    r = subprocess.run(["/usr/bin/valgrind", "--tool=callgrind", "--smc-check=all", "--dump-instr=yes",
                        "--toggle-collect=*profile::window*", f"--callgrind-out-file={cg}", "./profile", elf, mp],
                       cwd=cwd, env={}, capture_output=True, text=True, timeout=600, stdin=subprocess.DEVNULL)
    assert r.returncode == 0, (stem, r.stderr[-400:])
    count, npos, prev, call = {}, 1, [0], False
    for line in open(cg):
        if line[0].isdigit() or line[0] in "+-*":
            parts = line.split()
            for k in range(npos):
                t = parts[k]
                prev[k] = prev[k] if t == "*" else prev[k] + int(t, 0) if t[0] in "+-" else int(t, 0)
            if not call and len(parts) > npos:
                count[prev[0]] = count.get(prev[0], 0) + int(parts[npos])
            call = False
        elif line.startswith("calls="):
            call = True
        elif line.startswith("positions:"):
            npos = len(line.split()) - 1
            prev = [0] * npos
    blocks = [(int(a, 16), int(b, 16), bytes.fromhex(h)) for a, b, _, h in
              (line.split()[1:] for line in open(mp) if line.startswith("block "))]
    lo = blocks[0][0]
    image = bytearray(b"\x90" * (blocks[-1][1] - lo))
    for a, b, code in blocks:
        image[a - lo:b - lo] = code
    raw.write_bytes(image)
    text = subprocess.run(["objdump", "-D", "-b", "binary", "-mi386:x86-64", "-M", "intel", f"--adjust-vma={lo:#x}", raw],
                          capture_output=True, text=True, check=True, timeout=600).stdout
    for p in (cg, mp, raw):
        p.unlink()
    starts, last, fails = {a for a, _, _ in blocks}, {}, 0
    for n, line in enumerate(text.splitlines()):
        parts = line.split("\t")
        if len(parts) < 3 or not re.match(r"\s*[0-9a-f]+:$", parts[0]):
            continue
        addr = int(parts[0].strip()[:-1], 16)
        if addr in starts:
            last = {}
        if not (acc := accesses(parts[2].split("#")[0].strip())):
            continue
        loads, stores, (base, at, size) = acc
        where = [(base, at + k) for k in range(size)]
        if loads and len({last.get(w) for w in where}) > 1:
            fails += count.get(addr, 0)
        if stores:
            last.update(dict.fromkeys(where, n))
    return fails


def main(runners, elfs, out, jobs="4"):
    runners, elfs, out = (pathlib.Path(p).resolve() for p in (runners, elfs, out))
    with concurrent.futures.ThreadPoolExecutor(int(jobs)) as pool:
        todo = {v.name: {e.stem: pool.submit(one, out, v, e, f"{v.name}.{e.stem}") for e in sorted(elfs.glob("*.elf"))}
                for v in sorted(runners.iterdir())}
        res = {v: {b: f.result() for b, f in d.items()} for v, d in todo.items()}
    (out / "static.json").write_text(json.dumps(res, sort_keys=True) + "\n")


if __name__ == "__main__":
    main(*sys.argv[1:])
