"""`./x mutants --base REF`: cargo-mutants over the Rust changed since REF, the input of the diff read of a milestone's
last feature.

For each mutant group of each workspace's data (workspace.py), one run of the cargo-mutants of `./x tools` in the
workspace's directory: `--in-diff` the workspace's `git diff REF` (the working tree against REF), `--package` the
group's crates, `--test-package` its test packages, the unit tests through nextest, with cargo-mutants' own timeouts,
`JOBS` mutants at a time, each in its own copy of the tree with its own target directory, a build that runs past
`BUILD_TIMEOUT` seconds a timeout.
Its output goes to target/mutants/<group>/mutants.out/, its copies of the tree below target/mutants/tmp/. One line per
group: caught, missed, timeout, and unviable counts, and the path of the missed list. Exit 1 when a mutant was missed
or cargo-mutants failed. Standard library only."""
import json, os, pathlib, shutil, subprocess, sys

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools/gate"))
import workspace  # noqa: E402

TOOL = pathlib.Path.home() / ".cache/sim-dev/bin/cargo-mutants"
OUT = ROOT / "target/mutants"
JOBS = 2  # mutants tested at once; a hung build grows about 1 GB a minute, so two bound the memory (handler-tier feature 6)
# A mutant of a loop that a crate's compile-time tables run (sim::desc::tables) never ends its build: the timeout
# makes it a timeout, as a test that never ends is (handler-tier feature 6). Seconds, not a multiple of the base
# build, which a warm target directory makes a few seconds; above a mutant's real build, below a hung one's memory.
BUILD_TIMEOUT = 300
COMPLETED = (0, 2, 3)  # cargo-mutants' exit codes of a completed run: all caught, missed mutants, timeouts
OUTCOMES = {"CaughtMutant": "caught", "MissedMutant": "missed", "Timeout": "timeout", "Unviable": "unviable"}


def verdict(group, code, outcomes, missed_list):
    """(ok, line) of the run of GROUP that exited with CODE and wrote OUTCOMES (its outcomes.json, {} when none)."""
    counts = dict.fromkeys(OUTCOMES.values(), 0)
    for o in outcomes.get("outcomes", []):
        if o.get("summary") in OUTCOMES and o.get("scenario") != "Baseline":
            counts[OUTCOMES[o["summary"]]] += 1
    line = f"{group}: " + ", ".join(f"{n} {kind}" for kind, n in counts.items())
    if code not in COMPLETED:
        return False, f"{line}; cargo-mutants failed with exit {code}"
    if counts["missed"]:
        return False, f"{line}; missed: {missed_list}"
    return True, line


def main(argv):
    if len(argv) != 2 or argv[0] != "--base" or argv[1].startswith("-"):
        print("mutants: usage: ./x mutants --base REF", file=sys.stderr)
        return 1
    if not os.access(TOOL, os.X_OK):
        print(f"mutants: no {TOOL}; ./x tools installs it", file=sys.stderr)
        return 1
    try:
        wss = [workspace.load(ROOT, d) for d in workspace.discover(ROOT)]
    except workspace.WorkspaceError as e:
        print(f"mutants: {e}", file=sys.stderr)
        return 1
    tmp = OUT / "tmp"
    shutil.rmtree(tmp, ignore_errors=True)
    tmp.mkdir(parents=True)
    # cargo-mutants builds in a copy of the tree, where the relative linker of .cargo/config.toml can't be executed;
    # the linker is a host tool, not code under mutation, so the copy uses the source tree's by its absolute path.
    env = {**os.environ, "TMPDIR": str(tmp), "PATH": os.pathsep.join([str(TOOL.parent), os.environ.get("PATH", "")]),
           "CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER": str(ROOT / "tools/linker/cc-mold")}
    ok = True
    for ws in wss:
        cwd = ROOT / ws.dir
        diff = subprocess.run(["git", "diff", "--no-color", "--no-ext-diff", "--relative", argv[1]], cwd=cwd,
                              capture_output=True, text=True, timeout=600)
        if diff.returncode:
            print(f"mutants: git diff {argv[1]} failed: {diff.stderr.strip()}", file=sys.stderr)
            return 1
        for group, spec in ws.mutant_groups.items():
            out = OUT / group
            shutil.rmtree(out, ignore_errors=True)
            out.mkdir(parents=True)
            (out / "diff").write_text(diff.stdout)
            argv_tool = [str(TOOL), "mutants", "--in-diff", str(out / "diff"), "--output", str(out), "--gitignore=true",
                         "--jobs", str(JOBS),
                         "--build-timeout", str(BUILD_TIMEOUT),
                         *(a for c in spec["crates"] for a in ("--package", c)),
                         *(a for c in spec["test_packages"] for a in ("--test-package", c)),
                         "--test-tool", "nextest", "--cargo-test-arg=-E",
                         f"--cargo-test-arg={workspace.unit_filter(ROOT, ws)}"]
            with open(out / "console.log", "w") as log:
                code = subprocess.run(argv_tool, cwd=cwd, env=env,
                                      stdin=subprocess.DEVNULL, stdout=log, stderr=subprocess.STDOUT).returncode
            outcomes_file = out / "mutants.out/outcomes.json"
            outcomes = json.loads(outcomes_file.read_text()) if outcomes_file.is_file() else {}
            group_ok, line = verdict(group, code, outcomes, (out / "mutants.out/missed.txt").relative_to(ROOT))
            ok &= group_ok
            print(line, flush=True)
    shutil.rmtree(tmp, ignore_errors=True)
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
