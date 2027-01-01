"""QEMU's mps2-an505 with -icount, guest time the instructions executed, 1 ns each, and with semihosting: its stop
handler speaks the stop protocol (bench/firmware/targets/qemu-an505).
The bench board is the device that QEMU's tool module builds into QEMU
(specs/architecture/bench-competitors.md, "The hosts"), in the tree of this checkout's device
(tools/tool/qemu.py, whose hash the key holds beside the binary's). For an ELF of the bench peripherals (build.BENCH_BOARD) the device's two
properties set the rate of its bench clock (specs/architecture/bench-board.md, "The guest's time"); without -icount it
refuses the window."""
import build
import core
import tool.qemu

NAME, TARGET = "qemu-icount", "qemu-an505"
CORES = 1  # the physical cores of its busy threads (core.run_adapter): its vCPU thread "CPU 0/TCG", 99 % of a CPU;
#   on one CPU instead of two, embench-crc32 took 0.1 % longer in the median (2026-12-11,
#   specs/planned/vectors-and-speed/data/gates-2026-12-11/pin.txt)
ARGUMENTS = ["-icount", "shift=0,align=off,sleep=off"]  # the previous implementation's
rate = build.bench_rate  # of a benchmark: what its command sets, and its entry's key holds (reference.entry_key)


def command(elf, run_dir, index):
    device = "bench-peripherals"
    if applied := rate(elf.stem):
        device += ",cycles={},instructions={}".format(*applied)
    argv = [tool.qemu.path(), "-M", "mps2-an505", "-nographic", "-monitor", "none", "-serial", "null",
            "-semihosting-config", "enable=on,target=native", "-device", device, "-kernel", elf, *ARGUMENTS]
    return argv, None, None


def key_parts():
    """What QEMU's numbers depend on beyond the core and the ELF: its binary and libraries, the module that names its
    tree, its version, and the arguments of -icount."""
    binary = tool.qemu.path()
    files = {"qemu-system-arm": binary, "tool/qemu.py": tool.qemu.__file__, **core.libraries(binary)}
    return {"files": {n: core.sha256(p) for n, p in sorted(files.items())},
            "version": core.run([binary, "--version"]).splitlines()[0], "arguments": ARGUMENTS}
