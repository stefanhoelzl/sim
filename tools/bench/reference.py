#!/usr/bin/env python3
"""`./x bench-reference`: our simulator, sim, against QEMU, QEMU with -icount, Renode, and Unicorn in wall time,
on a quiet machine (specs/planned/vectors-and-speed/bench-tools.md). The measurement is core.py's.

  tools/bench/reference.py [--force] [--simulator S,...] [--benchmark B,...]

bench/reference/reference.json holds an entry per simulator and benchmark: its key, its date, its runs, and sim's guest
cycles and basis. A key has the machine (core.machine_key), core.py's sha256, the adapter's and what it names (binary,
libraries, harness inputs), the hash of the ELF's loaded segments, and the number of runs. sim's basis is its
benchmark's slice of the tree's numbers of `./x bench` (bench.tree_numbers) when it was measured: the tools, the
weights, the ELF's hash, and the estimate. The command runs the entries that are missing or whose key changed (--force:
every one), of the named simulators and benchmarks; nothing is written unless every run of it passed. A sim entry
whose key differs only in `simulator`, with a basis comparable with the tree's numbers (measured once, before the
runs, where a selected sim entry is stale or forced), is predicted, not run, unless forced: its time is the basis's
best of runs 1, 3, and 5 times the tree's estimate over the stored one, marked "~". Each simulator runs alone, one after
another, RUNS[simulator] times, interleaved, benchmark by benchmark. Nothing else should run meanwhile; no check refuses
a run for load, which is recorded.

The ratio of a simulator is its best time over ours, our runs 1, 3, and 5. Our runs 2, 4, and 6 check it: where their
best differs from the first by more than AA_LIMIT, the ratios show a "?". A failure is one line on stderr and exit 1.
"""
import argparse, datetime, json, pathlib, re, signal, sys

sys.dont_write_bytecode = True
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import bench  # noqa: E402
import build  # noqa: E402
import common  # noqa: E402
import core  # noqa: E402
from common import BENCHMARKS, BenchError, RunFailed  # noqa: E402
from sims import qemu, qemu_icount, renode, sim, unicorn  # noqa: E402

SIMULATORS = {a.NAME: a for a in (sim, qemu, qemu_icount, renode, unicorn)}
COMPETITORS = [s for s in SIMULATORS if s != sim.NAME]
ROUNDS = 3  # a competitor's runs
RUNS = {s: 2 * ROUNDS if s == sim.NAME else ROUNDS for s in SIMULATORS}  # ours: the ratio's and the check's
AA_LIMIT = 0.08  # of our two sets of runs
CLOCK_HZ = 160_000_000  # a window's guest time is sim's cycles at 160 MHz
PATH = core.ROOT / "bench/reference/reference.json"
OUT = core.ROOT / "target/bench/reference"
PRECISION = ("Precision: about 5 to 10 %, on a quiet machine. 3 runs against 3 of one session moved a ratio by 2.0 % in "
             "the mean, 3.8 % in nine of ten cases, 28.9 % at worst; a cached rival against a new time of ours by 4.0 % in "
             "the mean, 9.0 % at worst. A \"?\" marks a benchmark whose own two sets of runs differ by more than "
             f"{AA_LIMIT:.0%}.")


def entry_key(machine, adapter, parts, elf, runs, module=core.__file__):
    """An entry's key: MACHINE, the sha256 of the measuring MODULE, of ADAPTER (its file), its PARTS, the hash of ELF's
    loaded segments, and the number of RUNS."""
    return {"machine": machine, "measuring": common.sha256(module), "adapter": common.sha256(adapter.__file__),
            "simulator": parts, "elf": common.elf_hash(elf), "runs": runs}


def load(path=PATH):
    """{(simulator, benchmark): entry} of the file PATH, empty when there is none."""
    entries = json.loads(path.read_text()) if path.exists() else []
    return {(e["simulator"], e["benchmark"]): e for e in entries}


def stale(held, keys):
    """{entry: why it must run} of KEYS {entry: key}: "missing", or the parts of its key that differ from HELD's."""
    why = {}
    for e, key in keys.items():
        if e not in held:
            why[e] = "missing"
        elif differ := [p for p in key if held[e]["key"].get(p) != key[p]]:
            why[e] = ", ".join(f"machine ({', '.join(m for m, v in key[p].items() if held[e]['key'][p].get(m) != v)})"
                               if p == "machine" and p in held[e]["key"] else p for p in differ)
    return why


def to_run(why, keys, every, simulators, benchmarks):
    """The entries of KEYS to run: the stale ones of WHY (EVERY: all) of SIMULATORS and BENCHMARKS."""
    return [(s, b) for s, b in keys if (every or (s, b) in why) and s in simulators and b in benchmarks]


