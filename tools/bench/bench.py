#!/usr/bin/env python3
# /// script
# requires-python = ">=3.13"
# ///
"""`./x bench`: the deterministic numbers of our simulator (specs/architecture/benchmarks.md), and the file
bench/numbers.toml that holds them, which the gate's speed check (tools/gate/speed.py) reads.

  tools/bench/bench.py [REF] [--write]

It runs the runner of the bench machine (sim-model-bench's examples/profile) on each of the gate's ELFs under callgrind
and counts the host instructions of the window only: those at the block map's addresses are the generated code's, every
other one is Rust's (the engine's stubs too). It prints both and their sum per benchmark, each beside REF's committed
file, or the tree's without REF; a file it can't compare with (another format or other tools) gives one line and no
number. The comparison is over the benchmarks both hold with the same ELF: one the file lacks is shown as new, one with
another ELF has no change and its numbers below the table, and the sum over the compared ones is `common`, not `all`.
--write writes the file. A failure is one line on stderr and exit 1. The numbers are the same under any machine load, as
long as the code and the tools are. Beside them, and not in the file, it prints an approximate realtime factor per
benchmark (realtime), scaled from the last measured one.
"""
import argparse, concurrent.futures.process, json, os, pathlib, re, shutil, signal, statistics, sys, tomllib

sys.dont_write_bytecode = True
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1] / "gate"))
import build  # noqa: E402
import common  # noqa: E402
import workspace  # noqa: E402
from tool import mold  # noqa: E402
from tool.install import ToolError  # noqa: E402
from common import BENCHMARKS, ROOT, BenchError  # noqa: E402

FORMAT = 2
PATH = "bench/numbers.toml"
TOOLS = ("rustc", "libc", "valgrind")
# The host CPU flags (/proc/cpuinfo) that choose valgrind's synthetic CPU or reach the measured program (tools)
HOST_FLAGS = ("ssse3", "cx16", "avx", "avx2", "f16c", "rdrand", "rdseed", "abm", "bmi1", "rdtscp")
NUMBERS = ("generated", "rust")  # of a benchmark; their sum is its window
SHOWN = (*NUMBERS, "window")  # the columns of the tables
MAY_BE_ZERO = ("rust",)
WINDOW = "profile::window"  # the runners' function between the triggers, in their module `profile`
RUN_TIMEOUT = 600  # seconds, of each external command of a run
OUT = ROOT / "target/bench/counts"


# The count

def parse_callgrind(text):
    """({address: instructions}, total) of the callgrind file TEXT."""
    count, prev, other, total, named = {}, 0, False, None, False
    for line in text.splitlines():
        if line[:1].isdigit() or line[:1] in ("+", "-", "*"):
            parts = line.split()
            at = parts[0]
            prev = prev if at == "*" else prev + int(at, 0) if at[0] in "+-" else int(at, 0)
            if not other:
                count[prev] = count.get(prev, 0) + (int(parts[2]) if len(parts) > 2 else 0)
            other = False
        elif line.startswith(("calls=", "jump=", "jcnd=")):
            other = True  # the next line holds the callee's instructions, or none
        elif line.startswith("positions:") and line.split()[1:] != ["instr", "line"]:
            raise BenchError(f"callgrind: {line}: not by instruction")
        elif line.startswith("events:") and line.split()[1:] != ["Ir"]:
            raise BenchError(f"callgrind: {line}: not the instructions alone")
        elif line.startswith("totals:"):
            total = int(line.split()[1])
        elif line.startswith(("fn=", "cfn=")):
            named |= WINDOW in line
    if not named:
        raise BenchError(f"callgrind saw no function {WINDOW}: the runner has no such symbol, or never called it")
    if not total:
        raise BenchError("callgrind counted an empty window")
    if sum(count.values()) != total:
        raise BenchError(f"callgrind's file holds {sum(count.values())} instructions, its total is {total}")
    return count, total


def parse_map(text):
    """[(start, end)] of the blocks of the block map TEXT."""
    blocks = [(int(words[1], 16), int(words[2], 16)) for words in map(str.split, text.splitlines())
              if words[:1] == ["block"]]
    if not blocks:
        raise BenchError("the block map holds no block")
    return blocks


