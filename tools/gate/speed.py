#!/usr/bin/env -S uv run --no-project --script
"""The gate's speed check and `./x speed-baseline` (specs/planned/cortex-m-core/bench-routine.md, testing.md
"System tests").

The workspace's gate data `speed` names a package, its example (the runner of `./x bench`), and the example's
features. The check builds the example in the release profile and the gate's benchmark ELFs (tools/bench/build.py),
and counts the runner's host instructions on every benchmark with the counter of `./x bench` (tools/bench/bench.py
gate_counts: perf's instructions:u of the emulation thread between the benchmark's triggers, the run's self-check
passed). It compares the counts with the workspace's speed-baseline.toml: a count more than
BAND_PERCENT above its baseline fails, one below is reported, and a rustc, CPU model, or C library other than the
baseline's fails with "make a new baseline" (each changes the instructions). It needs CPU counters perf can read
(env/README.md); without them it fails with one line. `speed.py baseline` (`./x speed-baseline`) writes the file from
one run. The runs' files go to target/speed/."""
import contextlib, os, pathlib, subprocess, sys, tomllib

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.dont_write_bytecode = True
sys.path.insert(0, str(ROOT / "tools/gate"))
sys.path.insert(0, str(ROOT / "tools/bench"))
import bench  # noqa: E402
import build as bench_build  # noqa: E402
import core  # noqa: E402
import workspace  # noqa: E402

BAND_PERCENT = 2  # a count more than this above its baseline fails (R14)
BASELINE = "speed-baseline.toml"  # in the workspace's directory
OUT = ROOT / "target/speed"
TIMEOUT = 600  # seconds, of each command
CORES = 1  # the runner is single-threaded
TOOLS = ("rustc", "cpu", "libc")  # what the counts depend on beyond the code: the baseline records them


class SpeedError(Exception):
    """A step that failed: its one line."""


def not_counted(counts):
    """The first benchmark of COUNTS {benchmark: count} whose count isn't a positive integer, or None."""
    return next((name for name, count in counts.items() if not isinstance(count, int) or count <= 0), None)


def verdict(baseline, measured):
    """(ok, detail, lines) of the MEASURED counts against the BASELINE, each {"rustc", "cpu", "libc": version,
    "instructions": {benchmark: the emulation thread's host instructions}}."""
    for tool in TOOLS:
        if baseline.get(tool) != measured[tool]:
            return False, f"{tool} {measured[tool]}, the baseline has {baseline.get(tool)}: make a new baseline " \
                          "(./x speed-baseline)", []
    base_counts, counts = baseline["instructions"], measured["instructions"]
    if set(base_counts) != set(counts):
        return False, f"the baseline has {sorted(base_counts)}, the check runs {sorted(counts)}", []
    if bad := not_counted(base_counts):
        return False, f"the baseline's count of {bad} isn't a positive number: make a new baseline (./x speed-baseline)", []
    if bad := not_counted(counts):
        return False, f"{bad}: no instruction counted", []
    lines, above = [], []
    for name, count in counts.items():
        base = base_counts[name]
        change = 100 * (count - base) / base
        where = "above" if count > base else "below" if count < base else "at"
        lines.append(f"{name}: {count} instructions, {abs(change):.2f} % {where} the baseline {base}")
        if count * 100 > base * (100 + BAND_PERCENT):
            above.append(f"{name} +{change:.2f} %")
    if above:
        return False, f"more than {BAND_PERCENT} % above the baseline: {', '.join(above)}", lines
    return True, "", lines


def run(argv, log, cwd=ROOT, env=None):
    """The stdout of ARGV; its output is appended to LOG; a failure raises SpeedError with its last line."""
    argv = [str(a) for a in argv]
    with open(log, "a") as f:
        f.write(f"$ {' '.join(argv)}\n")
    try:
        r = subprocess.run(argv, cwd=cwd, env=env, stdin=subprocess.DEVNULL, capture_output=True, text=True,
                           timeout=TIMEOUT)
    except (OSError, subprocess.TimeoutExpired) as e:
        raise SpeedError(f"{argv[0]}: {e}") from None
    with open(log, "a") as f:
        f.write(r.stdout + r.stderr)
    if r.returncode:
        own = [line for line in r.stderr.splitlines() if line.strip()]
        raise SpeedError(f"{pathlib.Path(argv[0]).name}: {(own or [f'exit {r.returncode}'])[-1]}")
    return r.stdout


