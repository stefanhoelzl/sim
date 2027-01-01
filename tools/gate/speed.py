# /// script
# requires-python = ">=3.13"
# ///
"""`./x speed`, the gate's speed check (specs/architecture/benchmarks.md, "The gate's speed check"; testing.md "System tests"): the numbers of
`./x bench` (tools/bench/bench.py) of the tree.

It fails where bench/numbers.toml isn't current: of these tools and ELFs, every benchmark measured and no other, each
number within CURRENT_PERMILLE of the measured. Its line reports, and never fails on, the benchmarks whose window's
instructions rise more than LIMIT_PERCENT over main's file (on main's own commit, over the parent's); the comparison is
over the benchmarks both hold with the same ELF: it names those with another ELF and counts those main's file lacks as
new. It ends with the approximate realtime factors
(bench.realtime), which no verdict uses. In GitHub Actions the line and the table, as Markdown,
go to the job summary too. It runs on every host with the CPU flags bench.tools requires: under
valgrind, each of them measures the same synthetic CPU."""
import os, pathlib, sys

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.dont_write_bytecode = True
sys.path.insert(0, str(ROOT / "tools/gate"))
sys.path.insert(0, str(ROOT / "tools/bench"))
import bench, workspace  # noqa: E402
from bench import NotUsable  # noqa: E402
from common import BenchError, finished  # noqa: E402

LIMIT_PERCENT = 2
CURRENT_PERMILLE = 1
NAMED = 5  # the benchmarks with another ELF that the line names
ANEW = "write it anew (./x bench --write)"


def stale(tree, measured):
    """The first number of the file TREE that isn't current with MEASURED, as text, or None; a benchmark only one of them
    holds is one."""
    if odd := [b for b in measured["benchmarks"] if b not in tree["benchmarks"]]:
        return f"{odd[0]}: not in the file"
    if odd := [b for b in tree["benchmarks"] if b not in measured["benchmarks"]]:
        return f"{odd[0]}: in the file, not measured"
    for b, numbers in measured["benchmarks"].items():
        for name, n in numbers.items():
            held = tree["benchmarks"][b][name]
            if abs(held - n) * 1000 > n * CURRENT_PERMILLE:
                return f"{b}: {name} {held} in the file, {n} measured"
    return None


def rises(measured, base):
    """{benchmark: (percent, text) of its rise over BASE, of the window's instructions} of the benchmarks over the limit,
    of those BASE holds with the same ELF."""
    skipped = set(bench.changed(base, measured))
    over = {}
    for b, numbers in measured["benchmarks"].items():
        if b not in base["benchmarks"] or b in skipped:
            continue
        new, old = bench.window(numbers), bench.window(base["benchmarks"][b])
        if (percent := 100 * (new - old) / old) > LIMIT_PERCENT:
            over[b] = percent, f"{b} instructions {bench.percent(new, old)}"
    return over


def judge(tree, measured, base):
    """(ok, detail) of the file TREE (numbers, or the reason it has none) and the numbers MEASURED, with their rises over
    main's, BASE (numbers, or the reason there are none)."""
    if isinstance(tree, str):
        return False, f"{bench.PATH}: {tree}: {ANEW}"
    if reason := bench.differs(tree, measured) or stale(tree, measured):
        return False, f"{bench.PATH}: {reason}: {ANEW}"
    if reason := base if isinstance(base, str) else bench.other_tools(base, measured):
        return True, f"against main: not comparable ({reason})"
    over = rises(measured, base).values()
    worst = f", the worst {max(over)[1]}" if over else ""
    skipped = bench.changed(base, measured)
    new = [b for b in measured["benchmarks"] if b not in base["benchmarks"]]
    compared = len(measured["benchmarks"]) - len(new) - len(skipped)
    other = ""
    if skipped:
        more = f", and {len(skipped) - NAMED} more" if len(skipped) > NAMED else ""
        other = f"; {len(skipped)} with another ELF: {', '.join(skipped[:NAMED])}{more}"
    added = f"; {len(new)} new" if new else ""
    return True, f"against main: {len(over)} of {compared} rise more than {LIMIT_PERCENT} %{worst}{other}{added}"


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


def check(ws, env=None, summary=None):
    """The gate's check of the workspace WS: check(log) -> (ok, detail); the rises and the table go to the log, and,
    once measured, whatever the verdict, as Markdown (bench.markdown) to the file SUMMARY where there is one."""
    def speed_check(log):
        try:
            base = numbers(lambda: main_text(ROOT))
            measured = bench.measure(ws, env, log)
        except BenchError as e:
            return False, str(e)
        ok, detail = judge(numbers(lambda: bench.tree_text(ROOT / bench.PATH)), measured, base)
        factors = bench.realtime(measured)
        detail = f"{detail}; {bench.realtime_summary(factors)}"
        reason = base if isinstance(base, str) else bench.other_tools(base, measured)
        if reason:
            notes = [f"not comparable with main: {reason}"]
        else:
            notes = [f"over the limit: {text}" for _, text in rises(measured, base).values()]
            if skipped := bench.changed(base, measured):
                notes.append(f"another ELF than main's: {', '.join(skipped)}")
        with open(log, "a") as f:
            f.write(f"{detail}\n")
            f.writelines(f"{n}\n" for n in notes if not reason)
            f.write(f"{bench.table(measured, None if reason else base, factors)}\n")
        if summary:
            summary.write_text(bench.markdown(measured, None if reason else base, factors, LIMIT_PERCENT, notes))
        return ok, detail
    return speed_check


def main():
    log, table = ROOT / "target/speed.log", ROOT / "target/speed.md"
    log.parent.mkdir(exist_ok=True)
    for f in (log, table):
        f.unlink(missing_ok=True)
    try:
        ws = next(w for w in (workspace.load(ROOT, d) for d in workspace.discover(ROOT)) if w.speed)
    except workspace.WorkspaceError as e:
        sys.exit(f"x speed: {e}")
    ok, detail = check(ws, summary=table)(log)
    print(log.read_text() if log.exists() else "", f"speed: {'pass' if ok else 'FAIL'}: {detail}", sep="", flush=True)
    if path := os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(path, "a") as f:
            f.write(f"speed: {detail}\n\n{table.read_text() if table.exists() else ''}")
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