def basis(numbers, benchmark):
    """BENCHMARK's slice of the tree's NUMBERS (bench.tree_numbers), which a measured sim entry stores: the tools, the
    weights, the ELF's hash, and the estimate."""
    return {"tools": numbers["tools"], "weights": numbers["weights"], "elfs": {benchmark: numbers["elfs"][benchmark]},
            "estimate": numbers["benchmarks"][benchmark]["estimate"]}


def predictions(held, why, entries, numbers):
    """{benchmark: (time, change of the estimate)} of sim's ENTRIES that are predicted, not run: stale (WHY) only in
    `simulator`, with a stored basis comparable with the tree's NUMBERS. The time is the basis's best of runs 1, 3, and
    5 times the tree's estimate over the stored one."""
    predicted = {}
    for s, b in entries:
        if s == sim.NAME and why.get((s, b)) == "simulator" and (stored := held[s, b].get("basis")):
            if not bench.differs(stored, tree := basis(numbers, b)):
                factor = tree["estimate"] / stored["estimate"]
                predicted[b] = aa(held[s, b]["runs"])[0] * factor, factor - 1
    return predicted


def schedule(entries):
    """The runs [(simulator, benchmark)] of ENTRIES in order: benchmark by benchmark, round by round, the competitors'
    order rotating and ours before the first and before the second of them."""
    order = []
    for b in dict.fromkeys(b for _, b in entries):
        rivals = [s for s, eb in entries if eb == b and s != sim.NAME]
        ours = [sim.NAME] if (sim.NAME, b) in entries else []
        for k in range(ROUNDS):
            turn = rivals[k % len(rivals):] + rivals[:k % len(rivals)] if rivals else []
            order += [(s, b) for s in [*ours, *turn[:1], *ours, *turn[1:]]]
    return order


def measured(entries, run_one):
    """{entry: {"runs", and sim's "cycles"}} of ENTRIES by RUN_ONE(simulator, benchmark); a run that fails raises."""
    results = {e: {"runs": []} for e in entries}
    for s, b in schedule(entries):
        r = run_one(s, b)
        if s == sim.NAME:
            found = re.search(r"^cycles ([1-9]\d*)$", r["stdout"], re.M)
            cycles = int(found[1]) if found else None
            if cycles is None or results[s, b].setdefault("cycles", cycles) != cycles:
                raise RunFailed(f"{b}: sim's guest cycles are {cycles}, not {results[s, b].get('cycles')}")
        results[s, b]["runs"].append({k: v for k, v in r.items() if k != "stdout"})
    return results


def write(held, keys, results, path=PATH):
    """HELD with the entries of RESULTS {entry: {"runs", ...}}, written to PATH; BenchError, nothing written, unless each
    has all its runs. Returns the entries."""
    if any(len(r["runs"]) != RUNS[s] for (s, _), r in results.items()):
        raise BenchError("a partial set of runs; nothing written")
    date = datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
    entries = {**held, **{(s, b): {"simulator": s, "benchmark": b, "date": date, "key": keys[s, b], **r}
                          for (s, b), r in results.items()}}
    path.parent.mkdir(parents=True, exist_ok=True)
    part = path.with_suffix(".part")
    part.write_text(json.dumps(sorted(entries.values(), key=lambda e: (e["benchmark"], e["simulator"])), indent=1,
                               sort_keys=True) + "\n")
    part.replace(path)
    return entries


# The table

def best(runs):
    return min(r["window_s"] for r in runs)


def aa(runs):
    """(our best time of the runs 1, 3, and 5; the best of 2, 4, and 6 over it)."""
    return best(runs[0::2]), best(runs[1::2]) / best(runs[0::2])


def table(entries, why, predicted=None):
    """The ratios of ENTRIES, a stale one (WHY) with its reason, sim's time of a benchmark of PREDICTED {benchmark:
    (time, change of the estimate)} the predicted one, it and the ratios marked "~"."""
    head = (f"{'benchmark':<15} {'simulator':<11} {'ratio':>8} {'time s':>8} {'rt':>7} {'memory MB':>9}  "
            f"{'measured':<10}  note")
    lines, older = [head, "-" * len(head)], []
    for b in BENCHMARKS:
        ours = entries.get((sim.NAME, b))
        our_best, check = aa(ours["runs"]) if ours else (None, None)
        guess = (predicted or {}).get(b)
        if guess:
            our_best = guess[0]
        mark = "~" if guess else ""
        doubt = "?" if ours and abs(check - 1) > AA_LIMIT else ""
        for s in SIMULATORS:
            if (e := entries.get((s, b))) is None:
                lines.append(f"{b if s == sim.NAME else '':<15} {s:<11} {'-':>8}  not measured")
                continue
            time_s = our_best if s == sim.NAME else best(e["runs"])
            ratio = f"{mark}{time_s / our_best:.2f}{doubt}" if ours else "-"
            rt = f"{ours['cycles'] / CLOCK_HZ / time_s:.2f}" if ours else "-"
            notes = [f"stale: {why[s, b]}"] if (s, b) in why else []
            if s == sim.NAME:
                if guess:
                    notes.append(f"predicted: estimate {100 * guess[1]:+.1f} % since {ours['date'][:10]}")
                notes.append(f"A/A {check - 1:+.1%}")
            elif ours and e["date"] < ours["date"]:
                older.append(b)
            shown = f"{mark if s == sim.NAME else ''}{time_s:.3f}"
            lines.append(f"{b if s == sim.NAME else '':<15} {s:<11} {ratio:>8} {shown:>8} {rt:>7} "
                         f"{max(r['memory'] for r in e['runs']) / 1e6:>9.1f}  {e['date'][:10]:<10}  {'; '.join(notes)}")
    if older:
        lines.append(f"rivals from an older date than ours: {', '.join(dict.fromkeys(older))}")
    return "\n".join(lines)


