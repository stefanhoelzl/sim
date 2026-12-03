"""cold.py ROOT RUNNER TODAY OUT: the executed cold paths per benchmark. RUNNER is the count branch's profile runner,
whose map adds a line `cold <block> <offset>:<s|m>...` per block: each cold path's start in the block, `s` for the
flash read of a load (it stays beside the hot code in variant 4), `m` for every other (it moves to the second area).
One callgrind run per gate ELF (the window, setarch -R, Ir), the block bytes checked equal to TODAY/<bench>/today_0/map
(today's runner at shift 0). Per benchmark, of the generated code's executed instructions: their count and their bytes
(each instruction's length times its count), and the distinct bytes and 64-byte lines executed, for the hot code
(start to the first cold path), the paths that stay, and the paths that move. OUT/cold.json and the table."""
import concurrent.futures, json, pathlib, re, shutil, subprocess, sys

ROOT, RUNNER, TODAY, OUT = (pathlib.Path(a) for a in sys.argv[1:5])
sys.path.insert(0, str(ROOT / "tools/bench")); sys.dont_write_bytecode = True
import build, common, counts  # noqa: E402

counts.PINNED = {"state": "r14", "context": "rsp"}
counts.MEMORY = re.compile(r"(?:(\w+) PTR )?\[(r14|rsp)([^\]]*)\]")


def blocks_of(text):
    """Each block's start, end, pc, and length: the bytes differ by the slow paths' Rust addresses alone."""
    return [(*f[1:4], len(f[4])) for f in (l.split() for l in text.splitlines() if l.startswith("block"))]


def one(b):
    work = OUT / b
    shutil.rmtree(work, ignore_errors=True); work.mkdir(parents=True)
    cmd = ["setarch", "-R", shutil.which("valgrind"), "-q", "--tool=callgrind", "--smc-check=all", "--dump-instr=yes",
           "--collect-jumps=yes", f"--toggle-collect=*{counts.WINDOW}*", "--callgrind-out-file=callgrind.out",
           str(RUNNER), str(build.elf_dir() / f"{b}.elf"), "map"]
    r = subprocess.run(cmd, cwd=work, env={}, capture_output=True, text=True, timeout=3600)
    assert "stops 120" in r.stdout, r.stdout[-300:] + r.stderr[-300:]
    text = (work / "map").read_text()
    assert blocks_of(text) == blocks_of((TODAY / b / "today_0" / "map").read_text()), f"{b}: the code differs"
    count, _, _ = counts.parse_callgrind((work / "callgrind.out").read_text())
    code = counts.parse_map(text)
    cold = {int(f[1], 16): [(int(o, 16), k) for o, k in (x.split(":") for x in f[2:])]
            for f in (l.split() for l in text.splitlines() if l.startswith("cold "))}
    instructions = counts.disassemble(code, count, work)
    starts = sorted(s for s, _ in code)
    import bisect
    res = {k: {"instructions": 0, "bytes": 0, "distinct": 0, "lines": set()} for k in ("hot", "s", "m")}
    for i in instructions:
        n = count.get(i.at, 0)
        if not n:
            continue
        start = starts[bisect.bisect_right(starts, i.at) - 1]
        off, kind = i.at - start, "hot"
        for o, k in cold.get(start, []):
            if o <= off:
                kind = k
        r_ = res[kind]
        r_["instructions"] += n; r_["bytes"] += n * (i.after - i.at); r_["distinct"] += i.after - i.at
        r_["lines"] |= set(range(i.at // 64, (i.after - 1) // 64 + 1))
    (work / "callgrind.out").unlink()
    for r_ in res.values():
        r_["lines"] = len(r_["lines"])
    return b, res


OUT.mkdir(parents=True, exist_ok=True)
with concurrent.futures.ProcessPoolExecutor(8, mp_context=__import__("multiprocessing").get_context("fork")) as pool:
    data = dict(pool.map(one, common.BENCHMARKS))
(OUT / "cold.json").write_text(json.dumps(data, indent=1))
print("Shares of the executed generated code: the paths that move (m) and the flash reads that stay (s); "
      "instructions, bytes (length times count), distinct bytes, 64-byte lines.\n")
print("| benchmark | instructions m / s | bytes m / s | distinct bytes m / s | lines m / s |\n|---|---|---|---|---|")
tot = {k: {q: 0 for q in ("instructions", "bytes", "distinct", "lines")} for k in ("hot", "s", "m")}
for b, res in data.items():
    cells = []
    for q in ("instructions", "bytes", "distinct", "lines"):
        all_ = sum(res[k][q] for k in res)
        cells.append(f"{100 * res['m'][q] / all_:.2f} / {100 * res['s'][q] / all_:.2f} %")
        for k in res:
            tot[k][q] += res[k][q]
    print(f"| {b} | " + " | ".join(cells) + " |")
print("| all 20 | " + " | ".join(f"{100 * tot['m'][q] / sum(tot[k][q] for k in tot):.2f} / "
                                 f"{100 * tot['s'][q] / sum(tot[k][q] for k in tot):.2f} %"
                                 for q in ("instructions", "bytes", "distinct", "lines")) + " |")
