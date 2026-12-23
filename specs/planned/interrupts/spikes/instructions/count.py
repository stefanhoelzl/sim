"""The instructions of a benchmark's window, per simulator, on the ELFs of the competitor build.

  uv run --no-project python -I specs/planned/interrupts/spikes/instructions/count.py SIM[,SIM...] BENCHMARK...

SIM is sim, qemu-icount, or renode. sim: the example `instructions` of sim-model-bench, built first. QEMU -icount and
Renode run through their adapters (tools/bench/sims/) with common.verdict's check: r0 1 and the expected lines. QEMU
counts with the plugin marks.c, compiled first; Renode with a hook that reads ExecutedInstructions. Both write the count
at BKPT #1, at the instruction after it, and at BKPT #2. The window is the count from the instruction after BKPT #1 to
BKPT #2; the handler's column is what lies between the first two marks: the BKPT and the trigger handler. Everything it
writes goes to target/scratch/instructions/; exit 1 when a run failed."""
import os, pathlib, re, subprocess, sys, types

ROOT = pathlib.Path(__file__).resolve().parents[5]
sys.dont_write_bytecode = True
sys.path[:0] = [str(ROOT / "tools/bench"), str(ROOT / "tools")]
import build  # noqa: E402
import common  # noqa: E402
import core  # noqa: E402
import rates  # noqa: E402
from sims import qemu_icount, renode  # noqa: E402
import tool.qemu  # noqa: E402
from tool import mold  # noqa: E402

OUT = ROOT / "target/scratch/instructions"
PLUGIN = OUT / "libmarks.so"
core.RUN_TIMEOUT = 900  # the plugin and the hooks slow a run


def build_plugin():
    include = tool.qemu.path().parents[1] / "include"
    glib = subprocess.run(["pkg-config", "--cflags", "--libs", "glib-2.0"], capture_output=True, text=True, check=True,
                          timeout=60).stdout.split()
    common.run(["cc", "-O2", "-shared", "-fPIC", "-Wall", "-Wextra", f"-I{include}",
                pathlib.Path(__file__).with_name("marks.c"), "-o", PLUGIN, *glib])


def marks(elf):
    """The addresses of BKPT #1, of the instruction after it, and of BKPT #2, each the only one in ELF."""
    listing = common.run([core.arm_gcc.path() / "bin/arm-none-eabi-objdump", "-d", "--no-show-raw-insn", elf])
    at = [re.findall(rf"^\s*([0-9a-f]+):\s+bkpt\s+0x000{k}", listing, re.M) for k in (1, 2)]
    if [len(a) for a in at] != [1, 1]:
        raise common.BenchError(f"{elf}: not one BKPT #1 and one BKPT #2")
    start, stop = (int(a[0], 16) for a in at)
    return start, start + 2, stop


def counted(adapter, benchmark):
    """(the window's instructions, the trigger handler's) of BENCHMARK on ADAPTER."""
    elf_dir = build.elf_dir(adapter.TARGET)
    at = marks(elf_dir / f"{benchmark}.elf")
    log = OUT / f"{adapter.NAME}-{benchmark}.txt"
    log.unlink(missing_ok=True)

    def command(elf, run_dir, index):
        argv, gdb, env = adapter.command(elf, run_dir, index)
        if adapter is qemu_icount:
            plugin = ",".join([str(PLUGIN), f"out={log}", *(f"mark={a:x}" for a in at)])
            return [*argv, "-plugin", plugin], gdb, env
        script = run_dir.with_name(run_dir.name + ".renode") / "run.resc"
        hooks = "".join(f"sysbus.cpu AddHook {a:#x} \"f=open('{log}','a');"
                        f"f.write('{a:x} %d;' % self.ExecutedInstructions);f.close()\"\n" for a in at)
        script.write_text(script.read_text().replace("machine StartGdbServer", hooks + "machine StartGdbServer"))
        return argv, gdb, env
    counting = types.SimpleNamespace(NAME=adapter.NAME, TARGET=adapter.TARGET, CORES=adapter.CORES, command=command)
    core.run_adapter(counting, benchmark, OUT / "runs", os.getpid() % 900,
                     cpus={adapter.CORES: core.choose_cpus(adapter.CORES)}, elf_dir=elf_dir)
    first = {}
    for line in log.read_text().replace(";", "\n").splitlines():
        address, count = line.split()
        first.setdefault(int(address, 16), int(count))
    start, after, stop = (first[a] for a in at)
    return stop - after, after - start


def main(simulators, benchmarks):
    OUT.mkdir(parents=True, exist_ok=True)
    os.environ["PATH"] = os.pathsep.join([*mold.env(), os.environ["PATH"]])  # the linker, as rates.py's main sets it
    if qemu_icount.NAME in simulators:
        build_plugin()
    example = rates.build_example() if "sim" in simulators else None
    failed = False
    for benchmark in benchmarks:
        for name in simulators:
            try:
                if name == "sim":
                    cycles, window = rates.count(example, build.elf_dir("sim") / f"{benchmark}.elf")
                    note = f"cycles {cycles}"
                else:
                    window, handler = counted({a.NAME: a for a in (qemu_icount, renode)}[name], benchmark)
                    note = f"handler {handler}, pass"
            except common.BenchError as e:
                failed = True
                print(f"{benchmark:20} {name:12} FAIL {e}", flush=True)
                continue
            print(f"{benchmark:20} {name:12} {window:>14} {note}", flush=True)
    sys.exit(failed)


if __name__ == "__main__":
    main(sys.argv[1].split(","), sys.argv[2:])
