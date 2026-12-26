#!/usr/bin/env python3
"""The probe of the bench board's hosts (specs/architecture/bench-competitors.md, "The probe"): whether QEMU with
-icount and Renode raise the board's interrupts at their instants, let it move the machine's memory, and wake a sleeping
core.

  uv run --no-project python -I tools/bench/dma_probe.py [qemu-icount|renode]

It builds bench/firmware/dmaprobe/ for each host, at the bench clock's rate 1 to 1 and at 7 cycles per 4 instructions,
into target/dma-probe/, and runs it RUNS times through the adapters. The lines must be expected.txt's, and the measured
numbers, the lines that begin with '#', the same in every run. Then it measures what a line held high costs: the wall
time of 200 M instructions with one up and with none, in turns. Run it after a change of a host file, of the board's C
model, or of the pin of QEMU or Renode; no gate check runs a competitor. Exit 1 where a line differs."""
import pathlib, statistics, struct, sys

HERE = pathlib.Path(__file__).resolve().parent
sys.dont_write_bytecode = True
sys.path.insert(0, str(HERE))
import build  # noqa: E402  (first: it puts tools/ on the path, for the package tool)
import common  # noqa: E402
import core  # noqa: E402
from sims import qemu, qemu_icount, renode  # noqa: E402

FW = build.FW / "dmaprobe"
OUT = build.ROOT / "target/dma-probe"
RUNS = 5
RUN_TIMEOUT = 120  # seconds, of a run: a core that never wakes
# The probes and their rates; the last one resets the machine first.
RATES = {"dmaprobe": (1, 1), "dmaprobe-rate": (7, 4), "dmaprobe-reset": (1, 1)}
HELD = {"dmaprobe-held": 1, "dmaprobe-not-held": 0}
# Per host: its adapter, the module whose `rate` its command asks, and what the firmware is built with (dmaprobe.c).
# Renode's bounds: the rest of a block, which ends at a page of 1 KB, for a line that rises in its start's own block;
# 22, the rest of the case's own block, where the interrupt pends before an unmasked sleep; and around a sleep an
# instruction or two, the guard's event.
HOSTS = {"qemu-icount": (qemu_icount, qemu, {"ACCESS": 1, "MEMORY_END": "0x38400000u", "LATE": 0, "LATE_SAME_BLOCK": 0,
                                             "LATE_SLEEP": 0, "LATE_PENDING": 0, "LATE_AROUND": 0}),
         "renode": (renode, renode, {"ACCESS": 0, "MEMORY_END": "0x20040000u", "LATE": 0, "LATE_SAME_BLOCK": 502,
                                     "LATE_SLEEP": 0, "LATE_PENDING": 22, "LATE_AROUND": 2})}
FIRST_LINE = 116  # the vector table's word of the interrupt 100


def link(host, name, defines):
    """The probe NAME for HOST in OUT/HOST/, its vectors checked."""
    target, elf = HOSTS[host][0].TARGET, OUT / host / f"{name}.elf"
    elf.parent.mkdir(parents=True, exist_ok=True)
    trigger = build.FW / "targets" / target / "trigger.c"
    build.link(elf, target, [build.FW / "common/startup.c", build.FW / "common/vectors_lines.c",
                             build.FW / "common/bench.c", trigger, FW / "dmaprobe.c", FW / "probe_blocks.S"],
               [], [build.FW / "common"], [f"-D{k}={v}" for k, v in {**HOSTS[host][2], **defines}.items()])
    first = core.symbol(elf, "vectors") + 4 * FIRST_LINE
    words = struct.unpack("<10I", loaded(elf, first, 40))
    if list(words) != [core.symbol(elf, f"Line{n}_Handler") | 1 for n in range(10)]:
        raise common.BenchError(f"{name}: the lines' vectors aren't at the word {FIRST_LINE}")


