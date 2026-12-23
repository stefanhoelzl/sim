"""QEMU with -icount: its adapter (qemu.py) with ARGUMENTS added. Guest time is the instructions executed, 1 ns each."""
import core
from sims import qemu

NAME, TARGET, CORES = "qemu-icount", qemu.TARGET, qemu.CORES
rate = qemu.rate
ARGUMENTS = ["-icount", "shift=0,align=off,sleep=off"]  # the previous implementation's


def command(elf, run_dir, index):
    argv, gdb, env = qemu.command(elf, run_dir, index)
    return [*argv, *ARGUMENTS], gdb, env


def key_parts():
    """Plain QEMU's, the hash of its adapter (the key's "adapter" is this file's), and the arguments added."""
    return {**qemu.key_parts(), "qemu.py": core.sha256(qemu.__file__), "arguments": ARGUMENTS}
