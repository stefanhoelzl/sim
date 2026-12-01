"""The gate's speed check (specs/planned/vectors-and-speed/bench-tools.md, testing.md "System tests"): the numbers of
`./x bench` (tools/bench/bench.py) of the tree.

It fails where bench/numbers.toml isn't current: of these tools and ELFs, each number within CURRENT_PERMILLE of the
measured. Its line reports, and never fails on, the benchmarks whose estimate or window instructions rise more than
LIMIT_PERCENT over main's file (on main's own commit, over the parent's)."""
import pathlib, sys

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.dont_write_bytecode = True
sys.path.insert(0, str(ROOT / "tools/gate"))
sys.path.insert(0, str(ROOT / "tools/bench"))
import bench  # noqa: E402
from bench import NotUsable  # noqa: E402
from common import BENCHMARKS, BenchError, finished  # noqa: E402

LIMIT_PERCENT = 2
CURRENT_PERMILLE = 1
FEW_FORWARDINGS = 1000  # below it, the count must be equal
ANEW = "write it anew (./x bench --write)"


def stale(tree, measured):
    """The first number of the file TREE that isn't current with MEASURED, as text, or None."""
    for b, numbers in measured["benchmarks"].items():
        for name, n in numbers.items():
            held = tree["benchmarks"][b][name]
            exact = name == "forwardings" and min(n, held) < FEW_FORWARDINGS
            if held != n and (exact or abs(held - n) * 1000 > n * CURRENT_PERMILLE):
                return f"{b}: {name} {held} in the file, {n} measured"
    return None


def rises(measured, base):
    """{benchmark: (percent, text) of its larger rise over BASE, of the estimate and the window's instructions} of the
    benchmarks over the limit."""
    over = {}
    for b, new in measured["benchmarks"].items():
        old = base["benchmarks"][b]
        percent, text = max((100 * (n - o) / o, f"{b} {name} {bench.percent(n, o)}") for name, n, o in (
            ("estimate", new["estimate"], old["estimate"]), ("instructions", bench.window(new), bench.window(old))))
        if percent > LIMIT_PERCENT:
            over[b] = percent, text
    return over


def judge(tree, measured, base):
    """(ok, detail) of the file TREE (numbers, or the reason it has none) and the numbers MEASURED, with their rises over
    main's, BASE (numbers, or the reason there are none)."""
    if isinstance(tree, str):
        return False, f"{bench.PATH}: {tree}: {ANEW}"
    if reason := bench.differs(tree, measured) or stale(tree, measured):
        return False, f"{bench.PATH}: {reason}: {ANEW}"
    if reason := base if isinstance(base, str) else bench.differs(base, measured):
        return True, f"against main: not comparable ({reason})"
    over = rises(measured, base).values()
    worst = f", the worst {max(over)[1]}" if over else ""
    return True, f"against main: {len(over)} of {len(BENCHMARKS)} rise more than {LIMIT_PERCENT} %{worst}"


def git(root, *args):
    """The stdout of git ARGS in ROOT, or None when it fails."""
    r = finished(["git", *args], timeout=60, cwd=root)
    return None if r.returncode else r.stdout.strip()


def main_text(root):
    """The text of main's committed file, or of main's parent's where HEAD is main's own commit; NotUsable for none."""
    if not (main := git(root, "rev-parse", "--verify", "--quiet", "refs/heads/main")):
        raise NotUsable("no local main")
    if git(root, "rev-parse", "HEAD") != main:
        return bench.committed(main, root)
    if not (parent := git(root, "rev-parse", "--verify", "--quiet", "HEAD^")):
        raise NotUsable("main has no parent")
    return bench.committed(parent, root)


def numbers(source):
    """bench.parse of SOURCE()'s text, or the reason it can't be used."""
    try:
        return bench.parse(source())
    except NotUsable as e:
        return str(e)


def check(ws, env=None):
    """The gate's check of the workspace WS: check(log) -> (ok, detail); the rises and the table go to the log."""
    def speed_check(log):
        try:
            base = numbers(lambda: main_text(ROOT))
            measured = bench.measure(ws, env, log)
        except BenchError as e:
            return False, str(e)
        ok, detail = judge(numbers(lambda: bench.tree_text(ROOT / bench.PATH)), measured, base)
        reason = base if isinstance(base, str) else bench.differs(base, measured)
        with open(log, "a") as f:
            f.write(f"{detail}\n")
            if not reason:
                f.writelines(f"over the limit: {text}\n" for _, text in rises(measured, base).values())
            f.write(f"{bench.table(measured, None if reason else base)}\n{bench.BLIND}\n")
        return ok, detail
    return speed_check
