"""`./x mutants --base REF`: mutation testing of the Rust code a change holds, the input of the last review.

    ./x mutants --base REF      (natively: x calls `main`)

The tool is the cargo-mutants of `./x tools`, in NATIVE_BIN below the home directory, which leads PATH for its runs.
`git diff REF...HEAD` goes to a file for `cargo-mutants --in-diff`. A crate group (the `mutant-groups` of each
workspace's data, read through workspace.py) is in scope when one of its crates is among the crates the item's paths
touch (change.crates_of: each path's owner and the crates that depend on it). One cargo-mutants run per group in scope
mutates the group's crates and runs the unit tests of its test packages with nextest (no property or compile tests),
each mutant with a
timeout of three times the baseline test time (the tool's minimum is 20 s). Copy mode: the tool builds copies of the
tree, so the worktree and its target/ stay untouched; the tool's output lives in a scratch directory
under target/mutants/, the copies in a temporary directory, both removed when the run ends, also on SIGINT or SIGTERM.
Builds share the cache target/mutants/cargo-target/ (CARGO_TARGET_DIR), kept between runs like target/.
A group of a Cargo workspace outside the root (such as `hardware/fw`) runs in that
workspace's directory, with the diff relative to it (`--relative`), its own nextest config, and the cache
target/mutants/cargo-target-<workspace with dashes>/.

A mutant's key is `<file>:<sha12>` (the file relative to the root), a hash over its function name, genre, original text, replacement and its index
within its function, so the key survives lines inserted above it. The reviewer judges each survivor, and the verdict
holds the judgment. A run longer than 30 minutes runs a fixed sample instead, seeded by the HEAD tree: the first run of a
tree estimates the time from its first mutants and sets the sample size; the result records it (`sample`: size, how
it was chosen), and every later run of the same tree and mutant list reuses it, however fast the machine is then.

Result: target/mutants/<HEAD tree>.json, one line per survivor and one summary line; the cargo-mutants console log
of each group is target/mutants/<HEAD tree>-<group>.log. Review input, not a gate: exit 0 when the run completed,
survivors included; 1 on a refusal (dirty tree, tool missing, unknown REF) or when cargo-mutants fails (its exit
codes 1, 4, 5, 6, 70). Standard library only."""
import contextlib, fcntl, hashlib, json, os, pathlib, posixpath, random, re, shutil, signal, subprocess, sys, tempfile, time

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools/gate"))  # `python3 -I` does not put the script directory on the path
import change  # noqa: E402
import workspace  # noqa: E402
PROG = "mutants"
TOOL = "cargo-mutants"
NATIVE_BIN = ".cache/sim-dev/bin"  # below the home directory: where `./x tools` installs TOOL
OUT = "target/mutants"  # result files and logs; the scratch run directories and the build cache below it
CARGO_TARGET = "cargo-target"  # build cache of the copies, kept between runs (like target/)
RUN_PREFIX = "run-"  # scratch directory of one run: the diff, the lists, the tool's output
NEW_PREFIX = ".new-"  # a scratch directory before its lock is held; renamed to run-<same suffix>
NEW_GRACE = 60.0  # seconds after which a .new- directory is a leftover of a killed run
LOCK = "lock"  # flocked by the live run; a run directory whose lock is free is a leftover and is removed
TIMEOUT_MULTIPLIER = 3
CAP_SECONDS = 30 * 60  # a run takes at most 30 minutes per item; past that a sample runs
POLL_SECONDS = 1.0
# The estimate waits for this many mutants: the first one after the baseline rebuilds more than the rest (a real
# peripheral run: 51 s baseline build; the first mutant alone suggested 32 min for its 32 mutants, so a sample of 19
# ran, which took 13 min, 802 s with both baselines).
MIN_MEASURED = 3
COMPLETED = {0: "all caught", 2: "survivors", 3: "timeouts"}  # tool exit codes of a completed run
FAILED = {1: "usage error", 4: "baseline tests fail", 5: "diff does not match the tree", 6: "invalid diff",
          70: "internal error"}
