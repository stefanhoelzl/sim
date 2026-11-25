"""QEMU's mps2-an505 with semihosting: its stop handler speaks the stop protocol (bench/firmware/targets/qemu-an505)."""
import core

NAME, TARGET, THREAD = "qemu", "qemu-an505", "CPU 0/TCG"  # the vCPU thread, named with -name debug-threads=on
BINARY = core.BIN / "qemu-system-arm"


def command(elf, run_dir, index):
    return [BINARY, "-M", "mps2-an505", "-nographic", "-monitor", "none", "-serial", "null", "-name",
            "debug-threads=on", "-semihosting-config", "enable=on,target=native", "-kernel", elf], None, None


def key_parts():
    """What QEMU's numbers depend on beyond the core and the ELF: its binary and libraries, its version."""
    files = {"qemu-system-arm": BINARY.resolve(), **core.libraries(BINARY.resolve())}
    return {"files": {n: core.sha256(p) for n, p in sorted(files.items())},
            "version": core.run([BINARY, "--version"]).splitlines()[0]}