def loaded(elf, address, size):
    """SIZE bytes at ADDRESS of ELF's loaded segments."""
    data = elf.read_bytes()
    offset, (entry, count) = struct.unpack_from("<I", data, 28)[0], struct.unpack_from("<HH", data, 42)
    for k in range(count):
        kind, at, vaddr, _, filesz = struct.unpack_from("<5I", data, offset + k * entry)
        if kind == common.PT_LOAD and vaddr <= address and address + size <= vaddr + filesz:
            return data[at + address - vaddr:][:size]
    raise common.BenchError(f"{elf}: nothing at {address:#x}")


def expected(name):
    """The lines of the probe NAME in expected.txt, as membench's."""
    lines = [line.split(" ", 1) for line in (FW / "expected.txt").read_text().splitlines()
             if line and not line.startswith("#")]
    return [line for probe, line in lines if probe == name]


def verdict(benchmark, stops, run_dir, iterations):
    """core.measure's check of a run: common.verdict's stops and r0, and the lines without '#'."""
    output = (run_dir / "out.bin").read_text(errors="replace") if (run_dir / "out.bin").exists() else ""
    r0 = (run_dir / "r0.bin").read_bytes() if (run_dir / "r0.bin").exists() else b""
    lines = [line for line in output.splitlines() if not line.startswith("#")]
    if stops != ["1", "2", "0"] or r0 != (1).to_bytes(4, "little") or lines != expected(benchmark):
        raise common.RunFailed(f"{benchmark}: stops {''.join(stops) or 'none'}, r0 {r0.hex()}, its output:\n{output}")


def run(host, name, rate, index):
    """One run of the probe NAME on HOST at RATE: (its measured lines, the seconds between its triggers)."""
    adapter, rated, _ = HOSTS[host]
    kept, rated.rate = rated.rate, lambda _: rate
    try:
        r = core.run_adapter(adapter, name, OUT / "runs", index, elf_dir=OUT / host,
                             cpus={adapter.CORES: core.choose_cpus(adapter.CORES)})
    finally:
        rated.rate = kept
    output = (OUT / "runs" / adapter.NAME / name / "out.bin").read_text()
    return [line for line in output.splitlines() if line.startswith("#")], r["window_s"]


def probe(host):
    for name, (cycles, instructions) in RATES.items():
        link(host, name, {"CYCLES": cycles, "INSTRUCTIONS": instructions, "RESET": int(name == "dmaprobe-reset")})
        runs = [run(host, name, (cycles, instructions), k)[0] for k in range(RUNS)]
        if differ := [r for r in runs if r != runs[0]]:
            raise common.BenchError(f"{host} {name}: another run measured {differ[0]}, the first {runs[0]}")
        print(f"{host} {name}: {RUNS} of {RUNS} runs pass, {cycles} cycles per {instructions} instructions")
        print("\n".join(f"  {line}" for line in runs[0]), flush=True)
    times = {name: [] for name in HELD}
    for name, held in HELD.items():
        link(host, name, {"CYCLES": 1, "INSTRUCTIONS": 1, "HELD": held})
    for k in range(RUNS):
        for name in HELD:
            times[name].append(run(host, name, (1, 1), k)[1])
    up, down = (statistics.median(times[name]) for name in HELD)
    print(f"{host}: 200 M instructions with a line held high {up:.3f} s, with none {down:.3f} s, {up / down:.2f} times "
          f"(medians of {RUNS})", flush=True)


def main(arguments):
    if unknown := [a for a in arguments if a not in HOSTS]:
        raise common.BenchError(f"no host {unknown[0]!r}; one of {', '.join(HOSTS)}")
    core.verdict = verdict
    for host in arguments or HOSTS:
        core.RUN_TIMEOUT = RUN_TIMEOUT
        probe(host)


if __name__ == "__main__":
    try:
        main(sys.argv[1:])
    except (common.BenchError, build.BuildError, build.ToolError, OSError) as e:
        sys.exit(f"dma_probe: {e}")
