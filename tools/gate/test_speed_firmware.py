"""Oracle tests of the speed checks, the firmware check, `./x perf-baseline`, and `./x mutants` natively (feature 3,
task 6; specs/planned/process-tooling/gate-tiers.md: "Concepts", the runner and board protocol; "The checks by tier":
firmware runs, speed, cache misses and wall clock A/B, mutation testing; "Other fixes": the corpus key; the
Mechanisms rows of the speed baseline and of `./x mutants`). The generated-files check is in test_generated.py.

The interface these tests fix, built against by the implementer:

Check modules (registry modules, test_frame.py): `tools/gate/checks/speed.py` and `tools/gate/checks/firmware.py`
each export `CHECKS`, check objects with `name`, `statement`, and `covers(tier, change)`, which returns
`change.Skip(reason)` (a non-empty reason) or a run callable `run(log) -> (ok, detail)`; `run` writes what it measured
or found to the file `log` (a `pathlib.Path`), and a failing `detail` is one line naming the first failure. Each module
has a global `ROOT`, the repository root (default: the repository it lies in); `covers` and `run` read it and the
workspace data under it (`workspace.discover(ROOT)`, `workspace.load(ROOT, dir)`) when they're called, so tests patch
it. The checks read the change's `paths`, `docs`, `plans`, and `base` (the full commit id of the base) only. The
touched crates of a workspace are `change.crates_of(ws, change.paths)`; a workspace is touched when that's non-empty.

Every cargo build of these checks and of `./x perf-baseline` runs in the directory of the workspace that owns the
package, as `cargo build --profile <profile> -p <package> --example <example>` (a perf runner) or `... --bin <bin>` (a
board binary), with an explicit target directory (`CARGO_TARGET_DIR` or `--target-dir`); the binary is
`<target>/<profile>/examples/<example>` or `<target>/<profile>/<bin>`. Programs come from PATH (`cargo`, `valgrind`).

Perf runner data (`perf-runners.<runner>` of a workspace): `crates`, `package`, `example`, `profile`. A runner
answers `--list` with `<workload>\t<elements>[\tlockstep]` lines and runs `--workload W --iters N`
(`cgprofile.PERF_ITERS`); workload names are unique across all runners.

The speed baseline, `ROOT / cgprofile.BASELINE` (`tools/gate/perf-baseline.json`), is
`{"valgrind": "<version>", "figures": {<runner>: {<figure>: <Ir per iteration>}}}`: the version is what
`valgrind --version` prints without its `valgrind-` prefix (`valgrind-3.22.0` gives `3.22.0`), and the figures are keyed
by the runner's name in the workspace data, then by figure (`cgprofile`'s figure names: the workload, or
`<workload>:main` and `<workload>:worker`).

`checks/speed.py`, `CHECKS` in this order, all of statement 5:
| name | task | feature | milestone |
|---|---|---|---|
| `speed` | callgrind on the runners whose `crates` meet the touched crates of their workspace; each figure of those runners compared with its baseline figure by `cgprofile.compare` (2 %); the baseline figures of runners not measured are not compared; no runner: `Skip` | every runner of every touched workspace, as at the task tier; none: `Skip` | every runner, against the targets file (below); without one: `Skip` whose reason names "targets" |
| `cache-misses` | `Skip` | cachegrind (`valgrind --tool=cachegrind --cache-sim=yes --cachegrind-out-file=<file>`) on each workload of the runners `speed` measures at this tier; reported in the log, one line per workload naming it, never compared: it passes unless a build or run fails | the same, on every runner |
| `wall-clock` | `Skip` | `Skip` | the A/B: every runner built twice, from HEAD's tree in ROOT and from `change.base` in a temporary worktree of its own (`git worktree add`, outside the tree under test), each build with its own target directory; each workload of each runner runs several times per binary (not under valgrind), the runs of base and HEAD interleaved; reported in the log, one line per workload naming it; it passes unless a build or run fails. The worktree and its target directory are removed after, and ROOT's HEAD, index, and files are as before |
- Before it compares, `speed` reads `valgrind --version`; a baseline whose `valgrind` differs from it, or a baseline
  without the key (the flat format of before), fails with a detail that holds `recapture`, the baseline's version
  (when it has one), and the installed one.
- The targets file of the milestone tier: the milestone's files are `change.plans` (`--plan`); a line
  `Targets: <path>` in one of them (read like oracle.py's `Plan:` lines: outside code blocks, the path may be in
  backticks) names a JSON file relative to ROOT, `{"figures": {<runner>: {<figure>: <highest Ir per iteration>}}}`.
  A figure over its target fails, naming the figure; a target figure that wasn't measured fails, naming it; a
  measured figure without a target is listed only. A named file that doesn't exist fails, naming the path.
- The skip reasons where the table says `Skip` for want of a runner: when no workspace has a perf runner, `speed`,
  `cache-misses`, and `wall-clock` give `Skip("no perf runner")` at every tier where they would otherwise run (also at
  the milestone tier, before the targets file is read); when runners exist but the tier selects none, `speed` and
  `cache-misses` give `Skip("no runner touched")`.
- A runner that doesn't build fails `speed`, naming the runner's example.

`./x perf-baseline` runs natively: `x`'s command calls `cgprofile.main(["--write-baseline"])` in its own process,
never the container (`run_in_env`, `run_in_env_code`). `cgprofile.main(["--write-baseline"])` measures every runner of
every workspace under `cgprofile.ROOT` twice and, when the runs agree, writes `ROOT / BASELINE` in the format above;
its scratch files go under `cgprofile.OUT_ROOT`.

`checks/firmware.py`, `CHECKS` with one check `firmware`, statement 3:
- task: `Skip`; feature: the cases whose `crates` meet the touched crates of their workspace, plus every case with
  `boot = true` of every workspace; milestone: every case of every workspace. No case: `Skip`.
- The corpus: the check runs `ROOT/corpus/build.py --keys` (a Python script; by `sys.executable` or as an executable)
  with cwd ROOT and the environment variables `SIM_ENV_IMAGE`, the image name `x`'s `image()` gives for the tree ROOT
  (`localhost/sim-env:` and the tag over `x.ENV_FILES` read under ROOT), and `CORPUS_CACHE`, the native cache
  `~/.cache/sim-dev/cache` (`pathlib.Path.home()` when the check runs; `corpus/build.py` keeps the corpora in its
  `corpus/` directory, where the container's `/cache/corpus` entries are). Each output line `<suite>\t<dir>` names the
  corpus directory of a suite; a suite is built when `<dir>/manifest.json` exists. When a suite the selected cases
  need is missing, the check first runs `ROOT/x corpus` (its first argument `corpus`) with cwd ROOT, then reads the
  keys again; a suite still missing fails, with a detail naming `corpus`.
- Case data (`boards.<board crate>.cases.<case>`): every case has `kind`, `crates`, `boot`, `bin` (a binary of the
  board crate), and `profile`; the binary is built as above, `-p <board crate> --bin <bin>`.
  - `l4`: `suite`, `test` (the manifest test name), `budget`, and optional `pins` (`port`, `outputs`, `toggling`,
    `period-ms`, `alternate-ms`) and `min-mhz`: run by `l4.run_cases` (the board protocol: `--for`, `--stats`,
    `--gpio`, and the `SIM-GPIO`, `SIM-CORE`, and stats lines).
  - `verify`: `suite`, `budget`, and optional `tests` (manifest test names; absent: every test of the suite): each
    image runs as `<binary> --for=<budget> --stats <elf>`; an exit status other than 0 fails, naming the test.
  - `load`: optional `suites` (absent: every suite of the keys): the binary runs once with every ELF path of those
    corpora as arguments and prints one JSON line per path, `{"path": <path>, "image": {"entry": int, "segments":
    [{"paddr": int, "filesz": int, "size": int}]}}` or `{"path": <path>, "error": <text>}` (today's `load-elf`); a
    path whose line is an error or whose image differs from the one its manifest entry describes (the rule of
    today's `gate.expected_image`) fails, naming the ELF.
- Every selected case runs, also after one fails; the detail names the first failure.

`./x mutants` runs natively: `x`'s command calls `mutants.main(<the arguments after "mutants">)` in its own process,
never the container, and exits with its code. `mutants.py` takes `cargo-mutants` from `~/.cache/sim-dev/bin`
(`pathlib.Path.home()` when the run starts; `./x tools` installs it there) and runs it with that directory first on
PATH; without it the run refuses with one line `mutants: ...` that names `./x tools`. A group is in scope when one of
its crates is in `change.crates_of(ws, paths)` of its workspace, for the paths of the item's diff: the owner of a path
is the crate with the longest manifest directory holding it, and the crates that depend on a touched crate are
touched too.

Tests run on temporary git repositories holding a copy of testdata/speed-firmware/ (two workspaces: the root with
four crates, two perf runners, four cases, and two generators; fw/ with one crate and one runner), with stand-ins for
`cargo`, `valgrind`, the runners and boards they build, `corpus/build.py`, and `x corpus`, each a script that records
its call; no real build, valgrind, or firmware runs. HOME is a temporary directory.
"""
import contextlib, hashlib, importlib.machinery, importlib.util, io, json, os, pathlib, shutil, subprocess, sys
import tempfile, types, unittest
from unittest import mock

