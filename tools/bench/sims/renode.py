"""Renode's portable release on the STM32L552 platform of bench/firmware/targets/renode-l552: GDB stops at
Trigger_Handler, reads the BKPT at the stacked return address, and speaks the stop protocol through the shell. Its GDB
server and its monitor listen on every address of the cloud machine's container, which publishes no port. One process
serves every benchmark, so that .NET's compiled code stays warm.
The bench board (specs/architecture/bench-competitors.md, "The hosts") is one peripheral over the bench window,
BenchPeripherals.cs, which Renode compiles at its start and which calls the C model in the library of its tool module
(tools/tool/bench_peripherals.py, in tools/tool/qemu.py's library_dir, keyed by the model's hash, on the library path). It
is timed by the CPU's executed instructions and the time it slept, at Renode's default block size, each the ELF's rate
in bench cycles, two parameters of the peripheral (specs/architecture/bench-board.md, "The guest's time").
"""
import pathlib

import build
import common
import core
import tool.arm_gcc
import tool.bench_peripherals
import tool.qemu
import tool.renode
from tool import fetch

NAME, TARGET = "renode", "renode-l552"
CORES = 2  # the physical cores of its busy threads (core.measure): bench.cpu[0] and MasterTimeSource, 88 and 72 %
#   of a CPU in coremark's window; on one core's two SMT threads instead of two cores, coremark took 41 % and
#   embench-crc32 58 % longer in the median (2026-12-11, specs/planned/vectors-and-speed/data/gates-2026-12-11/pin.txt)
REPL = common.ROOT / "bench/firmware/targets/renode-l552/stm32l552-bench.repl"
PERIPHERAL = common.ROOT / "tools/bench/peripherals/BenchPeripherals.cs"
# the bench window at the fixed base, as bench/firmware/common/bench_regs.h names it
WINDOW = "benchPeripherals: Miscellaneous.BenchPeripherals @ sysbus <0x40400000, +0x20000>"
# and its ten interrupt lines, on every machine the interrupts 100 to 109, which no device of the L552 drives
LINES = "benchPeripherals: { [0-9] -> nvic@[100-109] }"
# the GDB and the monitor port: these plus the index modulo 1000, below Linux's range for outgoing connections (32768 to
# 60999), one of which can hold a port there, also in TIME_WAIT; Renode's start hangs without a word where its port is held
GDB_PORT_BASE, MONITOR_PORT_BASE = 21000, 22000
rate = build.bench_rate  # of a benchmark: what its script sets, and its entry's key holds (reference.entry_key)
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
"""


def files():
    """{path in the bundle: file or directory here}, beside the kept parts (bundle.PARTS_OF), each program
    installed first where it is missing."""
    return {"renode": tool.renode.path().parent, "bin/arm-none-eabi-gdb": tool.arm_gcc.path() / "bin/arm-none-eabi-gdb",
            f"renode-bench/{PERIPHERAL.name}": PERIPHERAL, f"renode-bench/{REPL.name}": REPL}


def job(elf, at, index):
    """The run of ELF, which is AT in the bundle, with the ports of INDEX (core.measure's job). In a process that ran
    before, `Clear` removes the last machine; the process still has BenchPeripherals.cs."""
    port, monitor = GDB_PORT_BASE + index % 1000, MONITOR_PORT_BASE + index % 1000
    inputs, window = f"{core.BUNDLE}/renode-bench", WINDOW
    if applied := rate(elf.stem):
        window += " {{ cycles: {}; instructions: {} }}".format(*applied)
    script = ('mach create "bench"\n'
              f"machine LoadPlatformDescription @{inputs}/{REPL.name}\n"
              f'machine LoadPlatformDescriptionFromString "{window}"\n'
              f'machine LoadPlatformDescriptionFromString "{LINES}"\n'
              f"sysbus LoadELF @{at}\nemulation SetGlobalAdvanceImmediately true\nmachine StartGdbServer {port}\n")
    return {"argv": [f"{core.BUNDLE}/renode/renode", "--disable-gui", "-P", str(monitor), "--plain", "-e",
                     f"include @{core.RUN}/run.resc"],
            "gdb": [f"{core.BUNDLE}/bin/arm-none-eabi-gdb", "-nx", "-batch", "-x", f"{core.RUN}/cmds.gdb", at],
            "ready": "GDB server with all CPUs started",
            "files": {"run.resc": f"include @{inputs}/{PERIPHERAL.name}\n{script}", "again.resc": f"Clear\n{script}",
                      "cmds.gdb": COMMANDS.format(port=port, handler=common.symbol(elf, "Trigger_Handler") & ~1)},
            "env": {"HOME": core.RUN, "LD_LIBRARY_PATH": f"{core.BUNDLE}/lib"},
            "again": {"port": monitor, "command": f"include @{core.RUN}/again.resc"}}


def key_parts():
    """What Renode's numbers depend on beyond the measuring script and the ELF, none of it installed or
    built: the pinned release and GDB, the platform, the bench board's peripheral, its C model, and the module
    with their library's flags."""
    release, files = fetch.pin(tool.renode.NAME), {"repl": REPL, PERIPHERAL.name: PERIPHERAL,
                                                   "tool/bench_peripherals.py": tool.bench_peripherals.__file__}
    return {"version": release["version"], "sha256": release["sha256"], "model": tool.qemu.library_stamp(),
            "gdb": fetch.pin(tool.arm_gcc.NAME)["version"],
            "files": {n: common.sha256(p) for n, p in files.items()}}
