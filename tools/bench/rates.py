"""The rates of the bench peripherals' time base (specs/architecture/bench-board.md, "The guest's time"): per ELF of
membench-registers, sigbench, and dmabench (build.BENCH_BOARD), sim's guest cycles of the window, those of them in which
its core executes no instruction (`idle`: asleep, or in an exception's entry or return), and its guest instructions, in
bench/rates.toml. On QEMU -icount and on Renode the bench clock advances by the cycles that aren't idle over the
instructions, per instruction (build.bench_rate, which their adapters read), so that a window holds sim's instructions;
asleep, it jumps there by itself. dmabench's ticks in the competitors' builds follow the rates too (build.reloads).

  uv run --no-project python -I tools/bench/rates.py [--write]

It builds the example `instructions` of sim-model-bench in the release profile, counts each of the ELFs of the gate's
build, and compares the committed table with the counts: exit 1 with the first ELF that differs; --write writes it. An
entry holds the hash of its ELF, as bench/numbers.toml does, by which the benchmark tests hold the table current
(crates/sim-model-bench/tests/benchmarks/rates.rs). They don't see a window that sleeps keep its cycles while `idle` and
the instructions move. So run it, without --write, after each change of the cost table, of an exception's cost, of the
instants at which a bench peripheral acts, or of when a sleeping core wakes, and with --write where it differs.
"""
import concurrent.futures, os, pathlib, re, sys, tomllib

sys.dont_write_bytecode = True
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import build  # noqa: E402
import common  # noqa: E402
from tool import mold  # noqa: E402
from tool.install import ToolError  # noqa: E402

COUNT_TIMEOUT = 1800  # seconds, of one ELF's count: about 10 M instructions /s
PARTS = ("elf", "cycles", "idle", "instructions")  # of an entry


def table():
    """{ELF's name: {"elf", "cycles", "idle", "instructions"}} of the file build.RATES, empty without
    it; BenchError for a malformed one."""
    try:
        return tomllib.loads(build.RATES.read_text())
    except FileNotFoundError:
        return {}
    except ValueError as e:  # no TOML, or no UTF-8
        raise common.BenchError(f"{build.RATES}: {e}; --write writes it") from None


def text(entries):
    """The file of ENTRIES."""
    lines = ["# The rates of the bench peripherals' time base (specs/architecture/bench-board.md), written by",
             "# tools/bench/rates.py --write: per ELF of the gate's build, the hash of its loaded segments, and between its",
             "# triggers sim's guest cycles, those of them without an instruction (asleep, or in an exception's entry or",
             "# return), and guest instructions. The benchmark tests hold it to the ELFs and the stored cycles."]
    for name, e in entries.items():
        lines += ["", f"[{name}]", f'elf = "{e["elf"]}"', *(f"{part} = {e[part]}" for part in PARTS[1:])]
    return "\n".join(lines) + "\n"


def build_example():
    """The example `instructions`, built."""
    target = common.ROOT / "target/native"
    common.run(["cargo", "build", "--release", "-p", "sim-model-bench", "--example", "instructions"],
               env={**os.environ, "CARGO_TARGET_DIR": str(target)}, timeout=1800)
    return target / "release/examples/instructions"


def count(example, elf):
    """(cycles, idle, instructions) of the window of the file ELF by EXAMPLE."""
    out = common.run([example, elf], timeout=COUNT_TIMEOUT)
    found = re.fullmatch(r"cycles ([1-9]\d*) idle (\d+) instructions ([1-9]\d*)\n", out)
    if not found:
        raise common.BenchError(f"{elf.stem}: no cycles, idle ones, and instructions counted: {out[:200]!r}")
    return tuple(map(int, found.groups()))


def count_all():
    """The table's entries, counted on the gate's build."""
    try:
        elfs = build.elf_dir()
    except (build.BuildError, OSError) as e:
        raise common.BenchError(f"bench build: {e}") from None
    example = build_example()

    def entry(name):
        elf = elfs / f"{name}.elf"
        return dict(zip(PARTS, (common.elf_hash(elf), *count(example, elf))))
    with concurrent.futures.ThreadPoolExecutor(os.cpu_count()) as pool:
        return dict(zip(build.BENCH_BOARD, pool.map(entry, build.BENCH_BOARD)))


def main(argv):
    if argv not in ([], ["--write"]):
        raise common.BenchError("usage: tools/bench/rates.py [--write]")
    held, path = None if argv else table(), build.RATES  # --write replaces any table, a malformed one too
    counted = count_all()
    for name, e in counted.items():
        print(f"{name:30} {e['cycles']:>12} cycles {e['idle']:>12} idle {e['instructions']:>12} "
              f"instructions {(e['cycles'] - e['idle']) / e['instructions']:.3f}")
    if argv:
        path.write_text(text(counted))
        print(f"wrote {path}")
    elif held != counted:
        name = next(n for n in [*counted, *held] if held.get(n) != counted.get(n))
        raise common.BenchError(f"{path}: {name} is {held.get(name)}, counted {counted.get(name)}; --write writes it")


if __name__ == "__main__":
    try:
        os.environ["PATH"] = os.pathsep.join([*mold.env(), *filter(None, [os.environ.get("PATH")])])
        main(sys.argv[1:])
    except (common.BenchError, ToolError, OSError) as e:
        sys.exit(f"bench rates: {e}")