import cgprofile
import mutants
import test_mutants as tm

HERE = pathlib.Path(__file__).resolve().parent
REPO = HERE.parents[1]
FIXTURE = HERE / "testdata/speed-firmware"
CHECKS = HERE / "checks"

WORKLOADS = {"core_runner": ["core/a", "core/b"], "app_runner": ["app/step"], "fw_runner": ["fw/loop"]}
IR = {"core/a": 1000, "core/b": 2000, "app/step": 3000, "fw/loop": 500}  # Ir per iteration of each workload
FIGURES = {"core-bench": {"core/a": 1000.0, "core/b": 2000.0}, "app-bench": {"app/step": 3000.0},
           "fw-bench": {"fw/loop": 500.0}}
EXAMPLES = {"core-bench": "core_runner", "app-bench": "app_runner", "fw-bench": "fw_runner"}
VALGRIND = "3.22.0"

# The stand-ins. Each is a Python script whose first lines name the interpreter of this test run and CFG, the JSON
# file of the test's configuration; each appends one JSON line per call to cfg["calls"].
FAKE_CARGO = r'''
import json, os, pathlib, subprocess, sys
cfg = json.loads(pathlib.Path(CFG).read_text())
argv = sys.argv[1:]
def values(flag):
    return [argv[i + 1] for i, a in enumerate(argv) if a == flag and i + 1 < len(argv)]
target = (values("--target-dir") or [os.environ.get("CARGO_TARGET_DIR", "")])[0]
commit = subprocess.run(["git", "rev-parse", "HEAD"], capture_output=True, text=True).stdout.strip()
with open(cfg["calls"], "a") as f:
    f.write(json.dumps({"tool": "cargo", "argv": argv, "cwd": os.getcwd(), "target": target, "commit": commit}) + "\n")
if argv[:1] != ["build"]:
    sys.exit("fake cargo: only `cargo build` is faked")
if not target:
    sys.exit("fake cargo: no target directory (CARGO_TARGET_DIR or --target-dir)")
if set(values("-p") + values("--package")) & set(cfg["broken"]):
    print("error: could not compile", file=sys.stderr)
    sys.exit(101)
profile = (values("--profile") or ["release" if "--release" in argv else "debug"])[0]
out = pathlib.Path(os.getcwd(), target) / profile
built = [(out / "examples" / e, "runner", e) for e in values("--example")] + [(out / b, "bin", b) for b in values("--bin")]
for path, kind, name in built:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(f'#!/bin/sh\nexec "{sys.executable}" -I "{cfg["fake_bin"]}" {kind} {name} {commit} "$@"\n')
    path.chmod(0o755)
'''
# What the fake cargo builds: a runner (`runner <example>`) or a board binary (`bin <bin>`), remembering the commit of
# the tree it was built from.
FAKE_BIN = r'''
import json, os, pathlib, sys
cfg = json.loads(pathlib.Path(CFG).read_text())
kind, name, commit, *args = sys.argv[1:]
with open(cfg["calls"], "a") as f:
    f.write(json.dumps({"tool": name, "kind": kind, "commit": commit, "args": args,
                        "under_valgrind": os.environ.get("FAKE_UNDER_VALGRIND") == "1"}) + "\n")
if kind == "runner":
    if args == ["--list"]:
        for w in cfg["workloads"][name]:
            print(f"{w}\t1")
    sys.exit(0)
if any(a.startswith("--for=") for a in args):
    run = cfg["boards"].get(pathlib.Path(args[-1]).name, {})
    sys.stdout.write(run.get("stdout", ""))
    sys.stderr.write(run.get("stderr", ""))
    sys.exit(run.get("code", 0))
code = 0
for p in args:
    line = cfg["load"].get(pathlib.Path(p).name, {"error": "no such image"})
    code |= "error" in line
    print(json.dumps({"path": p, **line}))
sys.exit(code)
'''
FAKE_VALGRIND = r'''
import json, os, pathlib, subprocess, sys
cfg = json.loads(pathlib.Path(CFG).read_text())
argv = sys.argv[1:]
if argv == ["--version"]:
    print("valgrind-" + cfg["valgrind"])
    sys.exit(0)
n = next(i for i, a in enumerate(argv) if not a.startswith("--"))
opts, prog = argv[:n], argv[n:]
with open(cfg["calls"], "a") as f:
    f.write(json.dumps({"tool": "valgrind", "opts": opts, "prog": prog}) + "\n")
opt = dict(o[2:].split("=", 1) for o in opts if "=" in o)
code = subprocess.run(prog, env={**os.environ, "FAKE_UNDER_VALGRIND": "1"}).returncode
if code:
    sys.exit(code)
workload, iters = prog[prog.index("--workload") + 1], int(prog[prog.index("--iters") + 1])
if opt.get("tool") == "callgrind":
    pathlib.Path(opt["callgrind-out-file"]).write_text(
        f"events: Ir\ntotals: {int(cfg['ir'][workload] * iters + 5000)}\n")
elif opt.get("tool") == "cachegrind":
    pathlib.Path(opt["cachegrind-out-file"]).write_text(
        "events: Ir I1mr ILmr Dr D1mr DLmr Dw D1mw DLmw\nsummary: 900000 12 3 400000 7000 50 200000 900 40\n")
else:
    sys.exit("fake valgrind: unknown tool")
'''
# corpus/build.py of the temporary repository: `--keys` names a directory per suite under CORPUS_CACHE/corpus, keyed by
# SIM_ENV_IMAGE.
FAKE_CORPUS_BUILD = r'''
import hashlib, json, os, pathlib, sys
cfg = json.loads(pathlib.Path(CFG).read_text())
with open(cfg["calls"], "a") as f:
    f.write(json.dumps({"tool": "corpus-build", "argv": sys.argv[1:], "cwd": os.getcwd(),
                        "SIM_ENV_IMAGE": os.environ.get("SIM_ENV_IMAGE"),
                        "CORPUS_CACHE": os.environ.get("CORPUS_CACHE")}) + "\n")
if sys.argv[1:] != ["--keys"]:
    sys.exit("fake corpus/build.py: only --keys")
key = hashlib.sha256(os.environ["SIM_ENV_IMAGE"].encode()).hexdigest()[:12]
for suite in ("alpha", "beta"):
    print(f"{suite}\t{os.environ['CORPUS_CACHE']}/corpus/{suite}-{key}")
'''
# x of the temporary repository: `x corpus` puts the corpora the test staged where `--keys` names them.
FAKE_X = r'''
import json, os, pathlib, shutil, sys
cfg = json.loads(pathlib.Path(CFG).read_text())
with open(cfg["calls"], "a") as f:
    f.write(json.dumps({"tool": "x", "argv": sys.argv[1:], "cwd": os.getcwd()}) + "\n")
if sys.argv[1:2] != ["corpus"]:
    sys.exit("fake x: only corpus")
for stage, dest in cfg["corpus_build"].items():
    shutil.copytree(stage, dest)
'''

