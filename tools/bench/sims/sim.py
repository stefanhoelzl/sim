"""Our simulator, sim: its runner crates/sim-model-bench/examples/bench.rs, built in the release profile, runs every
benchmark on the bench machine (specs/planned/connections/one-bench.md)."""
import os

import common
import core

NAME, TARGET = "sim", "sim"
CORES = 1  # the physical cores of its busy threads (core.measure): the runner's one thread; on one CPU instead
#   of two, coremark took 0.5 % longer in the median, within its spread (2026-12-11,
#   specs/planned/vectors-and-speed/data/gates-2026-12-11/pin.txt)
PACKAGE, EXAMPLE = "sim-model-bench", "bench"
RUNNER = common.ROOT / "target/native/release/examples" / EXAMPLE


def build_runner():
    common.run(["cargo", "build", "--release", "-p", PACKAGE, "--example", EXAMPLE],
             env={**os.environ, "CARGO_TARGET_DIR": str(common.ROOT / "target/native")}, timeout=1800)


def files():
    """{path in the bundle: file here} beside the kept parts (bundle.PARTS_OF)."""
    return {}


def job(elf, at, index):
    """The run of ELF, which is AT in the bundle (core.measure's job)."""
    return {"argv": [f"{core.BUNDLE}/bin/bench", at], "gdb": None, "ready": None,
            "files": {}, "env": {}, "again": None}


def key_parts(runner):
    """What our numbers depend on beyond the measuring script and the ELF: RUNNER, the bundle's."""
    return {"files": {EXAMPLE: common.sha256(runner)}}
