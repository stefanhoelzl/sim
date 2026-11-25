#!/usr/bin/env -S uv run --no-project --script
"""The gate's speed check and `./x speed-baseline` (specs/planned/cortex-m-core/benchmarks.md, testing.md L5).

The workspace's gate data `speed` names a package, its example, the example's features, and the benchmarks. The check
builds the example in the release profile and the benchmark ELFs (tools/bench/build.py), runs the example on each ELF
under callgrind, which counts only the example's function `window` (--collect-atstart=no, --toggle-collect), and
compares the counts with the workspace's speed-baseline.toml: a count more than BAND_PERCENT above its baseline fails,
one below is reported, and a valgrind or rustc other than the baseline's fails with "make a new baseline".
`speed.py baseline` (`./x speed-baseline`) writes the file from one run. The callgrind files go to target/speed/."""
import pathlib, re, subprocess, sys, tomllib

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.dont_write_bytecode = True
sys.path.insert(0, str(ROOT / "tools/gate"))
sys.path.insert(0, str(ROOT / "tools/bench"))
import build as bench_build  # noqa: E402
import workspace  # noqa: E402

BAND_PERCENT = 2  # a count more than this above its baseline fails (R14)
BASELINE = "speed-baseline.toml"  # in the workspace's directory
OUT = ROOT / "target/speed"
TIMEOUT = 600  # seconds, of each command
TOTALS = re.compile(r"^totals: (\d+)$", re.M)
VALGRIND_LINE = re.compile(r"^==\d+==")  # valgrind's own lines on stderr


class SpeedError(Exception):
    """A step that failed: its one line."""


def not_counted(ir):
    """The first benchmark of IR {benchmark: count} whose count isn't a positive integer, or None."""
    return next((name for name, count in ir.items() if not isinstance(count, int) or count <= 0), None)


def verdict(baseline, measured):
    """(ok, detail, lines) of the MEASURED counts against the BASELINE, each {"valgrind": version, "rustc": version,
    "ir": {benchmark: callgrind's instructions}}."""
    for tool in ("valgrind", "rustc"):
        if baseline[tool] != measured[tool]:
            return False, f"{measured[tool]}, the baseline has {baseline[tool]}: make a new baseline (./x speed-baseline)", []
    if set(baseline["ir"]) != set(measured["ir"]):
        return False, f"the baseline has {sorted(baseline['ir'])}, the check runs {sorted(measured['ir'])}", []
    if bad := not_counted(baseline["ir"]):
        return False, f"the baseline's count of {bad} isn't a positive number: make a new baseline (./x speed-baseline)", []
    if bad := not_counted(measured["ir"]):
        return False, f"{bad}: no instruction counted: the window matched nothing (--toggle-collect)", []
    lines, above = [], []
    for name, count in measured["ir"].items():
        base = baseline["ir"][name]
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
        own = [line for line in r.stderr.splitlines() if line.strip() and not VALGRIND_LINE.match(line)]
        raise SpeedError(f"{pathlib.Path(argv[0]).name}: {(own or [f'exit {r.returncode}'])[-1]}")
    return r.stdout


def measure(ws, log, env=None):
    """The counts of the workspace WS's speed check: {"valgrind", "rustc", "ir": {benchmark: count}}."""
    speed, cwd = ws.speed, ROOT / ws.dir
    run(["cargo", "build", "--release", "-p", speed["package"], "--example", speed["example"],
         *(["--features", ",".join(speed["features"])] if speed["features"] else [])], log, cwd, env)
    exe = workspace.target_dir(ROOT, ws.dir) / "release/examples" / speed["example"]
    try:
        elfs = bench_build.elf_dir()
    except (bench_build.BuildError, OSError) as e:
        raise SpeedError(f"bench build: {e}") from None
    OUT.mkdir(parents=True, exist_ok=True)
    ir = {}
    for name in speed["benchmarks"]:
        out = OUT / f"{name}.callgrind"
        try:
            run(["valgrind", "--tool=callgrind", "--collect-atstart=no", f"--toggle-collect=*{speed['example']}::window*",
                 f"--callgrind-out-file={out}", exe, elfs / f"{name}.elf"], log, cwd, env)
        except SpeedError as e:
            raise SpeedError(f"{name}: {e}") from None
        if not (totals := TOTALS.search(out.read_text())):
            raise SpeedError(f"{out}: no totals line")
        ir[name] = int(totals.group(1))
    return {"valgrind": run(["valgrind", "--version"], log).strip(),
            "rustc": run(["rustc", "--version"], log, cwd, env).strip(), "ir": ir}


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
    ir = "".join(f'"{name}" = {count}\n' for name, count in counts["ir"].items())
    return (f"# The speed check's baseline (tools/gate/speed.py), written by `./x speed-baseline`: callgrind's instructions\n"
            f"# in the window of the speed example on each benchmark, with the tools that counted them. A count more\n"
            f"# than {BAND_PERCENT} % above fails the gate; an agreed change rewrites this file in its commit.\n"
            f'valgrind = "{counts["valgrind"]}"\nrustc = "{counts["rustc"]}"\n\n[ir]\n{ir}')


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
            if bad := not_counted(counts["ir"]):
                raise SpeedError(f"{bad}: no instruction counted: the window matched nothing (--toggle-collect)")
            path.write_text(baseline_text(counts))
            print(f"wrote {path.relative_to(ROOT)}")
    except (workspace.WorkspaceError, SpeedError, OSError) as e:
        sys.exit(f"speed: {e}")


if __name__ == "__main__":
    main(sys.argv[1:])
