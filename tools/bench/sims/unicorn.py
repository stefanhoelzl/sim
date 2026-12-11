"""Unicorn through its runner tools/bench/unicorn/run.c (its tool module builds it): a hook speaks the stop protocol."""
import core
import tool.bench_unicorn
import tool.unicorn

NAME, TARGET = "unicorn", "unicorn"
CORES = 1  # the physical cores of its busy threads (core.run_adapter): the runner's one thread, which starts no other


def command(elf, run_dir, index):
    return ([tool.bench_unicorn.path(), elf, hex(core.symbol(elf, "bench_out")), hex(core.symbol(elf, "bench_out_len"))],
            None, None)


def key_parts():
    """What Unicorn's numbers depend on beyond the core and the ELF: the runner, its libraries, Unicorn's version."""
    binary = tool.bench_unicorn.path()
    files = {"bench-unicorn/run": binary, **core.libraries(binary)}
    return {"files": {n: core.sha256(p) for n, p in sorted(files.items())},
            "version": (tool.unicorn.path() / "VERSION").read_text().strip()}