ENTRY, PADDR = 0x08000101, 0x08000000
IMAGE = {"entry": ENTRY, "segments": [{"paddr": PADDR, "filesz": 16, "size": 32}]}
ONE_LINE = {"harness": "console", "harness_config": {"type": "one_line", "regex": ["Hello"]}, "timeout_s": 10}
SUITES = {"alpha": ["hello", "sum"], "beta": ["blink"]}
BOARDS = {
    "hello.elf": {"stdout": "Hello World\n", "stderr": "SIM-STATS sim_ps=1 cpu_cycles=800000\n"},
    "blink.elf": {"stderr": "SIM-GPIO pin=gpioh.pin[0] level=high at=1.000000ms\nSIM-CORE exception=0 lockup=0\n"
                            "SIM-STATS sim_ps=1 cpu_cycles=1600000\n"},
    "sum.elf": {"stdout": "sum ok\n", "stderr": "SIM-STATS sim_ps=1 cpu_cycles=100\n"},
}


def git(cwd, *args):
    return subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@x", "-c", "commit.gpgsign=false", *args],
                          cwd=cwd, check=True, capture_output=True, text=True, timeout=60).stdout.strip()


def load_x():
    loader = importlib.machinery.SourceFileLoader("x_script", str(REPO / "x"))
    spec = importlib.util.spec_from_loader("x_script", loader)
    module = importlib.util.module_from_spec(spec)
    loader.exec_module(module)
    return module


