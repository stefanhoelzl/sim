#!/usr/bin/env python3
"""`./x bench`: the deterministic numbers of our simulator (specs/planned/vectors-and-speed/bench-tools.md), and the file
bench/numbers.toml that holds them, which the gate's speed check (tools/gate/speed.py) reads.

  tools/bench/bench.py [REF] [--write]

It measures the tree (counts.py) and prints, per benchmark, the window's host instructions of the generated code and of
Rust, the failed store forwardings, and the estimate, each beside REF's committed file, or the tree's without REF; a
file it can't compare with gives one line and no number. --write writes the file. A failure is one line on stderr and
exit 1. The numbers are the same under any machine load.
"""
import argparse, json, pathlib, sys, tomllib

sys.dont_write_bytecode = True
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1] / "gate"))
import build  # noqa: E402
import common  # noqa: E402
import counts  # noqa: E402
import workspace  # noqa: E402
from common import BENCHMARKS, ROOT, BenchError  # noqa: E402

FORMAT = 1
PATH = "bench/numbers.toml"
TOOLS = ("rustc", "cpu", "libc", "valgrind", "objdump", "counting")  # counting: counts.py's sha256
WEIGHTS = {"cycles_per_instruction": counts.CYCLES_PER_INSTRUCTION,
           "cycles_per_forwarding": counts.CYCLES_PER_FORWARDING}
NUMBERS = ("generated", "rust", "forwardings", "loads", "stores", "estimate")  # of a benchmark
MAY_BE_ZERO = ("rust", "forwardings")
BLIND = ("Not seen by the estimate: changes of 1 to 3 % on one benchmark, caches, branch prediction, and the failed "
         "forwardings of Rust and of the guest's own accesses.")


class NotUsable(Exception):
    """A numbers file that can't be used: the reason."""


def parse(text):
    """The numbers of the file TEXT: {"tools", "weights", "elfs", "benchmarks"}; NotUsable for another
    format, a missing key, or a count that isn't positive."""
    try:
        table = tomllib.loads(text)
    except tomllib.TOMLDecodeError as e:
        raise NotUsable(f"no TOML: {e}") from None
    if table.get("format") != FORMAT:
        raise NotUsable(f"format {table.get('format')}, not {FORMAT}")
    try:
        found = {"tools": {t: table["tools"][t] for t in TOOLS}, "weights": {w: table[w] for w in WEIGHTS},
                 "elfs": {b: table["elfs"][b] for b in BENCHMARKS},
                 "benchmarks": {b: {n: table["benchmarks"][b][n] for n in NUMBERS} for b in BENCHMARKS}}
    except (KeyError, TypeError) as e:
        raise NotUsable(f"no key {e}") from None
    for b, numbers in found["benchmarks"].items():
        for name, n in numbers.items():
            if type(n) is not int or n < 0 or (n == 0 and name not in MAY_BE_ZERO):
                raise NotUsable(f"{b}: {name} = {n}, not counted")
    return found


def text(numbers):
    """The file of NUMBERS."""
    lines = ["# The numbers of `./x bench` (specs/planned/vectors-and-speed/bench-tools.md), written by `./x bench --write`:",
             "# per benchmark of the gate build, in the window, the host instructions of the generated code and of Rust,",
             "# the failed store forwardings and the state's loads and stores of the generated code, and the estimated",
             "# cycles. The gate's speed check compares them with the tree's.",
             f"format = {FORMAT}", *(f"{w} = {v}" for w, v in numbers["weights"].items()), "", "[tools]",
             *(f"{t} = {json.dumps(v)}" for t, v in numbers["tools"].items()), "", "[elfs]",
             *(f'"{b}" = "{h}"' for b, h in numbers["elfs"].items())]
    for b, n in numbers["benchmarks"].items():
        lines += ["", f'[benchmarks."{b}"]', *(f"{name} = {n[name]}" for name in NUMBERS)]
    return "\n".join(lines) + "\n"


def differs(a, b):
    """Why the numbers A and B aren't comparable (another tool, CPU, counting code, weight, or ELF; one that only one
    of them has), or None."""
    for part in ("tools", "weights"):
        for name in dict.fromkeys([*a[part], *b[part]]):
            if (value := a[part].get(name)) != b[part].get(name):
                return f"{name}: {value} against {b[part].get(name)}"
    return next((f"the ELF of {name} differs" for name in dict.fromkeys([*a["elfs"], *b["elfs"]])
                 if a["elfs"].get(name) != b["elfs"].get(name)), None)


