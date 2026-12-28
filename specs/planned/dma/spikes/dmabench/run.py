"""Runs of feature 3e on the two competitors, through ./x bench-reference's adapters (core.run_adapter), each with a
timeout and its lines checked by common.verdict:

  uv run --no-project python -I specs/planned/dma/spikes/dmabench/run.py lines RUNS [ELF...]
      the competitor builds of tools/bench/build.py: RUNS runs of each ELF, by default dmabench's eleven and the
      fourteen of the bench peripherals
  uv run --no-project python -I specs/planned/dma/spikes/dmabench/run.py gate [ELF...]
      one run of each at the gate build's scale
  uv run --no-project python -I specs/planned/dma/spikes/dmabench/run.py counts [ELF...]
      the same on debug builds of the firmware and of the hosts (debug_hosts.py): per call the board's events, the bytes,
      the cycles of the window, and the instructions that the core executed in it, awake, with their difference from
      sim's (bench/rates.toml): feature 5c's test of the rates
  uv run --no-project python -I specs/planned/dma/spikes/dmabench/run.py budget [ELF...]
      each kernel's handlers, how often they run in the gate's calls and how long at most (budget.c)
  uv run --no-project python -I specs/planned/dma/spikes/dmabench/run.py faults
      FAULTS on Renode, whose C model mutate.py patches: one wrong, dropped, or lost unit each, which a run must fail for
  uv run --no-project python -I specs/planned/dma/spikes/dmabench/run.py rates [CYCLES-PER-1000-INSTRUCTIONS...]
      the same as budget, every ELF at each rate, its reloads by that rate

Everything is written below target/scratch/dmabench."""
import os, pathlib, re, shutil, subprocess, sys, tomllib

ROOT = pathlib.Path(__file__).resolve().parents[5]
sys.dont_write_bytecode = True
sys.path.insert(0, str(ROOT / "tools/bench"))
import build  # noqa: E402
import common  # noqa: E402
import core  # noqa: E402
import tool.bench_peripherals  # noqa: E402
import tool.qemu  # noqa: E402
from sims import qemu, qemu_icount, renode  # noqa: E402

OUT = ROOT / "target/scratch/dmabench"
HOSTS = {"qemu-icount": qemu_icount, "renode": renode}
RUN_TIMEOUT = 180  # seconds


def run(adapter, name, elf_dir, index):
    return core.run_adapter(adapter, name, OUT / "runs", index, elf_dir=elf_dir,
                            cpus={adapter.CORES: core.choose_cpus(adapter.CORES)})


def gate_sizes(adapter):
    """The gate build's sizes on ADAPTER's platform layer, its ticks at the ELFs' rates."""
    return {**build.sizes(), "target": adapter.TARGET, "reloads": build.reloads(adapter.TARGET)}


def report(host, name, elf_dir, runs):
    times, failed = [], None
    for k in range(runs):
        try:
            times.append(run(HOSTS[host], name, elf_dir, k)["window_s"])
        except common.BenchError as e:
            failed = failed or str(e)
    span = f"{min(times):.2f} to {max(times):.2f} s" if times else ""
    print(f"{host:12} {name:32} {len(times)} of {runs} {span}{'  ' + failed if failed else ''}", flush=True)
    return failed is None


def debug_hosts():
    """The adapters' hosts replaced by the debug builds, which must be there (debug_hosts.py)."""
    hosts = OUT / "hosts"
    tool.qemu.path = lambda: hosts / "qemu/build/qemu-system-arm"
    tool.bench_peripherals.path = lambda: hosts / "renode/libbench_peripherals.so"
    renode.PERIPHERAL = hosts / "renode/BenchPeripherals.cs"