def load_check_module(name):
    """tools/gate/checks/NAME.py, imported from its path as the registry does."""
    spec = importlib.util.spec_from_file_location(f"gate_checks_{name}", CHECKS / f"{name}.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def a_change(base, paths=(), plans=()):
    paths = tuple(sorted(paths))
    return types.SimpleNamespace(paths=paths, docs=tuple(p for p in paths if p.endswith(".md")), plans=tuple(plans),
                                 base=base)


def script(path, body, cfg):
    """Write the stand-in BODY to PATH, executable, under this test run's interpreter, reading the config CFG."""
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(f"#!{sys.executable} -I\nCFG = {str(cfg)!r}\n{body}")
    path.chmod(0o755)


class FixtureRepo(unittest.TestCase):
    """A temporary git repository with a copy of the fixture, committed once (self.base), then a commit that changes
    crates/sp-app (HEAD); the stand-ins first on PATH and a temporary HOME."""
    MODULE = None  # the check module under test, loaded with its ROOT patched, as self.module

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.tmp = pathlib.Path(tmp.name)
        self.root = self.tmp / "repo"
        shutil.copytree(FIXTURE, self.root)
        self.home = self.tmp / "home"
        self.home.mkdir()
        self.calls_file = self.tmp / "calls.jsonl"
        self.cfg_path = self.tmp / "fake.json"
        self.cfg = {"calls": str(self.calls_file), "fake_bin": str(self.tmp / "fake_bin.py"), "valgrind": VALGRIND,
                    "workloads": WORKLOADS, "ir": dict(IR), "broken": [], "boards": json.loads(json.dumps(BOARDS)),
                    "load": {f"{t}.elf": {"image": IMAGE} for tests in SUITES.values() for t in tests},
                    "corpus_build": {}}
        self.configure()
        bin_dir = self.tmp / "bin"
        script(bin_dir / "cargo", FAKE_CARGO, self.cfg_path)
        script(bin_dir / "valgrind", FAKE_VALGRIND, self.cfg_path)
        script(self.tmp / "fake_bin.py", FAKE_BIN, self.cfg_path)
        script(self.root / "corpus/build.py", FAKE_CORPUS_BUILD, self.cfg_path)
        script(self.root / "x", FAKE_X, self.cfg_path)
        git(self.root, "init", "-q", "-b", "main")
        git(self.root, "add", "-A")
        git(self.root, "commit", "-q", "-m", "base")
        self.base = git(self.root, "rev-parse", "HEAD")
        (self.root / "crates/sp-app/src/lib.rs").write_text("//! A fixture crate, changed.\n")
        git(self.root, "commit", "-q", "-am", "change sp-app")
        self.head = git(self.root, "rev-parse", "HEAD")
        env = mock.patch.dict(os.environ, {"HOME": str(self.home),
                                           "PATH": f"{bin_dir}{os.pathsep}{os.environ['PATH']}"})
        env.start()
        self.addCleanup(env.stop)
        self.log = self.tmp / "check.log"
        if self.MODULE:
            self.module = load_check_module(self.MODULE)
            patch = mock.patch.object(self.module, "ROOT", self.root)
            patch.start()
            self.addCleanup(patch.stop)

    def configure(self, **changes):
        self.cfg.update(changes)
        self.cfg_path.write_text(json.dumps(self.cfg))

    def calls(self, tool=None):
        lines = self.calls_file.read_text().splitlines() if self.calls_file.exists() else []
        return [c for c in map(json.loads, lines) if tool is None or c["tool"] == tool]

    def check(self, name):
        found = [c for c in self.module.CHECKS if c.name == name]
        self.assertEqual(len(found), 1, name)
        return found[0]

    def covers(self, name, tier, paths=(), plans=()):
        return self.check(name).covers(tier, a_change(self.base, paths, plans))

    def run_check(self, name, tier, paths=(), plans=()):
        run = self.covers(name, tier, paths, plans)
        self.assertTrue(callable(run), f"{name} at {tier} on {paths}: {run}")
        return run(self.log)

    def assertSkipped(self, result, reason=None):
        """RESULT is a Skip with a non-empty reason, REASON when given."""
        self.assertFalse(callable(result), result)
        self.assertIsInstance(result.reason, str)
        self.assertTrue(result.reason)
        if reason is not None:
            self.assertEqual(result.reason, reason)


class SpeedCase(FixtureRepo):
    MODULE = "speed"

    def write_baseline(self, figures=FIGURES, version=VALGRIND):
        data = figures if version is None else {"valgrind": version, "figures": figures}
        path = self.root / cgprofile.BASELINE
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(json.dumps(data, indent=1) + "\n")

    def built_examples(self):
        return sorted({a for c in self.calls("cargo") for i, a in enumerate(c["argv"])
                       if i and c["argv"][i - 1] == "--example"})

    def measured(self, tool="callgrind"):
        """The runners (examples) run under valgrind's TOOL."""
        return sorted({pathlib.Path(c["prog"][0]).name for c in self.calls("valgrind")
                       if f"--tool={tool}" in c["opts"]})


class SpeedTest(SpeedCase):
    def test_the_module_exports_speed_cache_misses_and_wall_clock_of_statement_5(self):
        self.assertEqual([(c.name, c.statement) for c in self.module.CHECKS],
                         [("speed", 5), ("cache-misses", 5), ("wall-clock", 5)])

    def test_task_measures_only_the_runners_whose_crates_the_change_touches(self):
        self.write_baseline()
        ok, detail = self.run_check("speed", "task", ["crates/sp-app/src/lib.rs"])
        self.assertTrue(ok, detail)
        self.assertEqual(self.built_examples(), ["app_runner"])
        self.assertEqual(self.measured(), ["app_runner"])
        self.assertIn("app/step", self.log.read_text())

    def test_task_a_shared_crate_measures_every_runner_of_its_dependents_in_its_workspace(self):
        self.write_baseline()
        ok, detail = self.run_check("speed", "task", ["crates/sp-core/src/lib.rs"])
        self.assertTrue(ok, detail)
        self.assertEqual(self.measured(), ["app_runner", "core_runner"])

    def test_task_without_a_touched_runner_is_skipped(self):
        for paths in (["README.md"], ["crates/sp-lone/src/lib.rs"], ["crates/sp-board/src/lib.rs"]):
            with self.subTest(paths=paths):
                self.assertSkipped(self.covers("speed", "task", paths), "no runner touched")
        self.assertEqual(self.calls(), [])

    def test_feature_measures_every_runner_of_the_touched_workspaces(self):
        self.write_baseline()
        ok, detail = self.run_check("speed", "feature", ["fw/fw-a/src/lib.rs"])
        self.assertTrue(ok, detail)
        self.assertEqual(self.measured(), ["fw_runner"])
        self.calls_file.unlink()
        ok, detail = self.run_check("speed", "feature", ["crates/sp-lone/src/lib.rs"])
        self.assertTrue(ok, detail)
        self.assertEqual(self.measured(), ["app_runner", "core_runner"])

    def test_feature_without_a_touched_workspace_is_skipped(self):
        self.assertSkipped(self.covers("speed", "feature", ["README.md", "specs/x.md"]), "no runner touched")

    def test_a_figure_more_than_2_percent_over_its_baseline_fails_naming_it(self):
        self.write_baseline()
        self.configure(ir={**IR, "app/step": 3060})
        ok, detail = self.run_check("speed", "task", ["crates/sp-app/src/lib.rs"])
        self.assertTrue(ok, detail)
        self.configure(ir={**IR, "app/step": 3070})
        ok, detail = self.run_check("speed", "task", ["crates/sp-app/src/lib.rs"])
        self.assertFalse(ok)
        self.assertIn("app/step", detail)
        self.assertNotIn("\n", detail)

    def test_a_measured_figure_without_its_baseline_fails(self):
        self.write_baseline({**FIGURES, "app-bench": {}})
        ok, detail = self.run_check("speed", "task", ["crates/sp-app/src/lib.rs"])
        self.assertFalse(ok)
        self.assertIn("app/step", detail)

    def test_a_baseline_of_another_valgrind_version_fails_recapture(self):
        self.write_baseline(version="3.21.0")
        ok, detail = self.run_check("speed", "task", ["crates/sp-app/src/lib.rs"])
        self.assertFalse(ok)
        for word in ("recapture", "3.21.0", VALGRIND):
            self.assertIn(word, detail)
        flat = {figure: ir for figures in FIGURES.values() for figure, ir in figures.items()}
        self.write_baseline(flat, version=None)
        ok, detail = self.run_check("speed", "task", ["crates/sp-app/src/lib.rs"])
        self.assertFalse(ok)
        self.assertIn("recapture", detail)

    def test_a_runner_that_does_not_build_fails_naming_it(self):
        self.write_baseline()
        self.configure(broken=["sp-app"])
        ok, detail = self.run_check("speed", "task", ["crates/sp-app/src/lib.rs"])
        self.assertFalse(ok)
        self.assertIn("app_runner", detail)

    def test_each_runner_builds_in_its_workspace_in_its_profile_with_a_target_directory(self):
        self.write_baseline()
        ok, detail = self.run_check("speed", "feature", ["fw/fw-a/src/lib.rs", "crates/sp-app/src/lib.rs"])
        self.assertTrue(ok, detail)
        builds = {c["argv"][c["argv"].index("--example") + 1]: c for c in self.calls("cargo")}
        self.assertEqual(sorted(builds), ["app_runner", "core_runner", "fw_runner"])
        for example, package, cwd in (("fw_runner", "fw-a", self.root / "fw"), ("app_runner", "sp-app", self.root)):
            argv = builds[example]["argv"]
            self.assertEqual(pathlib.Path(builds[example]["cwd"]).resolve(), cwd.resolve())
            self.assertEqual(argv[argv.index("--profile") + 1], "gate")
            self.assertIn(package, [argv[i + 1] for i, a in enumerate(argv) if a in ("-p", "--package")])
            self.assertTrue(builds[example]["target"])

    def test_milestone_without_a_targets_file_is_skipped(self):
        self.write_baseline()
        (self.root / "specs").mkdir(exist_ok=True)
        (self.root / "specs/milestone.md").write_text("# M\n\nPlan: specs/plan.md\n")
        result = self.covers("speed", "milestone", ["crates/sp-app/src/lib.rs"], ["specs/milestone.md"])
        self.assertSkipped(result)
        self.assertIn("targets", result.reason)


class TargetsTest(SpeedCase):
    TARGETS = {"core-bench": {"core/a": 1100, "core/b": 2000}, "app-bench": {"app/step": 3500},
               "fw-bench": {"fw/loop": 500}}

    def milestone(self, targets):
        (self.root / "specs/milestone.md").write_text("# M\n\nPlan: specs/plan.md\n\nTargets: `specs/targets.json`\n")
        if targets is not None:
            (self.root / "specs/targets.json").write_text(json.dumps({"figures": targets}))
        return self.run_check("speed", "milestone", ["README.md"], ["specs/milestone.md"])

    def test_every_runner_is_measured_and_meets_its_targets(self):
        ok, detail = self.milestone(self.TARGETS)
        self.assertTrue(ok, detail)
        self.assertEqual(self.measured(), ["app_runner", "core_runner", "fw_runner"])

    def test_a_figure_over_its_target_fails_naming_it(self):
        self.configure(ir={**IR, "core/a": 1101})
        ok, detail = self.milestone(self.TARGETS)
        self.assertFalse(ok)
        self.assertIn("core/a", detail)

    def test_a_target_figure_that_was_not_measured_fails_naming_it(self):
        ok, detail = self.milestone({**self.TARGETS, "fw-bench": {"fw/loop": 500, "fw/gone": 10}})
        self.assertFalse(ok)
        self.assertIn("fw/gone", detail)

    def test_a_measured_figure_without_a_target_is_only_listed(self):
        ok, detail = self.milestone({**self.TARGETS, "core-bench": {"core/a": 1100}})
        self.assertTrue(ok, detail)
        self.assertIn("core/b", self.log.read_text())

    def test_a_named_targets_file_that_does_not_exist_fails_naming_it(self):
        ok, detail = self.milestone(None)
        self.assertFalse(ok)
        self.assertIn("specs/targets.json", detail)


class CacheMissesTest(SpeedCase):
    def test_task_is_skipped(self):
        self.assertSkipped(self.covers("cache-misses", "task", ["crates/sp-core/src/lib.rs"]))

    def test_feature_reports_cachegrind_of_the_runners_of_the_touched_workspaces(self):
        ok, detail = self.run_check("cache-misses", "feature", ["crates/sp-app/src/lib.rs"])
        self.assertTrue(ok, detail)
        self.assertEqual(self.measured("cachegrind"), ["app_runner", "core_runner"])
        for call in self.calls("valgrind"):
            self.assertIn("--cache-sim=yes", call["opts"])
            self.assertTrue(any(o.startswith("--cachegrind-out-file=") for o in call["opts"]), call)
        text = self.log.read_text()
        for workload in ("core/a", "core/b", "app/step"):
            self.assertIn(workload, text)

    def test_milestone_reports_every_runner(self):
        ok, detail = self.run_check("cache-misses", "milestone", ["README.md"], ["specs/milestone.md"])
        self.assertTrue(ok, detail)
        self.assertEqual(self.measured("cachegrind"), ["app_runner", "core_runner", "fw_runner"])

    def test_feature_without_a_touched_workspace_is_skipped(self):
        self.assertSkipped(self.covers("cache-misses", "feature", ["README.md"]), "no runner touched")


class WallClockTest(SpeedCase):
    def test_task_and_feature_are_skipped(self):
        for tier in ("task", "feature"):
            with self.subTest(tier=tier):
                self.assertSkipped(self.covers("wall-clock", tier, ["crates/sp-core/src/lib.rs"]))

    def run_ab(self):
        before = (git(self.root, "rev-parse", "HEAD"), git(self.root, "status", "--porcelain", "--untracked-files=all"))
        ok, detail = self.run_check("wall-clock", "milestone", ["crates/sp-app/src/lib.rs"], ["specs/milestone.md"])
        self.assertTrue(ok, detail)
        after = (git(self.root, "rev-parse", "HEAD"), git(self.root, "status", "--porcelain", "--untracked-files=all"))
        self.assertEqual(after, before)
        return self.calls("cargo")

    def test_milestone_builds_the_base_in_a_worktree_of_its_own_with_its_own_target_and_removes_both(self):
        builds = self.run_ab()
        base = [c for c in builds if c["commit"] == self.base]
        head = [c for c in builds if c["commit"] == self.head]
        self.assertEqual(len(base) + len(head), len(builds))
        for side in (base, head):
            self.assertEqual(sorted(c["argv"][c["argv"].index("--example") + 1] for c in side),
                             ["app_runner", "core_runner", "fw_runner"])
        roots = {self.root.resolve(), (self.root / "fw").resolve()}
        head_targets = {pathlib.Path(c["cwd"], c["target"]).resolve() for c in head}
        for c in head:
            self.assertIn(pathlib.Path(c["cwd"]).resolve(), roots)
        for c in base:
            cwd = pathlib.Path(c["cwd"])
            self.assertNotIn(cwd.resolve(), roots)
            self.assertFalse(cwd.resolve().is_relative_to(self.root.resolve()) and not
                             cwd.resolve().is_relative_to((self.root / "target").resolve()), cwd)
            target = pathlib.Path(c["cwd"], c["target"])
            self.assertNotIn(target, head_targets)
            self.assertFalse(cwd.exists(), f"the base worktree {cwd} is left")
            self.assertFalse(target.exists(), f"the base target {target} is left")
        listed = [line for line in git(self.root, "worktree", "list", "--porcelain").splitlines()
                  if line.startswith("worktree ")]
        self.assertEqual(len(listed), 1, listed)

    def test_milestone_interleaves_the_runs_of_base_and_head(self):
        self.run_ab()
        runs = [c for c in self.calls() if c.get("kind") == "runner" and c["args"] != ["--list"]]
        self.assertFalse(any(c["under_valgrind"] for c in runs))
        by_workload = {}
        for c in runs:
            by_workload.setdefault(c["args"][c["args"].index("--workload") + 1], []).append(c["commit"])
        self.assertEqual(sorted(by_workload), sorted(IR))
        for workload, commits in by_workload.items():
            with self.subTest(workload=workload):
                self.assertGreaterEqual(commits.count(self.base), 2)
                self.assertGreaterEqual(commits.count(self.head), 2)
                self.assertEqual(commits.count(self.base) + commits.count(self.head), len(commits))
                for side, other in ((self.base, self.head), (self.head, self.base)):
                    first, last = commits.index(side), len(commits) - 1 - commits[::-1].index(side)
                    self.assertIn(other, commits[first:last], f"{workload}: no run of the other side between "
                                                              f"the first and last run of one side: {commits}")
        text = self.log.read_text()
        for workload in IR:
            self.assertIn(workload, text)


class NoRunnerTest(SpeedCase):
    """The fixture with every perf runner table taken out of both workspaces, committed; a milestone file with a
    targets line, so the milestone tier's skip doesn't come from a missing targets file."""

    def setUp(self):
        super().setUp()
        for manifest in (self.root / "Cargo.toml", self.root / "fw/Cargo.toml"):
            chunks = manifest.read_text().split("\n\n")
            manifest.write_text("\n\n".join(c for c in chunks
                                            if not c.startswith("[workspace.metadata.gate.perf-runners.")))
        (self.root / "specs/milestone.md").write_text("# M\n\nPlan: specs/plan.md\n\nTargets: `specs/targets.json`\n")
        (self.root / "specs/targets.json").write_text(json.dumps({"figures": {}}))
        git(self.root, "add", "-A")
        git(self.root, "commit", "-q", "-m", "no perf runner")
        self.write_baseline({})

    def test_every_speed_check_skips_with_no_perf_runner_at_every_tier_it_runs(self):
        for name, tier in (("speed", "task"), ("speed", "feature"), ("speed", "milestone"),
                           ("cache-misses", "feature"), ("cache-misses", "milestone"), ("wall-clock", "milestone")):
            for paths in (["crates/sp-app/src/lib.rs", "fw/fw-a/src/lib.rs"], ["README.md"]):
                with self.subTest(check=name, tier=tier, paths=paths):
                    self.assertSkipped(self.covers(name, tier, paths, ["specs/milestone.md"]), "no perf runner")
        self.assertEqual(self.calls(), [])


class PerfBaselineTest(FixtureRepo):
    def capture(self):
        with mock.patch.object(cgprofile, "ROOT", self.root), \
                mock.patch.object(cgprofile, "OUT_ROOT", self.root / "target/profile"), \
                mock.patch("builtins.print"):
            cgprofile.main(["--write-baseline"])
        return json.loads((self.root / cgprofile.BASELINE).read_text())

    def test_the_baseline_holds_the_valgrind_version_and_every_runner_s_figures_by_runner(self):
        self.assertEqual(self.capture(), {"valgrind": VALGRIND, "figures": FIGURES})

    def test_every_workload_is_measured_twice_at_both_iteration_counts(self):
        self.capture()
        runs = [c for c in self.calls("valgrind") if "--tool=callgrind" in c["opts"]]
        counted = {}
        for c in runs:
            prog = c["prog"]
            key = (prog[prog.index("--workload") + 1], int(prog[prog.index("--iters") + 1]))
            counted[key] = counted.get(key, 0) + 1
        self.assertEqual(counted, {(w, n): 2 for w in IR for n in cgprofile.PERF_ITERS})


class NativeCommandsTest(unittest.TestCase):
    """`./x perf-baseline` and `./x mutants` in this process, never in the container."""

    def setUp(self):
        self.x = load_x()
        for name in ("run_in_env", "run_in_env_code", "ensure_image"):
            patch = mock.patch.object(self.x, name, side_effect=AssertionError(f"{name}: the container"))
            patch.start()
            self.addCleanup(patch.stop)

    def x_main(self, *argv):
        with mock.patch.object(sys, "argv", ["x", *argv]):
            try:
                self.x.main()
            except SystemExit as e:
                return e.code
        return None

    def test_perf_baseline_runs_cgprofile_natively(self):
        with mock.patch.object(cgprofile, "main", return_value=None) as main:
            self.assertIn(self.x_main("perf-baseline"), (None, 0))
        main.assert_called_once()
        self.assertEqual(main.call_args.args[0], ["--write-baseline"])

    def test_mutants_runs_mutants_natively_and_exits_with_its_code(self):
        with mock.patch.object(mutants, "main", return_value=3) as main, mock.patch.object(mutants, "sweep"):
            self.assertEqual(self.x_main("mutants", "--base", "start"), 3)
        main.assert_called_once()
        self.assertEqual(main.call_args.args[0], ["--base", "start"])


class MutantsTest(unittest.TestCase):
    """`./x mutants` on the RUSTFX item of test_mutants.py, with its stand-in for cargo-mutants."""

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.tmp = pathlib.Path(tmp.name)
        self.repo = tm.make_item(self.tmp)
        self.home = self.tmp / "home"
        self.native = self.home / ".cache/sim-dev/bin"
        self.native.mkdir(parents=True)
        fake = self.tmp / "fake-cargo-mutants"
        fake.write_text(f"#!{sys.executable}\n" + tm.FAKE.split("\n", 1)[1])
        fake.chmod(0o755)
        self.paths = self.tmp / "paths.txt"
        (self.native / mutants.TOOL).write_text(f'#!/bin/sh\nprintf "%s\\n" "$PATH" >> "{self.paths}"\n'
                                                f'exec "{fake}" "$@"\n')
        (self.native / mutants.TOOL).chmod(0o755)
        self.calls = self.tmp / "calls.jsonl"
        recorded = tm.RECORDED
        self.cfg = {"calls": str(self.calls), "list": json.loads((recorded / "rustfx-list.json").read_text()),
                    "outcomes": json.loads((recorded / "rustfx-outcomes.json").read_text())}
        (self.tmp / "fake.json").write_text(json.dumps(self.cfg))
        path = os.pathsep.join(d for d in os.environ["PATH"].split(os.pathsep)
                               if not (pathlib.Path(d) / mutants.TOOL).exists())
        env = mock.patch.dict(os.environ, {"HOME": str(self.home), "PATH": path,
                                           "FAKE_MUTANTS": str(self.tmp / "fake.json")})
        env.start()
        self.addCleanup(env.stop)

    def listed_packages(self):
        calls = [json.loads(line) for line in self.calls.read_text().splitlines()] if self.calls.exists() else []
        return [[c["argv"][i + 1] for i, a in enumerate(c["argv"]) if a == "--package"]
                for c in calls if "--list" in c["argv"]]

    def add_group(self, name, crates):
        manifest = self.repo / "Cargo.toml"
        manifest.write_text(manifest.read_text() + f"\n[workspace.metadata.gate.mutant-groups.{name}]\n"
                            f"crates = {json.dumps(crates)}\ntest-packages = {json.dumps(crates)}\n")

    def test_cargo_mutants_comes_from_the_native_tools_which_lead_path(self):
        code, out, err = tm.run_main(self.repo, "--base", "start")
        self.assertEqual(code, 0, err)
        paths = self.paths.read_text().splitlines()
        self.assertTrue(paths)
        for path in paths:
            self.assertEqual(pathlib.Path(path.split(os.pathsep)[0]), self.native)

    def test_without_the_native_tool_the_run_refuses_naming_x_tools(self):
        (self.native / mutants.TOOL).unlink()
        code, out, err = tm.run_main(self.repo, "--base", "start")
        self.assertEqual((code, out, len(err)), (1, [], 1))
        self.assertTrue(err[0].startswith("mutants: "), err)
        self.assertIn("./x tools", err[0])

    def test_a_crate_nested_in_another_s_directory_owns_its_paths(self):
        manifest = self.repo / "Cargo.toml"
        manifest.write_text(manifest.read_text().replace('members = ["fx-periph", "fx-board", "fx-engine"]',
                                                         'members = ["fx-periph", "fx-board", "fx-engine", '
                                                         '"fx-periph/inner"]'))
        inner = self.repo / "fx-periph/inner"
        (inner / "src").mkdir(parents=True)
        (inner / "Cargo.toml").write_text('[package]\nname = "fx-inner"\nversion.workspace = true\n'
                                          'edition.workspace = true\npublish.workspace = true\n')
        (inner / "src/lib.rs").write_text("//! Inner.\n")
        self.add_group("inner", ["fx-inner"])
        tm.commit_all(self.repo, "a nested crate in its own group")
        tm.git(self.repo, "tag", "-f", "start", "HEAD")
        (inner / "src/lib.rs").write_text("//! Inner.\n\n/// One.\npub fn one() -> u32 {\n    1\n}\n")
        tm.commit_all(self.repo, "change the nested crate")
        code, out, err = tm.run_main(self.repo, "--base", "start")
        self.assertEqual(code, 0, err)
        self.assertEqual(self.listed_packages(), [["fx-inner"]])

    def test_the_group_of_a_crate_that_depends_on_a_changed_crate_is_in_scope(self):
        item = tm.git(self.repo, "rev-parse", "HEAD").strip()
        tm.git(self.repo, "checkout", "-q", "--detach", "start")
        self.add_group("boards", ["fx-board"])
        start = tm.commit_all(self.repo, "fx-board, which depends on fx-periph, in a group")
        tm.git(self.repo, "cherry-pick", item)
        tm.git(self.repo, "branch", "-f", "main", "HEAD")
        tm.git(self.repo, "checkout", "-q", "main")
        tm.git(self.repo, "tag", "-f", "start", start)
        code, out, err = tm.run_main(self.repo, "--base", "start")
        self.assertEqual(code, 0, err)
        self.assertEqual(sorted(self.listed_packages()), [["fx-board"], ["fx-periph"]])


class FirmwareCase(FixtureRepo):
    MODULE = "firmware"

    def setUp(self):
        super().setUp()
        x = load_x()
        with mock.patch.object(x, "ROOT", self.root):
            self.image = x.image()
        self.cache = self.home / ".cache/sim-dev/cache"
        key = hashlib.sha256(self.image.encode()).hexdigest()[:12]
        self.corpora = {suite: self.cache / "corpus" / f"{suite}-{key}" for suite in SUITES}

    def write_corpora(self, where=None):
        """The corpora of SUITES, each with its manifest and ELF files, in the directories WHERE gives by suite (by
        default where the keys name them)."""
        for suite, tests in SUITES.items():
            d = (where or self.corpora)[suite]
            d.mkdir(parents=True)
            entries = []
            for name in tests:
                (d / f"{name}.elf").write_bytes(b"\x7fELF" + name.encode())
                entries.append({"name": name, "elf": f"{name}.elf", "pass_fail": ONE_LINE, "entry": hex(ENTRY),
                                "load_segments": [{"paddr": hex(PADDR), "vaddr": hex(PADDR), "filesz": 16,
                                                   "memsz": 32}]})
            (d / "manifest.json").write_text(json.dumps({"suite": suite, "tests": entries}))

    def board_runs(self):
        """The ELF names the board binaries ran, sorted."""
        return sorted(pathlib.Path(c["args"][-1]).name for c in self.calls()
                      if c.get("kind") == "bin" and any(a.startswith("--for=") for a in c["args"]))

    def loads(self):
        return [c for c in self.calls() if c.get("kind") == "bin" and c["tool"] == "load-elf"]


class FirmwareTest(FirmwareCase):
    def test_the_module_exports_firmware_of_statement_3(self):
        self.assertEqual([(c.name, c.statement) for c in self.module.CHECKS], [("firmware", 3)])

    def test_task_is_skipped(self):
        self.assertSkipped(self.covers("firmware", "task", ["crates/sp-core/src/lib.rs"]))

    def test_feature_runs_the_cases_whose_crates_are_touched_and_the_boot_cases(self):
        self.write_corpora()
        ok, detail = self.run_check("firmware", "feature", ["crates/sp-lone/src/lib.rs"])
        self.assertTrue(ok, detail)
        self.assertEqual(self.board_runs(), ["hello.elf", "sum.elf"])
        self.assertEqual(self.loads(), [])

    def test_feature_a_touched_crate_selects_the_cases_of_its_dependents(self):
        self.write_corpora()
        ok, detail = self.run_check("firmware", "feature", ["crates/sp-app/src/lib.rs"])
        self.assertTrue(ok, detail)
        self.assertEqual(self.board_runs(), ["blink.elf", "hello.elf"])
        blink = next(c for c in self.calls() if c.get("kind") == "bin" and c["args"][-1].endswith("blink.elf"))
        self.assertIn("--gpio=gpioh.pin", blink["args"])
        self.assertIn("--for=10ms", blink["args"])

    def test_feature_without_a_touched_case_runs_the_boot_cases(self):
        self.write_corpora()
        ok, detail = self.run_check("firmware", "feature", ["README.md"])
        self.assertTrue(ok, detail)
        self.assertEqual(self.board_runs(), ["hello.elf"])

    def test_milestone_runs_every_case_of_every_kind(self):
        self.write_corpora()
        ok, detail = self.run_check("firmware", "milestone", ["README.md"], ["specs/milestone.md"])
        self.assertTrue(ok, detail)
        self.assertEqual(self.board_runs(), ["blink.elf", "hello.elf", "sum.elf"])
        sum_run = next(c for c in self.calls() if c.get("kind") == "bin" and c["args"][-1].endswith("sum.elf"))
        self.assertEqual(sum_run["args"][:2], ["--for=20ms", "--stats"])
        loads = self.loads()
        self.assertEqual(len(loads), 1)
        self.assertEqual(sorted(pathlib.Path(p).name for p in loads[0]["args"]), ["blink.elf", "hello.elf", "sum.elf"])
        builds = self.calls("cargo")
        self.assertTrue(builds)
        for c in builds:
            argv = c["argv"]
            self.assertEqual(pathlib.Path(c["cwd"]).resolve(), self.root.resolve())
            self.assertEqual(argv[argv.index("--profile") + 1], "gate")
            self.assertIn("sp-board", [argv[i + 1] for i, a in enumerate(argv) if a in ("-p", "--package")])

    def test_the_corpus_key_comes_from_the_tree_s_image_and_the_native_cache(self):
        self.write_corpora()
        ok, detail = self.run_check("firmware", "feature", ["README.md"])
        self.assertTrue(ok, detail)
        keys = self.calls("corpus-build")
        self.assertTrue(keys)
        for c in keys:
            self.assertEqual(c["argv"], ["--keys"])
            self.assertEqual(c["SIM_ENV_IMAGE"], self.image)
            self.assertEqual(pathlib.Path(c["CORPUS_CACHE"]), self.cache)
            self.assertEqual(pathlib.Path(c["cwd"]).resolve(), self.root.resolve())
        self.assertEqual(self.calls("x"), [])

    def test_the_image_follows_the_tree_s_environment_files(self):
        (self.root / "env/versions.toml").write_text('[rust]\nversion = "2.0"\n')
        x = load_x()
        with mock.patch.object(x, "ROOT", self.root):
            image = x.image()
        self.assertNotEqual(image, self.image)
        self.covers("firmware", "feature", ["README.md"])(self.log)
        self.assertEqual({c["SIM_ENV_IMAGE"] for c in self.calls("corpus-build")}, {image})

    def test_a_missing_corpus_is_built_with_x_corpus_first(self):
        stage = {suite: self.tmp / "stage" / suite for suite in SUITES}
        self.write_corpora(stage)
        self.configure(corpus_build={str(stage[s]): str(self.corpora[s]) for s in SUITES})
        ok, detail = self.run_check("firmware", "feature", ["README.md"])
        self.assertTrue(ok, detail)
        built = self.calls("x")
        self.assertEqual(len(built), 1)
        self.assertEqual(built[0]["argv"][:1], ["corpus"])
        self.assertEqual(pathlib.Path(built[0]["cwd"]).resolve(), self.root.resolve())
        self.assertEqual(self.board_runs(), ["hello.elf"])

    def test_a_corpus_still_missing_after_the_build_fails(self):
        ok, detail = self.run_check("firmware", "feature", ["README.md"])
        self.assertFalse(ok)
        self.assertIn("corpus", detail)
        self.assertEqual(len(self.calls("x")), 1)
        self.assertEqual(self.board_runs(), [])

    def test_a_failing_l4_case_fails_naming_it_and_the_other_cases_still_run(self):
        self.write_corpora()
        self.cfg["boards"]["hello.elf"] = {"stdout": "Booting\n"}
        self.configure()
        ok, detail = self.run_check("firmware", "milestone", ["README.md"], ["specs/milestone.md"])
        self.assertFalse(ok)
        self.assertIn("hello", detail)
        self.assertNotIn("\n", detail)
        self.assertEqual(self.board_runs(), ["blink.elf", "hello.elf", "sum.elf"])
        self.assertEqual(len(self.loads()), 1)

    def test_an_l4_case_with_pins_needs_its_clock_and_its_pin(self):
        self.write_corpora()
        self.cfg["boards"]["blink.elf"] = {"stderr": "SIM-CORE exception=0 lockup=0\nSIM-STATS cpu_cycles=1600000\n"}
        self.configure()
        ok, detail = self.run_check("firmware", "feature", ["crates/sp-app/src/lib.rs"])
        self.assertFalse(ok)
        self.assertIn("blink", detail)
        self.assertIn("gpioh.pin[0]", detail)
        self.cfg["boards"]["blink.elf"] = {"stderr": BOARDS["blink.elf"]["stderr"].replace("1600000", "900000")}
        self.configure()
        ok, detail = self.run_check("firmware", "feature", ["crates/sp-app/src/lib.rs"])
        self.assertFalse(ok)
        self.assertIn("MHz", detail)

    def test_a_load_case_compares_each_image_with_its_manifest(self):
        self.write_corpora()
        self.cfg["load"]["sum.elf"] = {"error": "no loadable segment"}
        self.configure()
        ok, detail = self.run_check("firmware", "feature", ["crates/sp-core/src/lib.rs"])
        self.assertFalse(ok)
        self.assertIn("sum.elf", detail)
        self.cfg["load"]["sum.elf"] = {"image": {**IMAGE, "entry": ENTRY + 2}}
        self.configure()
        ok, detail = self.run_check("firmware", "feature", ["crates/sp-core/src/lib.rs"])
        self.assertFalse(ok)
        self.assertIn("sum.elf", detail)

    def test_a_verify_case_fails_on_an_exit_status_other_than_0(self):
        self.write_corpora()
        self.cfg["boards"]["sum.elf"] = {"stdout": "sum wrong\n", "code": 1}
        self.configure()
        ok, detail = self.run_check("firmware", "feature", ["crates/sp-lone/src/lib.rs"])
        self.assertFalse(ok)
        self.assertIn("sum", detail)


if __name__ == "__main__":
    unittest.main()