OUTCOME = {"CaughtMutant": "caught", "Timeout": "timeout", "Unviable": "unviable", "MissedMutant": "survived"}


class Refusal(Exception):
    """A one-line error: printed as `mutants: <text>`, exit 1."""


# --- pure parts -----------------------------------------------------------------------------------------------------

def workspace_groups(root):
    """(groups, workspaces) of every workspace under ROOT (workspace.discover, workspace.load):
    {group: {"crates": [...], "test_packages": [...], "workspace": its directory}} of every workspace's
    `mutant-groups`, in workspace and file order, and {directory: Workspace}. A WorkspaceError when a workspace does
    not read or two workspaces name the same group."""
    groups, workspaces = {}, {}
    for ws_dir in workspace.discover(root):
        ws = workspaces[ws_dir] = workspace.load(root, ws_dir)
        for name, group in ws.mutant_groups.items():
            if name in groups:
                raise workspace.WorkspaceError(f"{workspace.rel(ws_dir, workspace.MANIFEST)}: the mutant group {name} "
                                               f"is also in {workspace.rel(groups[name]['workspace'], workspace.MANIFEST)}")
            groups[name] = {**group, "workspace": ws_dir}
    return groups, workspaces


def scope(paths, workspaces, groups):
    """(the names of the groups in scope, in GROUPS' order; the out-of-scope paths). A group is in scope when one of its
    crates is among the crates PATHS touch in its workspace (change.crates_of). A `.rs` file whose owner (change.owner)
    is in no group, and every Python file, is out of scope; other files (docs, data) are no code and are not listed."""
    touched = {ws_dir: set(change.crates_of(ws, paths)) for ws_dir, ws in workspaces.items()}
    names = [name for name, g in groups.items() if touched[g["workspace"]] & set(g["crates"])]
    grouped = {(g["workspace"], c) for g in groups.values() for c in g["crates"]}
    out = [p for p in paths if p.endswith(".py") or p.endswith(".rs") and
           not any((ws_dir, change.owner(ws, p)) in grouped for ws_dir, ws in workspaces.items())]
    return names, out


def native_tool():
    """The cargo-mutants of `./x tools`, below the home directory of this run."""
    return pathlib.Path.home() / NATIVE_BIN / TOOL


def original_text(source, span):
    """The text of SOURCE (file contents) that SPAN covers: cargo-mutants' 1-based line and column, end exclusive."""
    lines = source.splitlines(keepends=True)
    (l0, c0), (l1, c1) = (span["start"]["line"], span["start"]["column"]), (span["end"]["line"], span["end"]["column"])
    if l0 == l1:
        return lines[l0 - 1][c0 - 1:c1 - 1]
    return lines[l0 - 1][c0 - 1:] + "".join(lines[l0:l1 - 1]) + lines[l1 - 1][:c1 - 1]


def function_name(mutant):
    return (mutant.get("function") or {}).get("function_name", "")


def keyed(mutants, read, workspace=""):
    """Each mutant of a cargo-mutants `--list --json` list (or the `Mutant` scenario of an outcome) as a dict with its
    key `<file>:<sha12>` and readable fields. The tool names a file relative to the directory of its WORKSPACE; the
    key and the `file` field name it relative to the root. READ(path) gives the text of a file relative to the root.
    The index counts the mutants of one function (file and function name) in list order."""
    seen, out = {}, []
    for m in mutants:
        fn, file = function_name(m), posixpath.join(workspace, m["file"])
        index = seen.get((file, fn), 0)
        seen[(file, fn)] = index + 1
        original = original_text(read(file), m["span"])
        h = hashlib.sha256("\0".join([fn, m["genre"], original, m["replacement"], str(index)]).encode()).hexdigest()
        out.append({"key": f"{file}:{h[:12]}", "file": file, "function": fn, "line": m["span"]["start"]["line"],
                    "genre": m["genre"], "original": original, "replacement": m["replacement"], "name": m.get("name", "")})
    return out