def analyse(callgrind, block_map):
    """The numbers of one run from its callgrind file's text and its block map's: {"generated", "rust"}."""
    count, total = parse_callgrind(callgrind)
    generated = sum(count.get(a, 0) for start, end in parse_map(block_map) for a in range(start, end))
    if not generated:
        raise BenchError("no instructions of generated code counted")
    return {"generated": generated, "rust": total - generated}


def measure_one(runner, elf, out):
    """The numbers (analyse) of RUNNER on ELF, run under callgrind with an empty environment in OUT/<benchmark>/."""
    work = out / elf.stem
    shutil.rmtree(work, ignore_errors=True)
    work.mkdir(parents=True)
    valgrind = shutil.which("valgrind")
    if valgrind is None:
        raise BenchError("no valgrind on the PATH (env/README.md)")
    cmd = [valgrind, "-q", "--tool=callgrind", "--smc-check=all", "--dump-instr=yes", f"--toggle-collect=*{WINDOW}*",
           "--callgrind-out-file=callgrind.out", runner, elf, "map"]
    r = common.finished(cmd, env={}, timeout=RUN_TIMEOUT, cwd=work, log=work / "stderr.txt")
    stops = re.search(r"^stops (\w*)$", r.stdout, re.M)
    try:
        if r.returncode and not stops:
            raise common.failure(cmd, r)
        common.verdict(elf.stem, list(stops[1]) if stops else [], work, build.COREMARK_ITERATIONS)
        if r.returncode:
            raise common.failure(cmd, r)
        return analyse((work / "callgrind.out").read_text(), (work / "map").read_text())
    except common.RunFailed:  # it names the benchmark
        raise
    except BenchError as e:
        raise BenchError(f"{elf.stem}: {e}") from None


def jobs():
    """The runs at once: cargo's build jobs, CARGO_BUILD_JOBS where it is set, else every core."""
    return int(os.environ.get("CARGO_BUILD_JOBS") or os.cpu_count() or 1)


def measure_all(runner, elf_dir, out=OUT):
    """{benchmark: its numbers} of RUNNER on the ELFs of ELF_DIR, jobs() at once."""
    try:
        with concurrent.futures.ProcessPoolExecutor(jobs()) as pool:
            runs = {b: pool.submit(measure_one, runner, elf_dir / f"{b}.elf", out) for b in BENCHMARKS}
            return {b: run.result() for b, run in runs.items()}
    except concurrent.futures.process.BrokenProcessPool:
        raise BenchError("a process of the runs died") from None


def tools(root=pathlib.Path("/")):
    """What the numbers depend on beyond the code and the ELFs: {tool: its version}; a BenchError where the host, by
    ROOT's /proc/cpuinfo, lacks one of HOST_FLAGS.

    The CPU isn't among them: under valgrind the measured program sees valgrind's synthetic CPU, not the host's. In
    valgrind 3.22.0, coregrind/m_machine.c, VG_(machine_get_hwcaps), turns the host's CPUID into VEX's hwcaps: AVX
    only where the OS enabled the AVX state for XSAVE, in its standard layout; AVX2, BMI1, RDSEED, F16C, and RDRAND
    only with AVX. The CPUID case (0xA2) of VEX/priv/guest_amd64_toIR.c, dis_ESC_0F, picks the synthetic CPU by them:
    amd64g_dirtyhelper_CPUID_avx2 (VEX/priv/guest_amd64_helpers.c, a Core i7-4910MQ) needs SSSE3, CX16, and AVX2, and
    the host's F16C, RDRAND, and RDSEED pass through into it (CPUID 1 ECX bits 29 and 30, CPUID 7 EBX bit 18). That CPU
    advertises LZCNT, BMI1, and RDTSCP, which guest_amd64_toIR.c decodes as such only with the host's LZCNT (`abm`),
    BMI, and RDTSCP hwcaps (LZCNT without it as BSR). A host with each of HOST_FLAGS gets the same CPU and the same
    instructions, whatever its model, but for one case no flag shows: a host whose CPUID 1 has AVX while its XSAVE leaf
    lacks the YMM state (a hypervisor that leaves it out) keeps the `avx` flag on Linux, and valgrind gives it
    another CPU; its counts then differ, and the speed check fails "write it anew"."""
    flags = set(common.cpuinfo(root).get("flags", "").split())
    if missing := [f for f in HOST_FLAGS if f not in flags]:
        raise BenchError(f"the host lacks the CPU flags {' '.join(missing)}: valgrind would give the measured program "
                         "another CPU than the numbers' (bench.tools)")
    return {"rustc": common.run(["rustc", "--version"]).strip(),
            "libc": " ".join(os.confstr("CS_GNU_LIBC_VERSION").split()),
            "valgrind": common.run(["valgrind", "--version"]).strip()}


