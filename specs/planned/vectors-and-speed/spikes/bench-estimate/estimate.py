#!/usr/bin/env -S uv run --no-project --script
"""The spike of a deterministic estimate for `./x bench` (specs/planned/vectors-and-speed/spikes/bench-estimate.md).

  estimate.py reader OUT                    builds forwards.rs to OUT/forwards (./x cargo, a package of its own in OUT)
  estimate.py collect READER RUNNERS ELFS OUT JOBS [VARIANT...]   callgrind and lackey runs of RUNNERS/<variant>/profile
                                            on every ELF of ELFS, JOBS at a time; one JSON per variant in OUT
  estimate.py callgrind RUNNERS ELFS OUT JOBS [VARIANT...]          the callgrind runs alone
  estimate.py lackey READER RUNNERS ELFS OUT JOBS [VARIANT...]      the lackey runs alone

Each run starts in the variant's directory with an empty environment and relative paths, since the stack's alignment
depends on both. callgrind simulates the caches of the Ryzen 7 7840U (lscpu -C) and its own branch predictor, for the
window only; lackey traces the whole run through a pipe, of which the reader counts the window.
"""
import concurrent.futures, fcntl, json, os, pathlib, re, shutil, subprocess, sys, time

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[4]
TIMEOUT = 3600  # seconds, of each run
BIAS = 0x108000  # valgrind's load address of a position-independent program
F_SETPIPE_SZ = 1031
CACHES = ["--I1=32768,8,64", "--D1=32768,8,64", "--LL=16777216,16,64"]
EVENTS = ["Ir", "Dr", "Dw", "I1mr", "D1mr", "D1mw", "ILmr", "DLmr", "DLmw", "Bc", "Bcm", "Bi", "Bim"]


def build_reader(out):
    out.mkdir(parents=True, exist_ok=True)
    (out / "src").mkdir(exist_ok=True)
    shutil.copy(HERE / "forwards.rs", out / "src/main.rs")
    (out / "Cargo.toml").write_text('[package]\nname = "forwards"\nversion = "0.0.0"\nedition = "2024"\n\n[workspace]\n')
    subprocess.run([ROOT / "x", "cargo", "build", "--release", "--manifest-path", out / "Cargo.toml", "--target-dir",
                    out / "target"], cwd=ROOT, check=True, timeout=600, stdin=subprocess.DEVNULL)
    shutil.copy(out / "target/release/forwards", out / "forwards")


def window_entry(runner):
    out = subprocess.run(["nm", runner], capture_output=True, text=True, check=True, timeout=60).stdout
    addr = [int(line.split()[0], 16) for line in out.splitlines() if re.search(r"7profile6window", line)]
    assert len(addr) == 1, (runner, addr)
    return addr[0] + BIAS


def block_map(path):
    blocks, cycles = [], None
    for line in open(path):
        word, *rest = line.split()
        if word == "cycles":
            cycles = int(rest[1])
        elif word == "block":
            blocks.append((int(rest[0], 16), int(rest[1], 16)))
    return blocks[0][0], blocks[-1][1], cycles


def callgrind(tmp, cwd, elf, stem):
    cg, mp = tmp / f"{stem}.cg", tmp / f"{stem}.cg.map"
    t = time.monotonic()
    r = subprocess.run(["/usr/bin/valgrind", "--tool=callgrind", "--smc-check=all", "--dump-instr=yes", "--cache-sim=yes",
                        "--branch-sim=yes", *CACHES, "--toggle-collect=*profile::window*",
                        f"--callgrind-out-file={cg}", "./profile", elf, mp], cwd=cwd, env={}, capture_output=True,
                       text=True, timeout=TIMEOUT, stdin=subprocess.DEVNULL)
    assert r.returncode == 0, (stem, r.stderr[-400:])
    wall = time.monotonic() - t
    first, last, cycles = block_map(mp)
    total, gen, npos, prev, call, stated = [0] * len(EVENTS), [0] * len(EVENTS), 1, [0], False, None
    for line in open(cg):
        c = line[0]
        if c.isdigit() or c in "+-*":
            parts = line.split()
            for k in range(npos):
                tok = parts[k]
                prev[k] = prev[k] if tok == "*" else prev[k] + int(tok, 0) if tok[0] in "+-" else int(tok, 0)
            if call:
                call = False
                continue
            into = (total, gen) if first <= prev[0] < last else (total,)
            for k, v in enumerate(parts[npos:]):
                for d in into:
                    d[k] += int(v)
        elif line.startswith("calls="):
            call = True
        elif line.startswith("positions:"):
            npos = len(line.split()) - 1
            prev = [0] * npos
        elif line.startswith("events:"):
            assert line.split()[1:] == EVENTS, line
        elif line.startswith("totals:"):
            stated = [int(x) for x in line.split()[1:]]
    assert stated == total[:len(stated)], (stem, stated, total)
    cg.unlink(), mp.unlink()
    return {"wall": wall, "cycles": cycles, "total": dict(zip(EVENTS, total)), "gen": dict(zip(EVENTS, gen))}


