"""The firmware check of gate statement 3 (specs/planned/process-tooling/gate-tiers.md, "The checks by tier": firmware
runs; "Concepts": the runner and board protocol; "Other fixes": the corpus key): the firmware cases of the workspace
data (`boards.<board crate>.cases`) on the board binaries they name. At the feature tier the cases whose crates the
change touches, plus every `boot` case; at the milestone tier every case.

A case is one of three kinds:
- `l4`: a corpus image on the board binary, judged by l4.py (the console of its manifest entry, or its pin rule and
  clock), within its simulated-time budget;
- `verify`: each image of a suite (or its `tests`) runs `--for=<budget> --stats` and must exit with 0;
- `load`: the board binary loads every ELF of its suites (all suites by default) in one run, one JSON line per ELF,
  and each image must be the one its manifest entry describes (expected_image).

The corpus is keyed by the tree's environment image (x's `image`) and lives in the native cache CORPUS_CACHE; a suite
the cases need that isn't built is built with `x corpus` first."""
import importlib.machinery, importlib.util, json, os, pathlib, subprocess, sys

import cgprofile
import change
import l4
import workspace

REPOSITORY = pathlib.Path(__file__).resolve().parents[3]  # the repository this module lies in
ROOT = REPOSITORY  # the repository checked; covers and run read it when they're called
X_SCRIPT = REPOSITORY / "x"  # the task runner whose `image` keys the corpus
CORPUS_CACHE = ".cache/sim-dev/cache"  # below the home directory: the native cache, `corpus/` in it holds the corpora
COMMAND_TIMEOUT = 2 * 3600  # seconds, of a build or a corpus build (up to 45 minutes) or a load run
KEYS_TIMEOUT = 120  # seconds, of `corpus/build.py --keys`


# ---------------------------------------------------------------- what a tier covers

def cases(tier, paths):
    """[(workspace directory, board crate, case name, case)] of the cases TIER runs on the change's PATHS, in workspace
    and data order."""
    out = []
    for ws_dir in workspace.discover(ROOT):
        ws = workspace.load(ROOT, ws_dir)
        touched = set(change.crates_of(ws, paths)) if tier == "feature" else set()
        for board, spec in ws.boards.items():
            out += [(ws_dir, board, name, case) for name, case in spec["cases"].items()
                    if tier == "milestone" or case["boot"] or touched & set(case["crates"])]
    return out


def covers(tier, the_change):
    if tier == "task":
        return change.Skip("firmware runs at the feature and milestone tiers")
    selected = cases(tier, the_change.paths)
    if not selected:
        return change.Skip("no firmware case")
    return lambda log: run(log, selected)


# ---------------------------------------------------------------- the corpus

def load_x():
    """The task runner X_SCRIPT as a module."""
    loader = importlib.machinery.SourceFileLoader("x_script", str(X_SCRIPT))
    spec = importlib.util.spec_from_loader("x_script", loader)
    module = importlib.util.module_from_spec(spec)
    loader.exec_module(module)
    return module


def corpus_env():
    """The environment of the corpus builder: the tree's image as the key, the native cache as the place."""
    return {**os.environ, "SIM_ENV_IMAGE": load_x().image(ROOT),
            "CORPUS_CACHE": str(pathlib.Path.home() / CORPUS_CACHE)}


def corpus_dirs():
    """{suite: its corpus directory} of the tree ROOT (`corpus/build.py --keys`)."""
    out = subprocess.run([sys.executable, "-I", str(ROOT / "corpus/build.py"), "--keys"], cwd=ROOT, env=corpus_env(),
                         stdin=subprocess.DEVNULL, capture_output=True, text=True, check=True,
                         timeout=KEYS_TIMEOUT).stdout
    return dict(line.split("\t") for line in out.splitlines())


def missing(dirs, suites):
    """The SUITES whose corpus isn't built (no `manifest.json` in its directory of DIRS), sorted."""
    return sorted(s for s in suites if s not in dirs or not (pathlib.Path(dirs[s]) / "manifest.json").is_file())


def needed_suites(selected, dirs):
    """The suites the cases SELECTED read; a `load` case without `suites` reads every suite of DIRS."""
    suites = set()
    for _, _, _, case in selected:
        if case["kind"] == "load":
            suites |= set(case.get("suites", dirs))
        else:
            suites.add(case["suite"])
    return suites


def corpora(log, selected):
    """({suite: corpus directory}, None) with every suite the cases SELECTED need built, after `x corpus` when one was
    missing; or (None, the failure)."""
    dirs = corpus_dirs()
    if lacking := missing(dirs, needed_suites(selected, dirs)):
        with open(log, "a") as f:
            f.write(f"$ x corpus {' '.join(lacking)}\n")
            f.flush()
            subprocess.run([str(ROOT / "x"), "corpus", *lacking], cwd=ROOT, stdin=subprocess.DEVNULL, stdout=f,
                           stderr=subprocess.STDOUT, timeout=COMMAND_TIMEOUT)
        dirs = corpus_dirs()
        if lacking := missing(dirs, needed_suites(selected, dirs)):
            return None, f"corpus of {', '.join(lacking)} missing after ./x corpus (log: {log})"
    return dirs, None


def manifest_tests(corpus):
    return json.loads((pathlib.Path(corpus) / "manifest.json").read_text())["tests"]


# ---------------------------------------------------------------- the board binaries