# The file

class NotUsable(Exception):
    """A numbers file that can't be used: the reason."""


def parse(text):
    """The numbers of the file TEXT: {"tools", "elfs", "benchmarks"}, of the benchmarks it holds; NotUsable for another format, a missing key, benchmarks whose ELFs and numbers differ, or a
    count that isn't positive."""
    try:
        table = tomllib.loads(text)
    except tomllib.TOMLDecodeError as e:
        raise NotUsable(f"no TOML: {e}") from None
    if table.get("format") != FORMAT:
        raise NotUsable(f"format {table.get('format')}, not {FORMAT}")
    try:
        elfs, benchmarks = (dict(table[part]) for part in ("elfs", "benchmarks"))
        if odd := sorted(set(elfs) ^ set(benchmarks)):
            raise NotUsable(f"{odd[0]}: in only one of [elfs] and [benchmarks]")
        found = {"tools": {t: table["tools"][t] for t in TOOLS}, "elfs": dict(elfs),
                 "benchmarks": {b: {n: benchmarks[b][n] for n in NUMBERS} for b in benchmarks}}
    except (KeyError, TypeError) as e:
        raise NotUsable(f"no key {e}") from None
    for b, numbers in found["benchmarks"].items():
        for name, n in numbers.items():
            if type(n) is not int or n < 0 or (n == 0 and name not in MAY_BE_ZERO):
                raise NotUsable(f"{b}: {name} = {n}, not counted")
    return found


def text(numbers):
    """The file of NUMBERS."""
    lines = ["# The numbers of `./x bench` (specs/architecture/benchmarks.md), written by `./x bench --write`:",
             "# per benchmark of the gate build, in the window, the host instructions of the generated code and of Rust.",
             "# The gate's speed check compares them with the tree's.",
             f"format = {FORMAT}", "", "[tools]",
             *(f"{t} = {json.dumps(v)}" for t, v in numbers["tools"].items()), "", "[elfs]",
             *(f'"{b}" = "{h}"' for b, h in numbers["elfs"].items())]
    for b, n in numbers["benchmarks"].items():
        lines += ["", f'[benchmarks."{b}"]', *(f"{name} = {n[name]}" for name in NUMBERS)]
    return "\n".join(lines) + "\n"


def other_tools(a, b):
    """Why the numbers A and B of two commits aren't comparable (another tool), or None."""
    return next((f"{name}: {value} against {b['tools'][name]}" for name, value in a["tools"].items()
                 if value != b["tools"][name]), None)


def changed(a, b):
    """The benchmarks both A and B hold whose ELF hashes differ, in B's order."""
    return [name for name, value in b["elfs"].items() if name in a["elfs"] and a["elfs"][name] != value]


def differs(a, b):
    """Why the numbers B aren't those of A (another tool, or the ELF of a benchmark both hold), as the tree's own file
    must be of the measured, or None."""
    return other_tools(a, b) or next((f"the ELF of {name} differs" for name in changed(a, b)), None)


def committed(ref, root):
    """The text of the file committed at REF; NotUsable for none."""
    r = common.finished(["git", "show", f"{ref}:{PATH}"], timeout=60, cwd=root)
    if r.returncode:
        raise NotUsable(f"no {PATH}")
    return r.stdout


def comparable(source, measured):
    """The numbers of SOURCE() (a file's text) for a comparison with MEASURED; NotUsable says why not."""
    numbers = parse(source())
    if reason := other_tools(numbers, measured):
        raise NotUsable(reason)
    return numbers


def window(n):
    """The instructions of the window of the numbers N of a benchmark."""
    return n["generated"] + n["rust"]


def percent(new, old):
    return f"{100 * (new - old) / old:+.2f} %" if old else "new" if new else "0"