def measure(ws, log, env=None):
    """The counts of the workspace WS's speed check: {"rustc", "cpu", "libc", "instructions": {benchmark: count}}."""
    speed, cwd = ws.speed, ROOT / ws.dir
    run(["cargo", "build", "--release", "-p", speed["package"], "--example", speed["example"],
         *(["--features", ",".join(speed["features"])] if speed["features"] else [])], log, cwd, env)
    exe = workspace.target_dir(ROOT, ws.dir) / "release/examples" / speed["example"]
    try:
        elfs = bench_build.elf_dir()
    except (bench_build.BuildError, OSError) as e:
        raise SpeedError(f"bench build: {e}") from None
    try:
        perf, perf_version = core.find_perf()
        with open(log, "a") as f, contextlib.redirect_stdout(f):
            print(perf_version, flush=True)
            counts = bench.gate_counts(exe, elfs, OUT, perf, core.choose_cpus(CORES))
    except core.BenchError as e:
        raise SpeedError(f"{e} (env/README.md)") from None
    return {"rustc": run(["rustc", "--version"], log, cwd, env).strip(), "cpu": core.machine_key([])["cpu"],
            "libc": " ".join(os.confstr("CS_GNU_LIBC_VERSION").split()), "instructions": counts}


def check(ws, env=None):
    """The gate's check of WS: check(log) -> (ok, detail); the lines of the verdict go to stdout and the log."""
    def speed_check(log):
        path = ROOT / ws.dir / BASELINE
        try:
            baseline = tomllib.loads(path.read_text())
            ok, detail, lines = verdict(baseline, measure(ws, log, env))
        except SpeedError as e:
            return False, str(e)
        except (OSError, KeyError, tomllib.TOMLDecodeError) as e:
            return False, f"{path.relative_to(ROOT)}: {type(e).__name__}: {e}"
        print("\n".join(lines), flush=True)
        with open(log, "a") as f:
            f.write("\n".join(lines) + "\n")
        return ok, detail
    return speed_check


def baseline_text(counts):
    """The text of speed-baseline.toml for COUNTS."""
    table = "".join(f'"{name}" = {count}\n' for name, count in counts["instructions"].items())
    tools = "".join(f'{tool} = "{counts[tool]}"\n' for tool in TOOLS)
    return (f"# The speed check's baseline (tools/gate/speed.py), written by `./x speed-baseline`: the host instructions\n"
            f"# (perf, instructions:u) of the bench runner's emulation thread between the triggers of each benchmark of\n"
            f"# the gate build, with what they depend on beyond the code. A count more than {BAND_PERCENT} % above fails\n"
            f"# the gate; an agreed change rewrites this file in its commit.\n"
            f"{tools}\n[instructions]\n{table}")


def main(argv):
    if argv != ["baseline"]:
        sys.exit("speed: usage: speed.py baseline")
    try:
        wss = [ws for ws in (workspace.load(ROOT, d) for d in workspace.discover(ROOT)) if ws.speed]
        OUT.mkdir(parents=True, exist_ok=True)
        log = OUT / "baseline.log"
        log.write_text("")
        for ws in wss:
            path = ROOT / ws.dir / BASELINE
            counts = measure(ws, log)
            if bad := not_counted(counts["instructions"]):
                raise SpeedError(f"{bad}: no instruction counted")
            path.write_text(baseline_text(counts))
            print(f"wrote {path.relative_to(ROOT)}")
    except (workspace.WorkspaceError, SpeedError, OSError) as e:
        sys.exit(f"speed: {e}")


if __name__ == "__main__":
    main(sys.argv[1:])
