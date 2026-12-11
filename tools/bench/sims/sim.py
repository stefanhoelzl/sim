"""Our simulator, sim: a runner per machine, built in the release profile: crates/sim-model-bench/examples/bench.rs on
the CPU-only machine, crates/sim-model-bench/examples/bench-machine.rs on the bench machine; build.machine picks one
per benchmark (specs/planned/memory-access/bench-peripherals.md, "The runners")."""
import build
import core

NAME, TARGET = "sim", "cpu-only"
CORES = 1  # the physical cores of its busy threads (core.run_adapter): the runner's one thread; on one CPU instead
#   of two, coremark took 0.5 % longer in the median, within its spread (2026-12-11,
#   specs/planned/vectors-and-speed/data/gates-2026-12-11/pin.txt)
EXAMPLES = core.ROOT / "target/native/release/examples"
# {machine: (package, example, features)}
RUNNERS = {"cpu-only": ("sim-model-bench", "bench", []), "bench": ("sim-model-bench", "bench-machine", [])}


def build_runner():
    for package, example, features in RUNNERS.values():
        core.run(["cargo", "build", "--release", "-p", package, "--example", example,
                  *(["--features", ",".join(features)] if features else [])],
                 env={**core.os.environ, "CARGO_TARGET_DIR": str(core.ROOT / "target/native")}, timeout=1800)


def command(elf, run_dir, index):
    return [EXAMPLES / RUNNERS[build.machine(elf.stem)][1], elf], None, None


def key_parts():
    """What our numbers depend on beyond the core and the ELF: the runners and their libraries."""
    files = {}
    for _, example, _ in RUNNERS.values():
        files |= {example: EXAMPLES / example, **core.libraries(EXAMPLES / example)}
    return {"files": {n: core.sha256(p) for n, p in sorted(files.items())}}
