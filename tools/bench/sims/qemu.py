"""QEMU's mps2-an505 with -icount, guest time the instructions executed, 1 ns each, and with semihosting: its stop
handler speaks the stop protocol (bench/firmware/targets/qemu-an505).
The bench board is the device that QEMU's tool module builds into QEMU (specs/architecture/bench-competitors.md, "The
hosts"), in the tree of this checkout's device (tools/tool/qemu.py, whose hash the key holds beside the device's). For
an ELF of the bench peripherals (build.BENCH_BOARD) the device's two properties set the rate of its bench clock
(specs/architecture/bench-board.md, "The guest's time"); without -icount it refuses the window."""
import build
import common
import core
import tool.qemu

NAME, TARGET = "qemu-icount", "qemu-an505"
CORES = 1  # the physical cores of its busy threads (core.measure): its vCPU thread "CPU 0/TCG", 99 % of a CPU;
#   on one CPU instead of two, embench-crc32 took 0.1 % longer in the median (2026-12-11,
#   specs/planned/vectors-and-speed/data/gates-2026-12-11/pin.txt)
ARGUMENTS = ["-icount", "shift=0,align=off,sleep=off"]  # the previous implementation's
rate = build.bench_rate  # of a benchmark: what its command sets, and its entry's key holds (reference.entry_key)


def files():
    """{path in the bundle: file here} beside the kept parts (bundle.PARTS_OF)."""
    return {}


def job(elf, at, index):
    """The run of ELF, which is AT in the bundle (core.measure's job)."""
    device = "bench-peripherals"
    if applied := rate(elf.stem):
        device += ",cycles={},instructions={}".format(*applied)
    return {"argv": [f"{core.BUNDLE}/bin/qemu-system-arm", "-M", "mps2-an505", "-nographic", "-monitor", "none",
                     "-serial", "null", "-semihosting-config", "enable=on,target=native", "-device", device,
                     "-kernel", at, *ARGUMENTS], "gdb": None, "ready": None,
            "files": {}, "env": {}, "again": None}


def key_parts():
    """What QEMU's numbers depend on beyond the measuring script and the ELF, none of it built: its version with the
    hash of the device and the model, the module with the build's flags, and the arguments of -icount."""
    return {"stamp": tool.qemu.stamp(tool.qemu.version()), "files": {"tool/qemu.py": common.sha256(tool.qemu.__file__)},
            "arguments": ARGUMENTS}