def committed(ref, root):
    """The text of the file committed at REF; NotUsable for none."""
    r = common.finished(["git", "show", f"{ref}:{PATH}"], timeout=60, cwd=root)
    if r.returncode:
        raise NotUsable(f"no {PATH}")
    return r.stdout


def comparable(source, measured):
    """The numbers of SOURCE() (a file's text) for a comparison with MEASURED; NotUsable says why not."""
    numbers = parse(source())
    if reason := differs(numbers, measured):
        raise NotUsable(reason)
    return numbers


def window(n):
    return n["generated"] + n["rust"]


def percent(new, old):
    return f"{100 * (new - old) / old:+.2f} %" if old else "new" if new else "0"


def with_sum(benchmarks):
    """BENCHMARKS {benchmark: its numbers} and their sums, as `all`."""
    return {**benchmarks, "all": {k: sum(n[k] for n in benchmarks.values()) for k in NUMBERS}}


def table(measured, base):
    """The table of the numbers MEASURED, with their change against BASE's (None: no change)."""
    shown = ("generated", "rust", "forwardings", "estimate")
    head = f"{'benchmark':<15}" + "".join(f"{k:>13}{'change':>10}" for k in shown)
    old = with_sum(base["benchmarks"]) if base else None
    lines = [head, "-" * len(head)]
    for b, n in with_sum(measured["benchmarks"]).items():
        lines.append(f"{b:<15}" + "".join(f"{n[k]:>13}{percent(n[k], old[b][k]) if old else '-':>10}" for k in shown))
    return "\n".join(lines)


def measure(ws, env=None, log=None):
    """The numbers of the tree: the example of the workspace WS's speed check (its gate data `speed`), built in the
    release profile (the build's output to LOG), measured on the gate's ELFs."""
    speed = ws.speed
    common.run(["cargo", "build", "--release", "-p", speed["package"], "--example", speed["example"],
                *(["--features", ",".join(speed["features"])] if speed["features"] else [])], env=env, timeout=1800,
               cwd=ROOT / ws.dir, log=log)
    runner = workspace.target_dir(ROOT, ws.dir) / "release/examples" / speed["example"]
    try:
        elfs = build.elf_dir()
    except (build.BuildError, OSError) as e:
        raise BenchError(f"bench build: {e}") from None
    return {"tools": counts.tools(), "weights": WEIGHTS,
            "elfs": {b: common.elf_hash(elfs / f"{b}.elf") for b in BENCHMARKS},
            "benchmarks": counts.measure_all(runner, elfs)}


def tree_numbers():
    """The numbers of the tree (measure) of the workspace with speed data, its build's output to counts.OUT/build.txt;
    `./x bench` and `./x bench-reference` (reference.py) call it."""
    try:
        ws = next(w for w in (workspace.load(ROOT, d) for d in workspace.discover(ROOT)) if w.speed)
    except workspace.WorkspaceError as e:
        raise BenchError(str(e)) from None
    except StopIteration:
        raise BenchError("no workspace has speed data") from None
    counts.OUT.mkdir(parents=True, exist_ok=True)
    log = counts.OUT / "build.txt"
    log.write_text("")
    return measure(ws, log=log)


def main(argv):
    ap = argparse.ArgumentParser(prog="bench")
    ap.add_argument("ref", nargs="?", metavar="REF", help="compare with the file committed there (the tree's)")
    ap.add_argument("--write", action="store_true", help=f"write {PATH}")
    a = ap.parse_args(argv)
    if a.ref:  # a wrong REF fails before the measurement
        common.run(["git", "rev-parse", "--verify", "--quiet", "--end-of-options", f"{a.ref}^{{commit}}"], cwd=ROOT)
    measured = tree_numbers()
    path, base = ROOT / PATH, None
    try:
        base = comparable((lambda: committed(a.ref, ROOT)) if a.ref else (lambda: tree_text(path)), measured)
    except NotUsable as e:
        print(f"not comparable with {a.ref or 'the tree'}'s {PATH}: {e}")
    print(table(measured, base))
    print(BLIND)
    if a.write:
        path.write_text(text(measured))
        print(f"wrote {PATH}")


def tree_text(path):
    """The text of the tree's file PATH; NotUsable for none."""
    try:
        return path.read_text()
    except FileNotFoundError:
        raise NotUsable(f"no {PATH}") from None


if __name__ == "__main__":
    common.command(main, "bench")