def counts(host, name, elf_dir):
    """What a call does, from the lines of the window's two ends in the host's log."""
    run(HOSTS[host], name, elf_dir, 0)
    log = "".join((OUT / "runs" / HOSTS[host].NAME / name / f).read_text(errors="replace") for f in ("log.txt", "stdout.txt"))
    awake = [int(n) for n in re.findall(r"awake (\d+)", log)]
    events = [(int(t), dict((k, int(v)) for k, v in re.findall(r" ([\w-]+) (\d+)", rest)))
              for t, rest in re.findall(r"bench board events at (\d+):(.*)", log)]
    if len(awake) != 2 or len(events) != 2:
        raise common.BenchError(f"{host} {name}: {len(awake)} and {len(events)} lines of the window's ends, not 2")
    calls = build.DMABENCH[name][1] if build.DMABENCH[name] else 1
    (start, before), (end, after) = events
    moved = {k: after[k] - before[k] for k in after if after[k] != before[k]}
    size = moved.get("beat-bytes", 0) + moved.get("pixel-bytes", 0)
    executed, rate = awake[1] - awake[0], tomllib.loads(build.RATES.read_text())[name]
    print(f"{host:12} {name:22} calls {calls:4} bytes {size / calls:.2f} cycles {(end - start) / calls:.0f} awake "
          f"{executed / calls:.0f} sim {rate['instructions'] / calls:.0f} "
          f"{100 * (executed / rate['instructions'] - 1):+.2f} %  " + " ".join(f"{k} {v / calls:g}" for k, v in moved.items()), flush=True)


def budget(host, name, elf_dir, note=""):
    adapter, prefix = HOSTS[host], build.DMABENCH[name][0]
    startup, *others = build.common_sources(adapter.TARGET)
    fw = build.FW
    build.link(elf_dir / f"{name}.elf", adapter.TARGET,
               [startup, fw / "common/vectors_lines.c", *others, fw / "membench/membench_common.c",
                pathlib.Path(__file__).with_name("budget.c"), fw / f"dmabench/{prefix.removeprefix('dmabench_')}.c"], [],
               [fw / "dmabench", fw / "irqbench", fw / "membench", fw / "common"],
               [f"-DKERNEL={prefix}", f"-DCALLS={build.DMABENCH[name][1]}", "-DDMABENCH_MIX",
                *(f"-D{kernel.replace('-', '_').upper()}_RELOAD={reload}"
                  for kernel, reload in build.dmabench_reloads(name, adapter.TARGET).items())])

    def verdict(benchmark, stops, run_dir, iterations):
        if stops != ["1", "2", "0"] or (run_dir / "r0.bin").read_bytes() != (1).to_bytes(4, "little"):
            raise common.RunFailed(f"{benchmark}: stops {''.join(stops)}")
    kept, core.verdict = core.verdict, verdict
    try:
        run(adapter, name, elf_dir, 0)
    finally:
        core.verdict = kept
    out = (OUT / "runs" / adapter.NAME / name / "out.bin").read_text().splitlines()
    print(f"{host:12} {name:22} {note}{'; '.join(out[1:]) or 'no interrupt'}", flush=True)


# (ELF, fault, the beat, pixel, or item from reset): in an early call of the gate's, or in the last one.
COPY, POLL, IRQ = 8224, 24_960, 13_056  # units of a call
FAULTS = [("copy", "flip1", 2 * COPY + 65), ("copy", "drop1", 113 * COPY + 3 * 2048 + 1000), ("copy", "droplast", 0),
          ("message-irq", "flip1", 500), ("message-poll", "flip1", 500), ("ring-in", "flip1", 500),
          ("ring-in", "flip1", 1500), ("ring-out", "flip1", 5000), ("ring-out", "flip1", 9500), ("periph", "flip0", 66),
          ("list", "flip1", 500), ("list", "loseitem", 2600), ("2d-poll", "flip1", 62),
          ("2d-poll", "drop1", 49 * POLL + 6), ("2d-poll", "drop1", 49 * POLL + 23_680 + 6),
          ("2d-irq", "flip1", 6528 + 10), ("head", "flip1", 148 + 100), ("dmabench", "flip1", 3 * COPY + 500),
          ("dmabench", "flip1", 830_100)]