def build_board(log, ws_dir, board, case):
    """The board binary of CASE, built in its workspace's directory; None when it does not build."""
    target = cgprofile.target_dir(ROOT, ws_dir)
    argv = ["cargo", "build", "--profile", case["profile"], "-p", board, "--bin", case["bin"], "--target-dir",
            str(target)]
    with open(log, "a") as f:
        f.write(f"$ {' '.join(argv)}\n")
        f.flush()
        try:
            code = subprocess.run(argv, cwd=ROOT / ws_dir, stdin=subprocess.DEVNULL, stdout=f, stderr=subprocess.STDOUT,
                                  timeout=COMMAND_TIMEOUT).returncode
        except subprocess.TimeoutExpired:
            f.write(f"timeout after {COMMAND_TIMEOUT} s\n")
            return None
    return target / case["profile"] / case["bin"] if code == 0 else None


# ---------------------------------------------------------------- the three kinds

def l4_case(binary, dirs, _name, case):
    """(failures, cost lines) of the `l4` CASE on BINARY (l4.run_cases); a failure names the manifest test."""
    pins = case.get("pins")
    rule = None if pins is None else l4.Pins(pins["port"], pins["outputs"], pins.get("toggling", 0),
                                             pins.get("period-ms", 0), pins.get("alternate-ms", 0))
    run = l4.Case(case["suite"], case["test"], case["budget"], pins=rule, min_mhz=case.get("min-mhz", 0),
                  board=binary.name)
    return l4.run_cases(binary.parent, dirs, [run])


def verify_case(binary, dirs, _name, case):
    """(failures, lines) of the `verify` CASE: each of its images on BINARY must exit with 0."""
    tests = {t["name"]: t for t in manifest_tests(dirs[case["suite"]])}
    failures, lines = [], []
    for test in case.get("tests", list(tests)):
        if test not in tests:
            failures.append(f"{test}: not in the corpus manifest of {case['suite']}")
            continue
        elf = pathlib.Path(dirs[case["suite"]]) / tests[test]["elf"]
        _, failure = l4.board_run(binary, elf, case["budget"], tests[test]["pass_fail"]["timeout_s"])
        if failure:
            failures.append(f"{test}: {failure}")
        else:
            lines.append(f"{test}: passes")
    return failures, lines


def expected_image(test):
    """The load image a corpus manifest entry describes (`entry`, `load_segments` from corpus/build.py's own ELF
    reader), by the loader's rule: a segment loaded where it runs (paddr = vaddr) occupies memsz bytes, any other only
    its file bytes; empty ones are not loaded."""
    segments = []
    for seg in test["load_segments"]:
        paddr = int(seg["paddr"], 16)
        size = seg["memsz"] if paddr == int(seg["vaddr"], 16) else seg["filesz"]
        if size:
            segments.append({"paddr": paddr, "filesz": seg["filesz"], "size": size})
    return {"entry": int(test["entry"], 16), "segments": sorted(segments, key=lambda seg: seg["paddr"])}


def mismatches(expected, lines):
    """One failure per ELF of EXPECTED ({elf path: image}) whose line of LINES (the parsed JSON lines of a load run) is
    an error, an image other than the expected one, or missing."""
    got = {line["path"]: line for line in lines}
    failures = []
    for path, want in sorted(expected.items()):
        line = got.get(path, {"error": "no result from the load run"})
        if "error" in line:
            failures.append(f"{path}: {line['error']}")
        elif line["image"] != want:
            failures.append(f"{path}: loaded {line['image']}, manifest describes {want}")
    return failures


def load_case(binary, dirs, name, case):
    """The failures of the `load` CASE NAME: every ELF of its suites, loaded by BINARY in one run, gives the image its
    manifest entry describes."""
    expected = {str(pathlib.Path(dirs[s]) / t["elf"]): expected_image(t)
                for s in sorted(case.get("suites", dirs)) for t in manifest_tests(dirs[s])}
    if not expected:
        return [f"{name}: no ELF to load"], []
    r = subprocess.run([str(binary), *sorted(expected)], stdin=subprocess.DEVNULL, capture_output=True, text=True,
                       timeout=COMMAND_TIMEOUT)
    if r.returncode not in (0, 1):
        return [f"{name}: {cgprofile.first_error_line(r.stderr) or f'exit {r.returncode}'}"], []
    failures = mismatches(expected, [json.loads(line) for line in r.stdout.splitlines()])
    return failures, [f"{name}: {len(expected)} ELFs load"] if not failures else []


KINDS = {"l4": l4_case, "verify": verify_case, "load": load_case}


# ---------------------------------------------------------------- the run

def run(log, selected):
    """Every case of SELECTED, also after one fails; the detail names the first failure."""
    dirs, failure = corpora(log, selected)
    if failure:
        return report(log, [failure], [])
    built, failures, lines = {}, [], []
    for ws_dir, board, name, case in selected:
        key = (ws_dir, board, case["bin"], case["profile"])
        if key not in built:
            built[key] = build_board(log, ws_dir, board, case)
        if built[key] is None:
            failures.append(f"{name}: the board binary {case['bin']} of {board} does not build (log: {log})")
            continue
        more, done = KINDS[case["kind"]](built[key], dirs, name, case)
        failures += more
        lines += done
    return report(log, failures, lines)


def report(log, failures, lines):
    """(ok, detail) of FAILURES; LINES and the failures go to LOG."""
    with open(log, "a") as f:
        f.write("\n".join([*lines, *failures]) + "\n")
    if not failures:
        return True, ""
    return False, failures[0] + (f" (+{len(failures) - 1} more)" if len(failures) > 1 else "")


CHECKS = [change.Check("firmware", 3, covers)]
