"""Renode's portable release on the STM32L552 platform of bench/firmware/targets/renode-l552: GDB stops at
Trigger_Handler, reads the BKPT at the stacked return address, and speaks the stop protocol through the shell. Its GDB
server listens on every address, so Renode runs in a user and network namespace with only the loopback, GDB joins it.
The bench peripherals (specs/architecture/bench-board.md, "The competitors") are one peripheral over their
window of 32 slots of 4 KB at the fixed base, BenchPeripherals.cs, which Renode compiles at its start and which calls the C model in the
library of its tool module (tools/tool/bench_peripherals.py, in tools/tool/qemu.py's library_dir, keyed by the hash
of both C models, on the library path).
sigbench's bench blocks (specs/architecture/bench-board.md, "`sigbench`'s bench blocks") are the same peripheral from
0x4040_5000, their C model in the same library. Both are timed by the CPU's executed instructions at Renode's default
block size, each the ELF's rate in bench cycles, two parameters of the peripheral (specs/architecture/bench-board.md,
"The guest's time").
"""
import shutil

import build
import core
import tool.arm_gcc
import tool.bench_peripherals
import tool.qemu
import tool.renode

NAME, TARGET = "renode", "renode-l552"
CORES = 2  # the physical cores of its busy threads (core.run_adapter): bench.cpu[0] and MasterTimeSource, 88 and 72 %
#   of a CPU in coremark's window; on one core's two SMT threads instead of two cores, coremark took 41 % and
#   embench-crc32 58 % longer in the median (2026-12-11, specs/planned/vectors-and-speed/data/gates-2026-12-11/pin.txt)
REPL = core.ROOT / "bench/firmware/targets/renode-l552/stm32l552-bench.repl"
PERIPHERALS = core.ROOT / "tools/bench/peripherals"
PERIPHERAL = PERIPHERALS / "BenchPeripherals.cs"
MODEL = [PERIPHERALS / n for n in [*tool.qemu.MODEL, *tool.qemu.SIG_MODEL]]
# the window at the fixed base, as bench/firmware/membench/bench_regs.h names it, over sigbench's peripherals from
# 0x4040_5000 (bench/firmware/sigbench/sig_regs.h)
WINDOW = "benchPeripherals: Miscellaneous.BenchPeripherals @ sysbus <0x40400000, +0x20000>"
GDB_PORT_BASE = 47300  # the GDB port: this plus the run's index modulo 1000
rate = build.sigbench_rate  # of a benchmark: what its script sets, and its entry's key holds (reference.entry_key)
NETNS = ["unshare", "--user", "--map-root-user", "--net", "sh", "-c", 'ip link set lo up && exec "$@"', "sh"]
COMMANDS = """set pagination off
set confirm off
target remote 127.0.0.1:{port}
break *{handler:#x}
commands
silent
set $f = (unsigned int *)$sp
set $i = *(unsigned short *)$f[6]
set $c = ($i & 0xff00) == 0xbe00 && ($i & 0xff) <= 2 ? '0' + ($i & 0xff) : 'f'
if $c == '1' || $c == '2'
eval "shell printf %c >stop; head -c 1 go >/dev/null", $c
continue
end
end
continue
dump binary memory out.bin &bench_out[0] &bench_out[bench_out_len]
dump binary value r0.bin (unsigned int)$f[0]
eval "shell printf %c >stop; head -c 1 go >/dev/null", $c
monitor quit
"""


def gdb():
    """arm-none-eabi-gdb of the Arm GNU toolchain's tool module."""
    return tool.arm_gcc.path() / "bin/arm-none-eabi-gdb"


def command(elf, run_dir, index):
    port, files = GDB_PORT_BASE + index % 1000, run_dir.with_name(run_dir.name + ".renode")
    shutil.rmtree(files, ignore_errors=True)
    files.mkdir(parents=True)
    window = WINDOW
    if applied := rate(elf.stem):
        window += " {{ sigCycles: {}; sigInstructions: {} }}".format(*applied)
    (files / "run.resc").write_text(f'include @{PERIPHERAL}\nmach create "bench"\n'
                                    f"machine LoadPlatformDescription @{REPL}\n"
                                    f'machine LoadPlatformDescriptionFromString "{window}"\n'
                                    f"sysbus LoadELF @{elf}\nemulation SetGlobalAdvanceImmediately true\n"
                                    f"machine StartGdbServer {port}\n")
    (files / "cmds.gdb").write_text(COMMANDS.format(port=port, handler=core.symbol(elf, "Trigger_Handler") & ~1))
    debugger = [str(gdb()), "-nx", "-batch", "-x", str(files / "cmds.gdb"), str(elf)]
    library_dir = tool.bench_peripherals.path().parent
    return ([*NETNS, tool.renode.path(), "--disable-gui", "-P", "-1", "--plain", "-e", f"include @{files / 'run.resc'}"],
            (lambda pid: ["nsenter", "--target", str(pid), "--user", "--net", "--preserve-credentials", *debugger],
             "GDB server with all CPUs started"),
            {**core.os.environ, "HOME": str(files),
             "LD_LIBRARY_PATH": ":".join(filter(None, [str(library_dir), core.os.environ.get("LD_LIBRARY_PATH")]))})


def key_parts():
    """What Renode's numbers depend on beyond the core and the ELF: its tree and libraries, the platform, the bench
    peripherals' peripheral, both C models, their library, the module that names the library's directory, GDB."""
    binary = tool.renode.path()
    files = {"repl": REPL, "BenchPeripherals.cs": PERIPHERAL, **{p.name: p for p in MODEL},
             "libbench_peripherals.so": tool.bench_peripherals.path(), "tool/qemu.py": tool.qemu.__file__,
             **core.libraries(binary)}
    return {"files": {n: core.sha256(p) for n, p in sorted(files.items())},
            "tree": build.hash_tree(binary.parent), "gdb": core.run([gdb(), "--version"]).splitlines()[0]}
