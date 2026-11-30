#!/usr/bin/env python3
"""`./x bench-reference`: the competitors' reference, bench/reference/reference.json (specs/planned/cortex-m-core/
bench-routine.md), and what `./x bench` shares with it (Context).

  tools/bench/reference.py [--all] [--others-max PERCENT] [--clock-drop PERCENT]

The reference holds an entry per competitor and benchmark: its key and REFERENCE_ROUNDS runs. An entry's key: the
machine (core.machine_key), the core's sha256 (core.py and x's functions that start the runs), perf's version, the
adapter's sha256 (sims/<simulator>.py) and what it names (binary, libraries, harness inputs), and the benchmark's
ELF. The command measures only the entries that are missing or whose key changed (--all: every one), after a new
calibration of the idle clock, which the file keeps with the machine's key; the other entries stay. Measured on a
quiet machine (core.rounds): a run that fails a check is repeated after a cool-down, and nothing is written unless
every run passed. A failure is one line on stderr and exit 1.
"""
import argparse, datetime, json, pathlib, signal, sys

sys.dont_write_bytecode = True
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import build  # noqa: E402
import core  # noqa: E402
from core import BenchError  # noqa: E402
from sims import qemu, renode, sim, unicorn  # noqa: E402

COMPETITORS = {a.NAME: a for a in (qemu, renode, unicorn)}
BENCHMARKS = ["coremark", *build.EMBENCH_KERNELS]
PATH = core.ROOT / "bench/reference/reference.json"
OUT = core.ROOT / "target/bench"


def entry_key(machine, core_part, perf_version, adapter, parts, elf):
    """An entry's key: MACHINE, CORE_PART, PERF_VERSION, the sha256 of ADAPTER (its file) and its PARTS, and ELF's."""
    return {"machine": machine, "core": core_part, "perf": perf_version, "adapter": core.sha256(adapter.__file__),
            "simulator": parts, "elf": core.sha256(elf)}


def load(path=PATH):
    return json.loads(path.read_text()) if path.exists() else {"calibration": None, "entries": []}


def stale(ref, keys, every=False):
    """The entries [(simulator, benchmark)] of KEYS {entry: key} that REF lacks or holds under another key."""
    held = {(e["simulator"], e["benchmark"]): e["key"] for e in ref["entries"]}
    return [e for e, key in keys.items() if every or held.get(e) != key]


def write(ref, keys, runs, calibration, path=PATH):
    """REF with the entries of RUNS {entry: [run]} (their KEYS, today's date) and the new CALIBRATION, written to PATH;
    BenchError, nothing written, unless every measured entry holds REFERENCE_ROUNDS runs."""
    if not calibration or any(len(r) != core.REFERENCE_ROUNDS for r in runs.values()):
        raise BenchError("the reference set is incomplete; nothing written")
    date = datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
    entries = [e for e in ref["entries"] if (e["simulator"], e["benchmark"]) not in runs]
    entries += [{"simulator": s, "benchmark": b, "date": date, "key": keys[s, b], "runs": r} for (s, b), r in runs.items()]
    path.parent.mkdir(parents=True, exist_ok=True)
    path.with_suffix(".part").write_text(json.dumps({"calibration": {**calibration, "date": date}, "entries": sorted(
        entries, key=lambda e: (e["benchmark"], e["simulator"]))}, indent=1, sort_keys=True) + "\n")
    path.with_suffix(".part").replace(path)


class Context:
    """perf, the CPUs, the ELFs, sim's runner, and every competitor entry's key; run_one and clock_run."""

    def __init__(self, benchmarks):
        for a in COMPETITORS.values():
            if not a.BINARY.exists():
                raise BenchError(f"no {a.BINARY}; ./x tools installs it")
        self.perf, self.perf_version = core.find_perf()
        self.cpus = core.choose_cpus()
        try:
            self.elfs = {a.TARGET: build.elf_dir(a.TARGET) for a in (sim, *COMPETITORS.values())}
        except (build.BuildError, OSError) as e:
            raise BenchError(f"bench build: {e}") from None
        sim.build_runner()
        self.machine = core.machine_key(self.cpus)
        core_part = core.core_key()
        parts = {s: a.key_parts() for s, a in COMPETITORS.items()}
        self.keys = {(s, b): entry_key(self.machine, core_part, self.perf_version, a, parts[s],
                                       self.elfs[a.TARGET] / f"{b}.elf")
                     for b in benchmarks for s, a in COMPETITORS.items()}
        self.index = iter(range(1, 1 << 30))

    def run_one(self, label, simulator, benchmark, checks):
        a = COMPETITORS.get(simulator, sim)
        r = core.run_adapter(a, benchmark, OUT / label, next(self.index), perf=self.perf, cpus=self.cpus,
                             elf_dir=self.elfs[a.TARGET], checks=checks)
        return r

    def clock_run(self):
        """The bench build's CoreMark, as ./x bench runs it. clock_hz counts the kernel's time but not its cycles, and
        sim's compiling spends 6 to 7 ms in mprotect: 2 % of this window, but most of the gate build's."""
        return self.run_one("calibration", "sim", "coremark", None)


def without_stdout(r):
    return {k: v for k, v in r.items() if k != "stdout"}


def main(argv):
    ap = argparse.ArgumentParser(prog="bench-reference")
    ap.add_argument("--all", action="store_true", help="measure every entry, not only the missing or changed ones")
    ap.add_argument("--others-max", type=float, default=core.OTHERS_MAX, help="%% of one CPU")
    ap.add_argument("--clock-drop", type=float, default=core.CLOCK_DROP, help="%%")
    a = ap.parse_args(argv)
    ctx, ref = Context(BENCHMARKS), load()
    if not (todo := stale(ref, ctx.keys, a.all)):
        print(f"every entry of {PATH.relative_to(core.ROOT)} is current")
        return
    print(f"{len(todo)} of {len(ctx.keys)} entries to measure", flush=True)
    runs, calibration = core.rounds(lambda *args: without_stdout(ctx.run_one(*args)), ctx.clock_run, ctx.cpus,
                                    a.others_max, a.clock_drop, todo)
    write(ref, ctx.keys, runs, {**calibration, "machine": ctx.machine})
    print(f"wrote {PATH.relative_to(core.ROOT)}; commit it")


def entry(main_function, name):
    """MAIN_FUNCTION(argv) as the command NAME: a failure or a signal is one line and exit 1; a signal raises in this
    thread, so the run in progress kills its processes first, and later ones are ignored."""
    def on_signal(signum, _frame):
        for sig in core.CLEANUP_SIGNALS:
            signal.signal(sig, signal.SIG_IGN)
        raise BenchError(f"stopped by signal {signum}")
    for sig in core.CLEANUP_SIGNALS:
        signal.signal(sig, on_signal)
    try:
        main_function(sys.argv[1:])
    except BenchError as e:
        sys.exit(f"{name}: {e}")
    except OSError as e:
        sys.exit(f"{name}: {e.filename or ''}: {e.strerror or e}")


if __name__ == "__main__":
    entry(main, "bench-reference")