class Context:
    """The CPUs, the ELFs, sim's runner, and every entry's key; run_one, and numbers, the tree's of `./x bench`."""

    def __init__(self):
        for s in COMPETITORS:
            if not SIMULATORS[s].BINARY.exists():
                raise BenchError(f"no {SIMULATORS[s].BINARY}; ./x tools installs it")
        self.cpus = core.choose_cpus()
        try:
            self.elfs = {a.TARGET: build.elf_dir(a.TARGET) for a in SIMULATORS.values()}
        except (build.BuildError, OSError) as e:
            raise BenchError(f"bench build: {e}") from None
        sim.build_runner()
        machine = core.machine_key(self.cpus)
        parts = {s: a.key_parts() for s, a in SIMULATORS.items()}
        self.keys = {(s, b): entry_key(machine, a, parts[s], self.elfs[a.TARGET] / f"{b}.elf", RUNS[s])
                     for b in BENCHMARKS for s, a in SIMULATORS.items()}
        self.index = iter(range(1, 1 << 30))

    def run_one(self, simulator, benchmark):
        a = SIMULATORS[simulator]
        return core.run_adapter(a, benchmark, OUT, next(self.index), cpus=self.cpus, elf_dir=self.elfs[a.TARGET])

    @staticmethod
    def numbers():
        return bench.tree_numbers()


def named(value, known, what):
    """The names of the comma-separated VALUE (None: all KNOWN), each checked."""
    names = list(known) if value is None else value.split(",")
    if bad := [n for n in names if n not in known]:
        raise BenchError(f"unknown {what} {bad[0]!r}, one of {', '.join(known)}")
    return names


def main(argv, context=Context, path=PATH):
    ap = argparse.ArgumentParser(prog="bench-reference")
    ap.add_argument("--force", action="store_true",
                    help="run every selected entry, not only the missing or stale ones, and measure sim's, never predict")
    ap.add_argument("--simulator", metavar="S,...", help=f"only these, of {', '.join(SIMULATORS)}")
    ap.add_argument("--benchmark", metavar="B,...", help="only these")
    a = ap.parse_args(argv)
    simulators = named(a.simulator, SIMULATORS, "simulator")
    benchmarks = named(a.benchmark, BENCHMARKS, "benchmark")
    ctx, held = context(), load(path)
    why = stale(held, ctx.keys)
    todo = to_run(why, ctx.keys, a.force, simulators, benchmarks)
    ours = [e for e in todo if e[0] == sim.NAME]
    numbers = ctx.numbers() if ours else None
    predicted = {} if a.force or not ours else predictions(held, why, ours, numbers)
    todo = [e for e in todo if e[0] != sim.NAME or e[1] not in predicted]
    print(f"{len(todo)} of {len(ctx.keys)} entries run, {len(predicted)} of sim's predicted", flush=True)
    for e in todo:
        print(f"  {e[1]} {e[0]}: {why.get(e, 'forced')}", flush=True)
    if todo:
        results = measured(todo, ctx.run_one)
        for (s, b), r in results.items():
            if s == sim.NAME:
                r["basis"] = basis(numbers, b)
        held = write(held, ctx.keys, results, path)
        print(f"wrote {path.relative_to(core.ROOT)}; commit it")
    shown = {(s, b): w for (s, b), w in why.items() if (s, b) not in todo and not (s == sim.NAME and b in predicted)}
    print(f"{table(held, shown, predicted)}\n{PRECISION}")


def on_signal(signum, _frame):
    """A signal raises in this thread, so the run in progress kills its processes first; later ones are ignored."""
    for sig in core.CLEANUP_SIGNALS:
        signal.signal(sig, signal.SIG_IGN)
    raise BenchError(f"stopped by signal {signum}")


if __name__ == "__main__":
    for sig in core.CLEANUP_SIGNALS:
        signal.signal(sig, on_signal)
    common.command(main, "bench-reference")
