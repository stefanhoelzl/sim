"""Our simulator, sim: its runner crates/sim-model-cortex-m/examples/bench.rs, built in the release profile."""
import core

NAME, TARGET, THREAD = "sim", "cpu-only", "bench"  # the runner's main thread
RUNNER = core.ROOT / "target/native/release/examples/bench"


def build_runner():
    core.run(["cargo", "build", "--release", "-p", "sim-model-cortex-m", "--example", "bench", "--features", "testing"],
             env={**core.os.environ, "CARGO_TARGET_DIR": str(core.ROOT / "target/native")}, timeout=1800)


def command(elf, run_dir, index):
    return [RUNNER, elf], None, None