def with_sum(benchmarks, name, summed):
    """BENCHMARKS {benchmark: its numbers} and the sums of those of SUMMED, as NAME."""
    return {**benchmarks, name: {k: sum(benchmarks[b][k] for b in summed) for k in NUMBERS}}


def realtime(measured, path=common.REFERENCE):
    """{benchmark: (approximate realtime factor, date)} of the numbers MEASURED: sim's last measured factor of the
    entries of the file PATH (the guest time of the window at CLOCK_HZ over common.ratio_time) times the window's
    instructions then over MEASURED's. A benchmark without a usable entry, such as one without instructions, is
    left out: nothing fails on the factor."""
    try:
        entries = [*json.loads(path.read_text())]
    except (OSError, ValueError, TypeError):
        entries = []
    found = {}
    for e in entries:
        try:
            b = e["benchmark"]
            if e["simulator"] == "sim" and (n := measured["benchmarks"].get(b)):
                factor = e["cycles"] / common.CLOCK_HZ / common.ratio_time(e["runs"])
                found[b] = factor * e["instructions"] / window(n), e["date"][:10]
        except (KeyError, TypeError, ValueError, ZeroDivisionError):
            continue
    return found


def realtime_summary(factors):
    """The median, the minimum, and the maximum of FACTORS (realtime), as text."""
    if not factors:
        return "realtime -"
    f = [factor for factor, _ in factors.values()]
    some = f" of {len(f)} benchmarks" if len(f) < len(BENCHMARKS) else ""
    return f"realtime median ~{statistics.median(f):.2f}, min ~{min(f):.2f}, max ~{max(f):.2f}{some}"


def realtime_source(factors):
    """Where FACTORS (realtime) come from, as a line."""
    if not factors:
        return "realtime: no measurement with instructions (./x bench-reference on a quiet machine)"
    dates = sorted({date for _, date in factors.values()})
    return (f"realtime: measured {' to '.join(dict.fromkeys((dates[0], dates[-1])))} (./x bench-reference), scaled by the "
            "window's instructions: it assumes time proportional to instructions")


def rows(measured, base, factors):
    """The rows of the numbers MEASURED and their window, with their change against BASE's (None: no change), and of
    FACTORS (realtime): [(benchmark, numbers, changes, realtime, the window's change in percent or None, BASE's numbers
    of a skipped benchmark or None)]. A benchmark BASE lacks is new, one whose ELF differs from BASE's is skipped, with
    no change; the last row is the sum over the others, `all` where that is every one, else `common`."""
    skipped = set(changed(base, measured)) if base else set()
    summed = [b for b in measured["benchmarks"] if not base or b in base["benchmarks"] and b not in skipped]
    name = "all" if len(summed) == len(measured["benchmarks"]) else "common"
    old = with_sum(base["benchmarks"], name, summed) if base else None
    found = []
    for b, n in with_sum(measured["benchmarks"], name, summed).items():
        new = [*(n[k] for k in NUMBERS), window(n)]
        was = [*(old[b][k] for k in NUMBERS), window(old[b])] if old and b in old else None
        other, was = (was, None) if b in skipped else (None, was)
        change = [percent(k, w) for k, w in zip(new, was)] if was else ["new" if old and not other else "-"] * len(new)
        approx = f"~{factors[b][0]:.2f}" if b in factors else "" if b == name else "-"
        moved = 100 * (new[-1] - was[-1]) / was[-1] if was and was[-1] else None
        found.append((b, new, change, approx, moved, other))
    return found


def elf_changed(found):
    """A line with its numbers for each skipped benchmark of the rows FOUND."""
    return [f"{b}: ELF changed: " + ", ".join(f"{k} {w} -> {n}" for k, w, n in zip(SHOWN, was, new))
            for b, new, *_, was in found if was]


def table(measured, base, factors):
    """rows(MEASURED, BASE, FACTORS) as text, with the realtime lines."""
    width = max(15, *(len(b) + 1 for b in measured["benchmarks"]))
    head = f"{'benchmark':<{width}}" + "".join(f"{k:>13}{'change':>10}" for k in SHOWN) + f"{'realtime':>10}"
    lines = [head, "-" * len(head)]
    found = rows(measured, base, factors)
    for b, new, change, approx, *_ in found:
        lines.append(f"{b:<{width}}" + "".join(f"{k:>13}{c:>10}" for k, c in zip(new, change)) + f"{approx:>10}".rstrip())
    return "\n".join([*lines, *elf_changed(found), realtime_summary(factors), realtime_source(factors)])


