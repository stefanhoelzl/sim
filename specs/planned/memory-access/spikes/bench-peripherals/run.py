#!/usr/bin/env python3
"""Spike study code (specs/planned/memory-access/spikes/bench-peripherals.md), never run by ./x: runs the spike's
firmware on one competitor RUNS times with tools/bench/core.py's measure (the window between the triggers, as
`./x bench-reference` times it) and checks each run: the firmware's verdict, and the model's counts against the
firmware's (MODE mmio; MODE ram expects no access to the model). One JSON line per run, then a summary line.

  uv run --no-project python -I run.py SIM MODE ELF OUT [--runs 5] [--cpus 8,10] [--qemu BIN [--lockless]]
      [--unicorn BIN]

SIM: qemu, qemu-icount, renode, or unicorn. --qemu: the QEMU with the device (qemu/build.sh); --unicorn: the
runner copy (unicorn/run.c); --lockless: the QEMU device's lockless=on. OUT: an empty scratch directory for the runs.
"""
import argparse, json, pathlib, re, statistics, sys

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[4]
sys.dont_write_bytecode = True
sys.path.insert(0, str(ROOT / "tools/bench"))
import core  # noqa: E402
from sims import qemu_icount, renode  # noqa: E402

FIFO = {"renode": 0x40403000, "qemu": 0x40403000, "unicorn": 0x40003000}  # bench_plat.h; the port follows at +0x1000
REPL = """using "{base}"

benchSpike: Miscellaneous.BenchSpike @ sysbus <{fifo:#x}, +0x2000>
"""
RESC = """include @{cs}
mach create "bench"
machine LoadPlatformDescription @{repl}
sysbus LoadELF @{elf}
emulation SetGlobalAdvanceImmediately true
machine StartGdbServer {port}
"""


def command(sim, elf, run_dir, index, a):
    """(argv, gdb, env) of one run, as the adapters of tools/bench/sims/ give them."""
    if sim in ("qemu", "qemu-icount"):
        argv = [a.qemu, "-M", "mps2-an505", "-nographic", "-monitor", "none", "-serial", "null",
                "-semihosting-config", "enable=on,target=native",
                "-device", f"bench-spike,fifo={FIFO['qemu']:#x},port={FIFO['qemu'] + 0x1000:#x}"
                f"{',lockless=on' if a.lockless else ''}", "-kernel", elf]
        return [*argv, *(qemu_icount.ARGUMENTS if sim == "qemu-icount" else [])], None, None
    if sim == "unicorn":
        return [a.unicorn, elf, hex(core.symbol(elf, "bench_out")), hex(core.symbol(elf, "bench_out_len"))], None, None
    port, files = renode.GDB_PORT_BASE + 500 + index % 100, run_dir.with_name(run_dir.name + ".renode")
    files.mkdir(parents=True, exist_ok=True)
    (files / "spike.repl").write_text(REPL.format(base=renode.REPL, fifo=FIFO["renode"]))
    (files / "run.resc").write_text(RESC.format(cs=HERE / "renode/BenchSpike.cs", repl=files / "spike.repl", elf=elf,
                                                port=port))
    (files / "cmds.gdb").write_text(renode.COMMANDS.format(port=port,
                                                           handler=core.symbol(elf, "Trigger_Handler") & ~1))
    gdb = [str(renode.GDB), "-nx", "-batch", "-x", str(files / "cmds.gdb"), str(elf)]
    return ([*renode.NETNS, renode.BINARY, "--disable-gui", "-P", "-1", "--plain", "-e",
             f"include @{files / 'run.resc'}"],
            (lambda pid: ["nsenter", "--target", str(pid), "--user", "--net", "--preserve-credentials", *gdb],
             "GDB server with all CPUs started"),
            {**core.os.environ, "HOME": str(files)})


def check(mode, run_dir, stdout):
    """The firmware's line and the model's counts; ValueError where they disagree."""
    out = (run_dir / "out.bin").read_text()
    m = re.fullmatch(r"n (\d+) polls (\d+) sum ([0-9a-f]+) ticks (\d+)\n", out)
    if not m:
        raise ValueError(f"output {out!r}")
    n, polls = int(m[1]), int(m[2])
    text = stdout + (run_dir / "log.txt").read_text(errors="replace")
    counts = {(b, int(o, 16), d): int(c) for b, o, d, c in re.findall(r"^count (\w+) 0x([0-9a-f]+) ([rw]) (\d+)\s*$",
                                                                      text, re.M)}
    want = {} if mode == "ram" else {("fifo", 0x00, "w"): 1, ("fifo", 0x0C, "r"): polls, ("fifo", 0x08, "r"): n,
                                     ("port", 0x00, "w"): n, ("port", 0x04, "w"): n, ("port", 0x00, "r"): n}
    if counts != want:
        raise ValueError(f"model counts {counts}, firmware's {want}")
    return {"n": n, "polls": polls, "sum": m[3], "ticks": int(m[4]), "model_accesses": sum(counts.values())}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("sim", choices=["qemu", "qemu-icount", "renode", "unicorn"])
    ap.add_argument("mode", choices=["mmio", "ram"])
    ap.add_argument("elf", type=pathlib.Path)
    ap.add_argument("out", type=pathlib.Path)
    ap.add_argument("--runs", type=int, default=5)
    ap.add_argument("--cpus", default="8,10")
    ap.add_argument("--qemu", type=pathlib.Path)
    ap.add_argument("--unicorn", type=pathlib.Path)
    ap.add_argument("--lockless", action="store_true", help="QEMU: the device without the BQL")
    a = ap.parse_args()
    cpus = [int(c) for c in a.cpus.split(",")]
    name, results = a.sim + ("-lockless" if a.lockless else ""), []
    for k in range(a.runs):
        run_dir = a.out / f"{name}-{a.mode}-{k}"
        argv, gdb, env = command(a.sim, a.elf.resolve(), run_dir, k, a)
        r = core.measure(argv, run_dir, benchmark="benchport", cpus=cpus, iterations=0, gdb=gdb, env=env)
        line = {"sim": name, "mode": a.mode, "run": k, "window_s": round(r["window_s"], 4), "load1": r["load1"],
                **check(a.mode, run_dir, r["stdout"])}
        results.append(line)
        print(json.dumps(line), flush=True)
    w = [r["window_s"] for r in results]
    same = {key: len({r[key] for r in results}) == 1 for key in ("polls", "sum", "ticks", "model_accesses")}
    print(json.dumps({"sim": name, "mode": a.mode, "runs": len(w), "min_s": min(w), "max_s": max(w),
                      "median_s": statistics.median(w), "spread": round(max(w) / min(w) - 1, 4),
                      "ns_per_access": round(min(w) / (5 * results[0]["n"]) * 1e9, 2), "identical": same,
                      "ticks": sorted({r["ticks"] for r in results})}))


if __name__ == "__main__":
    main()
