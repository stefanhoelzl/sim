"""Our simulator, sim: its runner crates/sim-model-bench/examples/bench.rs, built in the release profile, runs every
benchmark on the bench machine (specs/planned/connections/one-bench.md)."""
import core

NAME, TARGET = "sim", "sim"
CORES = 1  # the physical cores of its busy threads (core.run_adapter): the runner's one thread; on one CPU instead
#   of two, coremark took 0.5 % longer in the median, within its spread (2026-12-11,
#   specs/planned/vectors-and-speed/data/gates-2026-12-11/pin.txt)
PACKAGE, EXAMPLE = "sim-model-bench", "bench"
RUNNER = core.ROOT / "target/native/release/examples" / EXAMPLE


def build_runner():
    core.run(["cargo", "build", "--release", "-p", PACKAGE, "--example", EXAMPLE],
             env={**core.os.environ, "CARGO_TARGET_DIR": str(core.ROOT / "target/native")}, timeout=1800)


def command(elf, run_dir, index):
    return [RUNNER, elf], None, None


def key_parts():
    """What our numbers depend on beyond the core and the ELF: the runner and its libraries."""
    files = {EXAMPLE: RUNNER, **core.libraries(RUNNER)}
    return {"files": {n: core.sha256(p) for n, p in sorted(files.items())}}
