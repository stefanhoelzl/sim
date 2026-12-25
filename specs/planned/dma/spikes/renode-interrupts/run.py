#!/usr/bin/env python3
"""Spike study code (specs/planned/dma/spikes/renode-interrupts.md), never run by ./x: builds irq.S with the pinned
arm-none-eabi-gcc and runs it on the pinned Renode's STM32L552 with IrqProbe.cs at 0x4041_0000, its line on the NVIC's
90.

  uv run --no-project python -I run.py OUT cases [--sched action] [--runs 5] [--block-size N] [--quantum S]
                                                 [--real-time] [--gdb]
  uv run --no-project python -I run.py OUT lost  [... the same]
  uv run --no-project python -I run.py OUT cost  [... the same] [--period 1000] [--events 200000]

OUT: a scratch directory under target/. cases: per mode and P (the instructions of the arming store's translation
block before it) `delay: lateness` of the handler's first instruction, in instructions. lost: where the core sleeps for
good. cost: per segment the host's time.
--gdb: the core runs under GDB's `continue` with a breakpoint on the fault handler, as tools/bench/sims/renode.py's.
"""
import argparse, collections, os, pathlib, signal, statistics, subprocess, sys, time, tomllib

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[4]
BIN = pathlib.Path.home() / ".cache/sim-dev/bin"
REPL = ROOT / "bench/firmware/targets/renode-l552/stm32l552-bench.repl"
TIMEOUT = 100  # seconds, of each run
MODES = {0: "running", 1: "wfi", 2: "wfi, PRIMASK"}
ISB = 63
# Renode's GDB server listens on every address: a network namespace with only the loopback, as renode.py's
NETNS = ["unshare", "--user", "--map-root-user", "--net", "sh", "-c", 'ip link set lo up && exec "$@"', "sh"]


def renode():
    downloads = tomllib.loads((ROOT / "env/versions.toml").read_text())["download"]
    version = next(d["version"] for d in downloads if d["name"] == "renode-portable")
    return BIN.parent / f"native/renode-{version}/renode"


def build(out, a):
    elf = out / f"{a.what}.elf"
    flags = {"cases": [], "lost": ["-Wa,--defsym,LOST=1"],
             "cost": [f"-Wa,--defsym,COST=1,--defsym,PERIOD={a.period},--defsym,EVENTS={a.events}"]}[a.what]
    subprocess.run([BIN / "arm-none-eabi-gcc", "-mcpu=cortex-m33", "-mthumb", "-nostdlib", "-nostartfiles", *flags,
                    "-Wl,--no-warn-rwx-segments", "-T", HERE / "irq.ld", HERE / "irq.S", "-o", elf],
                   check=True, timeout=TIMEOUT, stdin=subprocess.DEVNULL)
    return elf


def run(d, elf, a):
    d.mkdir(parents=True, exist_ok=True)
    report = d / "report.txt"
    report.unlink(missing_ok=True)
    (d / "probe.repl").write_text("irqProbe: Miscellaneous.IrqProbe @ sysbus <0x40410000, +0x10000>\n"
                                  "    IRQ -> nvic@90\n")
    (d / "run.resc").write_text(
        f'include @{HERE / "IrqProbe.cs"}\nmach create "probe"\nmachine LoadPlatformDescription @{REPL}\n'
        f"machine LoadPlatformDescription @{d / 'probe.repl'}\nsysbus LoadELF @{elf}\n"
        + ("" if a.real_time else "emulation SetGlobalAdvanceImmediately true\n")
        + (f'emulation SetGlobalQuantum "{a.quantum}"\n' if a.quantum else "")
        + (f"cpu MaximumBlockSize {a.block_size}\n" if a.block_size else "")
        + ("machine StartGdbServer 47299\n" if a.gdb else "start\n"))
    env = {**os.environ, "HOME": str(d), "RM_SCHED": a.sched, "RM_OUT": str(report)}
    procs, start = [], time.monotonic()
    with open(d / "renode.log", "w") as log:
        def spawn(cmd):
            procs.append(subprocess.Popen(cmd, stdin=subprocess.DEVNULL, stdout=log, stderr=subprocess.STDOUT, env=env))
            return procs[-1]

        def wait(ready, what):
            while not ready():
                if procs[0].poll() is not None:
                    sys.exit(f"renode exited with {procs[0].returncode}: {d / 'renode.log'}")
                if time.monotonic() - start > TIMEOUT:
                    sys.exit(f"no {what} after {TIMEOUT} s: {d / 'renode.log'}")
                time.sleep(0.02)

        try:
            r = spawn([*(NETNS if a.gdb else []), renode(), "--disable-gui", "-P", "-1", "--plain", "-e",
                       f"include @{d / 'run.resc'}"])
            if a.gdb:
                wait(lambda: "GDB server with all CPUs started" in (d / "renode.log").read_text(), "GDB server")
                spawn(["nsenter", "--target", str(r.pid), "--user", "--net", "--preserve-credentials",
                       BIN / "arm-none-eabi-gdb", "-nx", "-batch", "-ex", "target remote 127.0.0.1:47299",
                       "-ex", "break fault", "-ex", "continue", elf])
            wait(report.exists, "report")
        finally:
            for p in reversed(procs):
                p.kill()
                p.wait(timeout=60)
    head, records = report.read_text().split("records\n")
    lines = head.splitlines()
    head = dict(line.split(" ", 1) for line in lines if not line.startswith(("lap", "latest", "systick", "asleep")))
    laps = [[int(v) for v in line.split()[1:]] for line in lines if line.startswith("lap")]
    latest = [int(line.split()[1]) for line in lines if line.startswith("latest")]
    head["said"] = ", ".join(line for line in lines if line.startswith(("systick", "asleep")))
    return (head,
            [[*lap, m] for lap, m in zip(laps, latest)],
            [[int(v) for v in line.split()] for line in records.splitlines()])