def sample(keys, k, tree):
    """A fixed sample of K of KEYS, seeded by the HEAD TREE: the same tree gives the same sample."""
    order = sorted(keys)
    random.Random(tree).shuffle(order)
    return set(order[:k])


def listed_digest(listed, names):
    """A digest of the mutant list of a run (the keys of the groups NAMES in order): a recorded sample is reused
    only for the same list."""
    keys = [m["key"] for n in names for _, m in listed[n]]
    return hashlib.sha256("\n".join(keys).encode()).hexdigest()[:16]


def sample_plan(names, listed, full_groups, k, tree):
    """{group: None (every mutant) or the keys of its share of the sample}: the FULL_GROUPS run whole; K mutants of the
    other groups are the fixed sample of the TREE (K None: every mutant)."""
    if k is None:
        return {n: None for n in names}
    rest = [m["key"] for n in names if n not in full_groups for _, m in listed[n]]
    chosen = sample(rest, k, tree)
    return {n: None if n in full_groups else {m["key"] for _, m in listed[n]} & chosen for n in names}


def sample_size(remaining, per_mutant, baseline, groups_left, elapsed, cap=CAP_SECONDS):
    """How many of REMAINING mutants fit the cap: None when all fit (estimate within the cap), else the sample size
    (never fewer than the GROUPS_LEFT runs, each with its BASELINE). PER_MUTANT and BASELINE are seconds measured on
    this run; ELAPSED is the run time so far."""
    estimate = elapsed + groups_left * baseline + remaining * per_mutant
    if estimate <= cap:
        return None
    return max(groups_left, int((cap - elapsed - groups_left * baseline) // max(per_mutant, 1e-9)))


def outcome_entries(outcomes):
    """[(mutant json, outcome)] of a cargo-mutants outcomes.json, without the baseline."""
    out = []
    for o in outcomes.get("outcomes", []):
        scenario = o.get("scenario")
        if isinstance(scenario, dict) and "Mutant" in scenario:
            out.append((scenario["Mutant"], OUTCOME.get(o.get("summary"), o.get("summary"))))
    return out


def phase_seconds(outcome):
    return sum(p.get("duration", 0.0) for p in outcome.get("phase_results", []))


def timing(outcomes):
    """(baseline seconds, mean seconds per tested mutant or None) of a partial or complete outcomes.json."""
    baseline, mutants = 0.0, []
    for o in outcomes.get("outcomes", []):
        if o.get("scenario") == "Baseline":
            baseline = phase_seconds(o)
        else:
            mutants.append(phase_seconds(o))
    return baseline, (sum(mutants) / len(mutants) if mutants else None)


def tool_argv(group, diff, output, unit_filter, names=None, list_only=False):
    """The cargo-mutants command line of one group: copy mode (never --in-place), nextest with the unit filter,
    the timeout multiplier; NAMES (mutant names) limits the run to a sample."""
    argv = [TOOL, "mutants", "--in-diff", str(diff), "--gitignore=true", "--no-shuffle"]
    for c in group["crates"]:
        argv += ["--package", c]
    if list_only:
        return argv + ["--list", "--json"]
    for c in group["test_packages"]:
        argv += ["--test-package", c]
    argv += ["--test-tool", "nextest", "--timeout-multiplier", str(TIMEOUT_MULTIPLIER), "--output", str(output),
             "--cargo-test-arg=--no-tests=pass", "--cargo-test-arg=-E", f"--cargo-test-arg={unit_filter}"]
    if names is not None:
        argv += ["--re", "^(" + "|".join(re.escape(n) for n in sorted(names)) + ")$"]
    return argv


def target_cache(workspace):
    """The build cache under OUT of the groups of WORKSPACE (a directory relative to the root, "" for the root's)."""
    return CARGO_TARGET + ("-" + workspace.replace("/", "-") if workspace else "")


def summarize(mutants, results, tree, sampled, seconds, out_of_scope):
    """(result dict, output lines). RESULTS: {key: outcome} of the mutants that ran."""
    entries, lines = [], []
    for m in mutants:
        if m["key"] not in results:
            continue
        status = results[m["key"]]
        entry = {**m, "outcome": status}
        entries.append(entry)
    for e in entries:
        if e["outcome"] == "survived":
            lines.append(f"survived {e['key']} {e['function']} ({e['file']}:{e['line']}: replace "
                         f"{e['original']!r} with {e['replacement']!r})")
    counts = {s: sum(e["outcome"] == s for e in entries) for s in ("caught", "timeout", "unviable", "survived")}
    result = {"tree": tree, "sampled": sampled, "seconds": round(seconds, 1), "listed": len(mutants),
              "tested": len(entries), "counts": counts, "out_of_scope": out_of_scope, "mutants": entries}
    sample_note = f", sampled {len(entries)} of {len(mutants)}" if sampled else ""
    lines.append(f"{len(entries)} mutants: {counts['caught']} caught, {counts['timeout']} timeout, {counts['unviable']} "
                 f"unviable, {counts['survived']} survived{sample_note}; "
                 f"{seconds:.0f} s")
    return result, lines


# --- git ------------------------------------------------------------------------------------------------------------

def git(root, *args, check=True):
    r = subprocess.run(["git", *args], cwd=root, capture_output=True, text=True)
    if check and r.returncode != 0:
        raise Refusal(f"git {args[0]} failed: {r.stderr.strip().splitlines()[-1] if r.stderr.strip() else r.returncode}")
    return r


def dirty(root):
    """Whether the worktree has uncommitted changes or untracked files (plumbing reads only)."""
    git(root, "update-index", "-q", "--refresh", check=False)
    changed = git(root, "diff-index", "--quiet", "HEAD", "--", check=False).returncode != 0
    untracked = git(root, "ls-files", "--others", "--exclude-standard", "-z").stdout
    return changed or bool(untracked)


# --- the run --------------------------------------------------------------------------------------------------------

def sweep(out_dir, now=time.time):
    """Remove the run directories under OUT_DIR whose run has ended (its lock is free), and directories a killed
    run left half made (NEW_PREFIX, older than NEW_GRACE seconds)."""
    if not out_dir.is_dir():
        return
    for d in out_dir.glob(RUN_PREFIX + "*"):
        try:
            with open(d / LOCK) as f:
                fcntl.flock(f, fcntl.LOCK_EX | fcntl.LOCK_NB)
                shutil.rmtree(d, ignore_errors=True)
        except BlockingIOError:
            continue
        except FileNotFoundError:
            shutil.rmtree(d, ignore_errors=True)
    for d in out_dir.glob(NEW_PREFIX + "*"):
        with contextlib.suppress(FileNotFoundError):
            if now() - d.stat().st_mtime > NEW_GRACE:
                shutil.rmtree(d, ignore_errors=True)


@contextlib.contextmanager
def run_dir(out_dir):
    """(scratch directory under OUT_DIR, locked while it lives; temporary directory of the tool's tree copies), both
    removed when the block ends, however it ends. The scratch name is unique (the PID is not: Python is PID 2 in
    every container), and the directory gets its RUN_PREFIX name only once its lock is held, so a concurrent sweep
    never takes a live run's directory for a leftover. The copies go to a short path in the system temp directory:
    sccache puts a socket under TMPDIR, and a socket path longer than SUN_LEN fails every build."""
    out_dir.mkdir(parents=True, exist_ok=True)
    sweep(out_dir)
    new = pathlib.Path(tempfile.mkdtemp(prefix=NEW_PREFIX, dir=out_dir))
    lock = open(new / LOCK, "a")
    fcntl.flock(lock, fcntl.LOCK_EX)
    d = out_dir / (RUN_PREFIX + new.name[len(NEW_PREFIX):])
    new.rename(d)
    tmp = pathlib.Path(tempfile.mkdtemp(prefix="sim-mutants-"))
    try:
        yield d, tmp
    finally:
        shutil.rmtree(tmp, ignore_errors=True)
        shutil.rmtree(d, ignore_errors=True)
        lock.close()


def terminate(proc):
    """Stop the tool and its children (its own process group)."""
    if proc.poll() is None:
        with contextlib.suppress(ProcessLookupError):
            os.killpg(proc.pid, signal.SIGTERM)
        try:
            proc.wait(timeout=30)
        except subprocess.TimeoutExpired:
            with contextlib.suppress(ProcessLookupError):
                os.killpg(proc.pid, signal.SIGKILL)
            proc.wait()


def run_tool(argv, env, cwd, log, watch=None):
    """Run cargo-mutants (console output appended to LOG) in its own process group; the tool is stopped when this
    process leaves early. WATCH() is called every POLL_SECONDS while it runs and returns True to stop it.
    (exit code, stopped)."""
    with open(log, "a") as f:
        f.write("$ " + " ".join(argv) + "\n")
        f.flush()
        proc = subprocess.Popen(argv, cwd=cwd, env=env, stdout=f, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL,
                                start_new_session=True)
        try:
            while True:
                try:
                    return proc.wait(timeout=POLL_SECONDS), False
                except subprocess.TimeoutExpired:
                    if watch is not None and watch():
                        terminate(proc)
                        return proc.returncode, True
        finally:
            terminate(proc)


def read_json(path):
    try:
        return json.loads(path.read_text())
    except (FileNotFoundError, json.JSONDecodeError):
        return {}


class Run:
    """One `./x mutants` run on ROOT against BASE."""

    def __init__(self, root, base, clock=time.monotonic):
        self.root, self.base, self.clock = root, base, clock
        self.out_dir = root / OUT
        self.start = clock()
        self.unit_filters = {}  # {workspace: its unit-test filter}, read before the run writes anything

    def env(self, workspace):
        """The tool's environment for a group of WORKSPACE: the native tools first on PATH, and each workspace builds
        into a cache of its own."""
        env = dict(os.environ)
        env["PATH"] = os.pathsep.join([str(native_tool().parent), *([env["PATH"]] if env.get("PATH") else [])])
        env["CARGO_TARGET_DIR"] = str(self.out_dir / target_cache(workspace))
        env["TMPDIR"] = str(self.tmp)
        return env

    def list_group(self, name, group, diff, scratch, log):
        argv = tool_argv(group, diff, None, None, list_only=True)
        out = scratch / f"{name}.list.json"
        with open(out, "w") as f, open(log, "a") as e:
            code = subprocess.run(argv, cwd=self.root / group["workspace"], env=self.env(group["workspace"]), stdout=f,
                                  stderr=e, stdin=subprocess.DEVNULL).returncode
        if code != 0:
            raise Refusal(f"cargo-mutants --list failed for group {name} (exit {code}: "
                          f"{FAILED.get(code, 'unknown')}); log {log.relative_to(self.root)}")
        return json.loads(out.read_text() or "[]")

    def main(self):
        if not os.access(native_tool(), os.X_OK):
            raise Refusal(f"{TOOL} not found in {native_tool().parent} (./x tools installs it)")
        if dirty(self.root):
            raise Refusal("uncommitted changes or untracked files; commit or remove them first")
        r = git(self.root, "rev-parse", "--verify", "-q", f"{self.base}^{{commit}}", check=False)
        if r.returncode != 0:
            raise Refusal(f"--base {self.base} names no commit")
        base = r.stdout.strip()
        tree = git(self.root, "rev-parse", "HEAD^{tree}").stdout.strip()
        merge_base = git(self.root, "merge-base", base, "HEAD").stdout.strip()
        paths = [p for p in git(self.root, "diff-tree", "-r", "--name-only", "-z", "--no-renames", merge_base, "HEAD")
                 .stdout.split("\0") if p]
        try:
            groups, workspaces = workspace_groups(self.root)
        except workspace.WorkspaceError as e:
            raise Refusal(str(e)) from None
        names, out_of_scope = scope(paths, workspaces, groups)
        try:
            in_scope = sorted({groups[n]["workspace"] for n in names})
            self.unit_filters = {w: workspace.unit_filter(self.root, w) for w in in_scope}
        except workspace.WorkspaceError as e:
            raise Refusal(str(e)) from None
        self.out_dir.mkdir(parents=True, exist_ok=True)
        result_path = self.out_dir / f"{tree}.json"
        if not names:
            result, _ = summarize([], {}, tree, False, self.clock() - self.start, out_of_scope)
            result["base"] = {"ref": self.base, "sha": base}
            result_path.write_text(json.dumps(result, indent=1) + "\n")
            note = f" (out of scope: {', '.join(out_of_scope)})" if out_of_scope else ""
            return 0, [f"no Rust change in scope{note}"]
        lines = [f"out of scope: {p}" for p in out_of_scope]
        with run_dir(self.out_dir) as (scratch, self.tmp):
            diffs = self.item_diffs(scratch, merge_base, {groups[n]["workspace"] for n in names})
            listed = {}
            for name in names:
                log = self.out_dir / f"{tree}-{name}.log"
                log.write_text("")
                raw = self.list_group(name, groups[name], diffs[groups[name]["workspace"]], scratch, log)
                listed[name] = list(zip(raw, keyed(raw, self.read, groups[name]["workspace"])))
            results = {}
            digest = listed_digest(listed, names)
            prior = read_json(result_path).get("sample") or {}
            if prior.get("listed") == digest:  # this tree and mutant list ran before: its sample, however fast now
                choice = {**prior, "chosen_by": "recorded",
                          "how": f"recorded in {result_path.relative_to(self.root)} by an earlier run of this tree "
                                 f"and mutant list: {prior['estimate']}"}
            else:
                estimate = f"estimate within {CAP_SECONDS // 60} min: every mutant"
                choice = {"listed": digest, "k": None, "full_groups": names, "chosen_by": "measured",
                          "estimate": estimate, "how": estimate}
            plan = sample_plan(names, listed, choice["full_groups"], choice["k"], tree)
            watch = choice["chosen_by"] == "measured"
            i = 0
            while i < len(names):
                name = names[i]
                diff = diffs[groups[name]["workspace"]]
                code, outcomes, stopped = self.run_group(name, groups[name], diff, scratch, tree, plan[name],
                                                         watch, listed, names[i:])
                if stopped:  # the estimate passed the cap: a fixed sample of everything not yet run
                    watch = False
                    baseline, per = timing(outcomes)
                    rest = sum(len(listed[n]) for n in names[i:])
                    k = sample_size(rest, per, baseline, len(names) - i, self.clock() - self.start) or rest
                    estimate = (f"estimate from the first {MIN_MEASURED} mutants ({per:.0f} s each, baseline "
                                f"{baseline:.0f} s) above {CAP_SECONDS // 60} min: {k} of the {rest} mutants of "
                                f"{', '.join(names[i:])}, seeded by the HEAD tree")
                    choice.update(k=k, full_groups=names[:i], estimate=estimate, how=estimate)
                    plan = sample_plan(names, listed, choice["full_groups"], k, tree)
                    continue
                if code not in COMPLETED:
                    log = self.out_dir / f"{tree}-{name}.log"
                    raise Refusal(f"cargo-mutants failed for group {name} (exit {code}: {FAILED.get(code, 'unknown')}); "
                                  f"log {log.relative_to(self.root)}")
                for mutant, status in outcome_entries(outcomes):
                    results[self.key_of(mutant, listed[name])] = status
                i += 1
            mutants = [m for n in names for _, m in listed[n]]
            result, more = summarize(mutants, results, tree, choice["k"] is not None,
                                     self.clock() - self.start, out_of_scope)
        result.update(groups=names, sample=choice, base={"ref": self.base, "sha": base})
        result_path.write_text(json.dumps(result, indent=1) + "\n")
        more[-1] += f" -> {result_path.relative_to(self.root)}"
        return 0, lines + more

    def read(self, path):
        return (self.root / path).read_text()

    def item_diffs(self, scratch, merge_base, workspaces):
        """{workspace: the file of the item's diff for its groups}: the root workspace's names paths from the root, any
        other's from its own directory (`--relative`), as cargo-mutants reads the diff where it runs."""
        out = {}
        for n, workspace in enumerate(sorted(workspaces)):
            relative = [f"--relative={workspace}/"] if workspace else []
            out[workspace] = scratch / f"item-{n}.diff"
            out[workspace].write_text(git(self.root, "diff-tree", "-p", "--no-color", "--no-ext-diff", "--no-renames",
                                          *relative, merge_base, "HEAD").stdout)
        return out

    @staticmethod
    def key_of(mutant, listed):
        """The key of an outcome's mutant: the listed mutant with the same file, span, genre and replacement."""
        for raw, m in listed:
            if (raw["file"], raw["span"], raw["genre"], raw["replacement"]) == \
                    (mutant["file"], mutant["span"], mutant["genre"], mutant["replacement"]):
                return m["key"]
        raise Refusal(f"outcome of an unlisted mutant: {mutant.get('name') or mutant['file']}")

    def run_group(self, name, group, diff, scratch, tree, keys, watch, listed, names_left):
        """Run one group (all mutants, or the sample KEYS). With WATCH, the tool is stopped as soon as the estimate for
        everything left passes the cap. (exit code, outcomes, stopped)."""
        output = scratch / name
        shutil.rmtree(output, ignore_errors=True)
        output.mkdir()
        selected = None if keys is None else {raw["name"] for raw, m in listed[name] if m["key"] in keys}
        if selected is not None and not selected:
            return 0, {}, False
        log = self.out_dir / f"{tree}-{name}.log"
        workspace = self.root / group["workspace"]
        argv = tool_argv(group, diff, output, self.unit_filters[group["workspace"]], selected)
        outcomes_file = output / "mutants.out" / "outcomes.json"
        total = sum(len(listed[n]) for n in names_left)

        def over_cap():
            if not watch:
                return False
            outcomes = read_json(outcomes_file)
            baseline, per = timing(outcomes)
            done = len(outcome_entries(outcomes))
            if per is None or done < min(MIN_MEASURED, total):
                return False
            return sample_size(total - done, per, baseline, len(names_left) - 1, self.clock() - self.start) is not None

        code, stopped = run_tool(argv, self.env(group["workspace"]), workspace, log, over_cap)
        return code, read_json(outcomes_file), stopped


def parse_args(argv):
    if len(argv) != 2 or argv[0] != "--base" or argv[1].startswith("-"):
        raise Refusal("usage: ./x mutants --base REF")
    return argv[1]


def main(argv, root=ROOT, out=sys.stdout, err=sys.stderr):
    """Exit code of `mutants.py ARGV` on the repository ROOT; lines to OUT, the error line to ERR."""
    signal.signal(signal.SIGTERM, lambda signum, _frame: sys.exit(128 + signum))
    try:
        code, lines = Run(root, parse_args(argv)).main()
    except Refusal as e:
        print(f"{PROG}: {e}", file=err, flush=True)
        return 1
    except KeyboardInterrupt:
        print(f"{PROG}: interrupted", file=err, flush=True)
        return 130
    with contextlib.suppress(BrokenPipeError):
        print("\n".join(lines), file=out, flush=True)
    return code


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