def markdown(measured, base, factors, limit, notes=()):
    """rows(MEASURED, BASE, FACTORS) as a Markdown section of a job summary, in a <details> that is open where a
    benchmark's window changed by more than LIMIT percent: such a change marked, 🔺 a rise and 🟢 a fall. Without BASE
    the table has no change columns. NOTES (lines) go above the table, the skipped benchmarks' numbers and the realtime
    lines below it."""
    found = rows(measured, base, factors)
    moved = [m for *_, m, _ in found[:-1] if m is not None]
    up, down = sum(m > limit for m in moved), sum(m < -limit for m in moved)
    title = (f"speed: of {len(found) - 1} benchmarks, {up} 🔺 and {down} 🟢 change their window by more than {limit} %"
             if base else f"speed: {len(found) - 1} benchmarks, no change against main")
    head = ["benchmark", *(c for k in SHOWN for c in ((k, "change") if base else (k,))), "realtime"]
    lines = [f"<details{' open' if up or down else ''}><summary>{title}</summary>", "",
             *(f"{n}  " for n in notes), *([""] if notes else []),
             "| " + " | ".join(head) + " |", "|" + "|".join([":--", *["--:"] * (len(head) - 1)]) + "|"]
    for b, new, change, approx, m, _ in found:
        if m is not None and abs(m) > limit:
            change = [*change[:-1], f"{'🔺' if m > 0 else '🟢'} **{change[-1]}**"]
        cells = [b, *(c for k, d in zip(new, change) for c in ((str(k), d) if base else (str(k),))), approx]
        lines.append("| " + " | ".join(cells) + " |")
    if skipped := elf_changed(found):
        lines += ["", *(f"{line}  " for line in skipped)]
    return "\n".join([*lines, "", f"{realtime_summary(factors)}  ", realtime_source(factors), "", "</details>", ""])


def measure(ws, env=None, log=None):
    """The numbers of the tree: the example of the workspace WS's speed check (its gate data `speed`), built in the
    release profile (the build's output to LOG), measured on the gate's ELFs; a host without the flags tools() requires
    fails before the build."""
    used = tools()
    speed = ws.speed
    common.run(["cargo", "build", "--release", "-p", speed["package"], "--example", speed["example"],
                *(["--features", ",".join(speed["features"])] if speed["features"] else [])], env=env,
               timeout=1800, cwd=ROOT / ws.dir, log=log)
    runner = workspace.target_dir(ROOT, ws.dir) / "release/examples" / speed["example"]
    try:
        elfs = build.elf_dir()
    except (build.BuildError, OSError) as e:
        raise BenchError(f"bench build: {e}") from None
    return {"tools": used, "elfs": {b: common.elf_hash(elfs / f"{b}.elf") for b in BENCHMARKS},
            "benchmarks": measure_all(runner, elfs)}


def tree_numbers():
    """The numbers of the tree (measure) of the workspace with speed data, its build's output to OUT/build.txt;
    `./x bench` and `./x bench-reference` (reference.py) call it."""
    try:
        ws = next(w for w in (workspace.load(ROOT, d) for d in workspace.discover(ROOT)) if w.speed)
    except workspace.WorkspaceError as e:
        raise BenchError(str(e)) from None
    except StopIteration:
        raise BenchError("no workspace has speed data") from None
    OUT.mkdir(parents=True, exist_ok=True)
    log = OUT / "build.txt"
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
    print(table(measured, base, realtime(measured)))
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
    for sig in (signal.SIGINT, signal.SIGHUP):  # as SIGTERM: this process ends, its group gets the signal too
        signal.signal(sig, signal.SIG_DFL)
    try:
        os.environ["PATH"] = os.pathsep.join([*mold.env(), *filter(None, [os.environ.get("PATH")])])
    except ToolError as e:
        sys.exit(f"x bench: {e}")
    common.command(main, "bench")