def cases(records, exact_count):
    """The lateness per case, in instructions. A running core's is the firmware's own count: the store and the counted
    instructions after it, less the delay. A sleeping core's is the time of the handler's first instruction less the
    due time; the PRIMASK mode's holds the four instructions from the wake to the interrupt."""
    table = collections.defaultdict(list)
    overdue = device = clock = 0
    slept = set()
    for case, arm, arm_n, due, fire, fire_n, fire_clock, entry, entry_n, entry_clock, counter, executed in records:
        mode, p, q, delay = case >> 30, case >> 24 & 63, case >> 20 & 15, case & 0xFFFFF
        late = executed + 1 - delay if mode == 0 else (entry - due) / 10
        table[MODES[mode], f"{100 * q} after the store", "ISB before it" if p == ISB else f"P {p}"].append((delay, late))
        overdue += fire != due
        clock += fire_clock != due
        device += delay >= 1000 and entry - due != 40 * (mode == 2)
        if mode and delay >= 1000:
            slept.add(entry_n - arm_n - (0 if p == ISB or exact_count else p))
    for key, rows in table.items():
        groups = []
        for delay, late in rows:
            if groups and groups[-1][1] == late:
                groups[-1][0].append(delay)
            else:
                groups.append(([delay], late))
        print("   ", ", ".join(key) + ":", "; ".join(
            f"{d[0]}{f'..{d[-1]}' if len(d) > 1 else ''}: {late:g}" for d, late in groups))
    print(f"    callbacks after their due time: {overdue}, with ClockSource.CurrentValue off it: {clock}; "
          f"delays from 1000 whose handler is off the device's due time: {device}; "
          f"ExecutedInstructions from the store to the handler, asleep: {sorted(slept)}")


def main():
    signal.signal(signal.SIGTERM, lambda *_: sys.exit("stopped"))  # so that run() kills Renode
    p = argparse.ArgumentParser()
    p.add_argument("out", type=pathlib.Path)
    p.add_argument("what", choices=["cases", "lost", "cost"])
    p.add_argument("--sched", default="action", choices=["action", "timer", "nosync", "guard", "restart"])
    p.add_argument("--runs", type=int, default=5)
    p.add_argument("--quantum")
    p.add_argument("--block-size", type=int)
    p.add_argument("--real-time", action="store_true")
    p.add_argument("--gdb", action="store_true")
    p.add_argument("--period", type=int, default=1000)
    p.add_argument("--events", type=int, default=200000)
    a = p.parse_args()
    out = a.out.resolve()
    out.mkdir(parents=True, exist_ok=True)
    elf = build(out, a)
    tag = (f"{a.what}-{a.sched}-b{a.block_size or 'default'}-q{a.quantum or 'default'}"
           + ("-realtime" if a.real_time else "") + ("-gdb" if a.gdb else ""))
    hashes, segments = collections.Counter(), []
    for i in range(a.runs):
        head, laps, records = run(out / f"{tag}-{i}", elf, a)
        if head["how"] not in ("end", "asleep"):
            sys.exit(f"{tag}: the firmware faulted")
        hashes[head["hash"]] += 1
        segments.append([[*(y - x for x, y in zip(b[:-1], e)), e[-1]] for b, e in zip(laps, laps[1:])])
    print(f"{tag}: load {os.getloadavg()[0]:.1f}, mips {head['mips']}, max block {head['max_block']}, "
          f"quantum {head['quantum']} ns, {len(records)} records, hashes {dict(hashes)}\n    {head['said']}")
    if a.what == "cases":
        cases(records, a.block_size == 1)
    for name, runs in zip(["computing", "asleep"], zip(*segments)):
        guest = {tuple(r[1:]) for r in runs}
        ns, (instructions, virtual, fired, late, latest) = sorted(r[0] / 1e9 for r in runs), runs[0][1:]
        print(f"    {name}: median {statistics.median(ns):.3f} s ({ns[0]:.3f} to {ns[-1]:.3f}), "
              f"{instructions} instructions, {virtual} ns, {fired} events, their handlers' read {late / fired:.2f} instructions late in the mean, "
              f"{latest} at most, "
              f"{len(guest)} distinct guest results")


if __name__ == "__main__":
    main()
