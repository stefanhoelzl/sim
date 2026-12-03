"""QEMU's mps2-an505 with semihosting: its stop handler speaks the stop protocol (bench/firmware/targets/qemu-an505).
The bench peripherals are the device that `./x tools` adds to QEMU
(specs/planned/memory-access/bench-peripherals-competitors.md), in the tree of this checkout's device
(peripherals/qemu_tree.py, whose hash the key holds beside the binary's)."""
import core
from peripherals import qemu_tree

NAME, TARGET = "qemu", "qemu-an505"
BINARY = qemu_tree.tree() / qemu_tree.PROGRAM


def command(elf, run_dir, index):
    argv = [BINARY, "-M", "mps2-an505", "-nographic", "-monitor", "none", "-serial", "null",
            "-semihosting-config", "enable=on,target=native", "-device", "bench-peripherals", "-kernel", elf]
    return argv, None, None


def key_parts():
    """What QEMU's numbers depend on beyond the core and the ELF: its binary and libraries, the module that names its
    tree, its version."""
    files = {"qemu-system-arm": BINARY, "qemu_tree.py": qemu_tree.__file__, **core.libraries(BINARY)}
    return {"files": {n: core.sha256(p) for n, p in sorted(files.items())},
            "version": core.run([BINARY, "--version"]).splitlines()[0]}
