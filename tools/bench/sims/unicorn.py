"""Unicorn through its runner tools/bench/unicorn/run.c (`./x tools` builds it): a hook speaks the stop protocol."""
import core

NAME, TARGET, THREAD = "unicorn", "unicorn", "run"  # the runner's main thread
BINARY = core.BIN.parent / "native/bench-unicorn/run"


def command(elf, run_dir, index):
    return [BINARY, elf, hex(core.symbol(elf, "bench_out")), hex(core.symbol(elf, "bench_out_len"))], None, None


def key_parts():
    """What Unicorn's numbers depend on beyond the core and the ELF: the runner, its libraries, Unicorn's version."""
    files = {"bench-unicorn/run": BINARY, **core.libraries(BINARY)}
    return {"files": {n: core.sha256(p) for n, p in sorted(files.items())},
            "version": (core.BIN.parent / "native/unicorn/VERSION").read_text().strip()}