def lackey(tmp, cwd, elf, stem, reader, entry):
    mp = tmp / f"{stem}.lk.map"
    t = time.monotonic()
    r, w = os.pipe()
    try:
        fcntl.fcntl(w, F_SETPIPE_SZ, 1 << 20)
    except OSError:  # over the user's limit of pipe pages: the default size
        pass
    vg = subprocess.Popen(["/usr/bin/valgrind", "--tool=lackey", "--trace-mem=yes", "--smc-check=all", "--vgdb=no",
                           f"--log-fd={w}", "./profile", elf, mp], cwd=cwd, env={}, pass_fds=(w,),
                          stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    os.close(w)
    rd = subprocess.Popen([reader, f"{entry:x}"], stdin=r, stdout=subprocess.PIPE, text=True)
    os.close(r)
    try:
        out, _ = rd.communicate(timeout=TIMEOUT)
        assert vg.wait(timeout=60) == 0 and rd.returncode == 0, (stem, vg.returncode, rd.returncode)
    finally:
        for p in (vg, rd):
            if p.poll() is None:
                p.kill()
                p.wait()
    wall = time.monotonic() - t
    first, last, _ = block_map(mp)
    mp.unlink()
    res = {"wall": wall, "total": {}, "gen": {}}
    for line in out.splitlines():
        word, *rest = line.split()
        if word == "window":
            res["instrs"], res["loads"], res["stores"], res["lines"] = map(int, rest)
        else:
            key = ",".join(rest[1:4])  # kind, age in stores, age in instructions
            for where in ("total", "gen") if first <= int(rest[0], 16) < last else ("total",):
                res[where][key] = res[where].get(key, 0) + int(rest[4])
    return res


def collect(reader, runners, elfs, out, jobs, variants, tools):
    out.mkdir(parents=True, exist_ok=True)
    reader, runners, elfs, out = (pathlib.Path(p).resolve() for p in (reader, runners, elfs, out))
    variants = variants or sorted(p.name for p in runners.iterdir())
    with concurrent.futures.ThreadPoolExecutor(jobs) as pool:
        todo = {}
        for v in variants:
            entry = window_entry(runners / v / "profile")
            for elf in sorted(elfs.glob("*.elf")):
                b = elf.stem
                if "cg" in tools:
                    todo[v, b, "cg"] = pool.submit(callgrind, out, runners / v, elf, f"{v}.{b}")
                if "lk" in tools:
                    todo[v, b, "lk"] = pool.submit(lackey, out, runners / v, elf, f"{v}.{b}", reader, entry)
        for v in variants:
            res = {}
            for (x, b, tool), f in todo.items():
                if x == v:
                    res.setdefault(b, {})[tool] = f.result()
            (out / f"{v}.json").write_text(json.dumps(res, sort_keys=True) + "\n")
            print(v, flush=True)


def main(argv):
    match argv:
        case ["reader", out]:
            build_reader(pathlib.Path(out))
        case ["lackey", reader, runners, elfs, out, jobs, *variants]:
            collect(reader, runners, elfs, pathlib.Path(out), int(jobs), variants, ("lk",))
        case ["callgrind", runners, elfs, out, jobs, *variants]:
            collect("-", runners, elfs, pathlib.Path(out), int(jobs), variants, ("cg",))
        case ["collect", reader, runners, elfs, out, jobs, *variants]:
            collect(reader, runners, elfs, pathlib.Path(out), int(jobs), variants, ("cg", "lk"))
        case _:
            sys.exit(__doc__)


if __name__ == "__main__":
    main(sys.argv[1:])
