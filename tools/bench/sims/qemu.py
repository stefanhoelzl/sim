"""QEMU's mps2-an505 with semihosting: its stop handler speaks the stop protocol (bench/firmware/targets/qemu-an505).
The bench peripherals are the device that QEMU's tool module builds into QEMU
(specs/planned/memory-access/bench-peripherals-competitors.md), in the tree of this checkout's device
(tools/tool/qemu.py, whose hash the key holds beside the binary's)."""
import core
import tool.qemu

NAME, TARGET = "qemu", "qemu-an505"
CORES = 1  # the cores it keeps busy (core.CLOCK_SHARES): its vCPU thread "CPU 0/TCG", the main loop idles
#   (2026-12-11, embench-crc32: 128 of 129 ticks of the window on the vCPU thread; its other CPU idle but for others)


def command(elf, run_dir, index):
    argv = [tool.qemu.path(), "-M", "mps2-an505", "-nographic", "-monitor", "none", "-serial", "null",
            "-semihosting-config", "enable=on,target=native", "-device", "bench-peripherals", "-kernel", elf]
    return argv, None, None


def key_parts():
    """What QEMU's numbers depend on beyond the core and the ELF: its binary and libraries, the module that names its
    tree, its version."""
    binary = tool.qemu.path()
    files = {"qemu-system-arm": binary, "tool/qemu.py": tool.qemu.__file__, **core.libraries(binary)}
    return {"files": {n: core.sha256(p) for n, p in sorted(files.items())},
            "version": core.run([binary, "--version"]).splitlines()[0]}