def faults():
    adapter, work = renode, OUT / "faults"
    shutil.rmtree(work, ignore_errors=True)
    shutil.copytree(tool.qemu.PERIPHERALS, work / "model")
    subprocess.run([sys.executable, "-I", pathlib.Path(__file__).with_name("mutate.py"), work / "model"], check=True, timeout=60)
    library = work / "libbench_peripherals.so"
    subprocess.run(["cc", "-O2", "-std=gnu11", "-shared", "-fPIC", f"-I{work / 'model'}",
                    *tool.qemu.sources(work / "model"), "-o", library], check=True, timeout=120)
    tool.bench_peripherals.path = lambda: library
    # two calls and more of each kernel, so that an early call isn't the last
    sizes = gate_sizes(adapter)
    sizes["dmabench"] = {**sizes["dmabench"], "dmabench-ring-in": 3, "dmabench-ring-out": 3}
    build.build_dmabench(work, sizes)
    good = True
    for name, fault, at in FAULTS:
        name = name if name == "dmabench" else f"dmabench-{name}"
        os.environ.update(MUT=fault, MUTAT=str(at))
        try:
            run(adapter, name, work, 0)
            good, found = False, "PASSES"
        except common.RunFailed as e:
            found = "fails: " + str(e).split(": ", 1)[1].split(";")[0]
        print(f"{name:22} {fault:9} {at:8}  {found}", flush=True)
    return good


def rates(values):
    for host, adapter in HOSTS.items():
        for cycles in values:
            rated = lambda _: (cycles, 1000)  # noqa: E731
            build.bench_rate = qemu_icount.rate = qemu.rate = renode.rate = rated
            elf_dir = OUT / "rates" / adapter.TARGET
            elf_dir.mkdir(parents=True, exist_ok=True)
            for name in [n for n in build.DMABENCH if build.DMABENCH[n]]:
                try:
                    budget(host, name, elf_dir, f"at {cycles / 1000} cycles an instruction, {build.DMABENCH[name][1]} calls: ")
                except common.BenchError as e:
                    print(f"{host} {name} at {cycles / 1000}: {e}", flush=True)


def main(mode, *arguments):
    core.RUN_TIMEOUT = RUN_TIMEOUT
    good = True
    if mode == "lines":
        runs, names = int(arguments[0]), arguments[1:] or build.BENCH_BOARD
        for host, adapter in HOSTS.items():
            elf_dir = build.elf_dir(adapter.TARGET)
            for name in names:
                good &= report(host, name, elf_dir, runs)
    elif mode == "gate":
        for host, adapter in HOSTS.items():
            elf_dir = OUT / "gate" / adapter.TARGET
            elf_dir.mkdir(parents=True, exist_ok=True)
            build.build_dmabench(elf_dir, gate_sizes(adapter))
            for name in arguments or build.DMABENCH:
                good &= report(host, name, elf_dir, 1)
    elif mode in ("counts", "budget"):
        if mode == "counts":
            debug_hosts()
        for host, adapter in HOSTS.items():
            elf_dir = OUT / mode / adapter.TARGET
            elf_dir.mkdir(parents=True, exist_ok=True)
            if mode == "counts":
                build.build_dmabench(elf_dir, gate_sizes(adapter), ["-DBENCH_EVENTS"])
            for name in arguments or [n for n in build.DMABENCH if mode == "counts" or build.DMABENCH[n]]:
                {"counts": counts, "budget": budget}[mode](host, name, elf_dir)
    elif mode == "faults":
        good = faults()
    elif mode == "rates":
        rates([int(a) for a in arguments] or [1000, 1600, 1884, 2000, 2500])
    else:
        sys.exit(__doc__)
    sys.exit(not good)


if __name__ == "__main__":
    try:
        main(*sys.argv[1:])
    except (common.BenchError, build.BuildError, build.ToolError) as e:
        sys.exit(f"dmabench: {e}")
