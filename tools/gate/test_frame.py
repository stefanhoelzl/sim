"""The gate's frame (feature 3, task 1; specs/planned/process-tooling/gate-tiers.md): the change against a base, the
check registry, the tiers, the disk check, the summary, and `./x test-tools`.

The interface these tests fix, built against by the implementer:

`tools/gate/change.py`:
- `Change.compute(root, base, plans=())`: a `Change` of the git repository at `root` (a path) against the commit
  `base` (any ref or commit id git resolves). Its attributes:
  - `paths`: the repository-relative paths that differ between `base` and HEAD (`<base>..HEAD`), plus the worktree's
    changes against HEAD (staged and unstaged edits of tracked files, deletions, and untracked files that aren't
    ignored); sorted, each once. A rename counts as both its old and its new path. Read through git plumbing
    (`diff-tree`/`diff-index` with `-z`, `ls-files --others --exclude-standard -z`), so user configuration such as
    `diff.renames` or `core.quotePath` doesn't change the result, and a path with a space or non-ASCII letters
    comes back as it is;
  - `docs`: the paths of `paths` that end in `.md`, sorted;
  - `base`: the full commit id `base` resolved to;
  - `plans`: the tuple of the `plans` argument, the `--plan` files as given.
  A base git can't resolve to a commit raises `change.BaseError`, whose message is one line naming the ref.
- `default_base(root)`: the full commit id of the merge base of HEAD with `origin/main`.
- `Skip(reason)`: what a check's `covers` returns when it doesn't run; `.reason` is the string.

The registry, in `tools/gate/gate.py`:
- `CHECKS_DIR`: a module global, `ROOT / "tools/gate/checks"` by default; tests patch it.
- `checks()`: reads `CHECKS_DIR` on every call and imports each `*.py` file in it from its path (so a temporary
  directory works, and a new module needs no edit of gate.py). Every module exports `CHECKS`, a list of check
  objects. The result is every module's checks, sorted by `statement`; checks with the same statement keep the order
  of their module's file name, then of its `CHECKS`.
- A check object has `name` (a string), `statement` (the gate statement number, an int), and `covers(tier, change)`,
  called with the tier string and the run's `Change`. It returns either `Skip(reason)` or a run spec: a callable
  `run(log)` that takes the `pathlib.Path` of the check's log file, `LOGS / f"{statement:02}-{name}.log"`, and
  returns `(ok, detail)`. An exception in `run` fails that check; the other checks still run.
- The registered checks, the registry of check modules under `tools/gate/checks/`, cover every one of the twelve
  gate statements, each by at least one check. The docs-only skip goes: on a change of a switched-on docs file only, every check of statements 9 and 12 runs at every tier,
  except where the design's tier table lets one skip (`DOCS_SKIPS`: the doctests cover only the touched crates at
  the task tier).

The command, `gate.main(argv)`, with `argv` the arguments after the program name:
- `--tier task|feature|milestone` is required; a missing or unknown tier is one line on stderr starting `gate: `
  that names `--tier`, exit 1.
- `--base REF` (default: `default_base(ROOT)`); an unknown ref is the line `gate: unknown base: <REF>`, exit 1.
- `--plan FILE...` (one flag, one or more files) is required at the task and feature tiers: without it the line
  `gate: no --plan`, exit 1; the milestone tier needs none. The files reach the checks as `change.plans`.
- The disk check: when the filesystem of `TARGET` has less than 40 GB free (`f_bavail * f_frsize` of
  `os.statvfs`, or `shutil.disk_usage`, which reads the same; GB is 10**9 bytes, N rounded down), the line
  `gate: disk too full: N GB free, a gate needs about 40 GB`, exit 1.
- Each of these errors comes before any check's `covers` or `run` and before a summary is written; `main` returns 1
  or ends with `sys.exit("gate: ...")`, whose message Python prints as the one line.
- Otherwise every check of `checks()` gets `covers(tier, change)` once, in registry order, and a run spec runs. The
  summary, printed and written to `SUMMARY` (`target/gate-summary.txt`): `commit <HEAD id>`, `tree clean` or
  `tree dirty`, then one line per check in registry order that starts with its statement number (right-aligned in two
  columns, as today) and its name and holds `pass`, `fail` with the detail, or `skipped: <reason>`, and last a
  `gate pass ...` or `gate fail ...` line. `main` returns nonzero when a check failed, else 0.

In `x`:
- the first line is `#!/usr/bin/env -S uv run --no-project --script`;
- `tool_test_argvs(root, paths)`: one argv per test location, each starting `uv run --no-project`, then zero or more
  `--with name==version` pairs, then `python`, and running `-m unittest discover -s <dir> -p <pattern>`. The pairs
  are the packages the location's directory names in its `test-packages.txt` (one name per line; `#` comment lines
  and blank lines don't count), in that order, each pinned to its version in `root / "env/python-requirements.lock"`
  (`name==version` lines); a directory without the file gets none. A named package the lock lacks ends the process
  with a one-line `sys.exit` message that names it. Without `paths`: every directory under `root / "tools"` holding a
  `test_*.py`, outside any `testdata/` directory, with the pattern `test_*.py`. With `paths`: a file runs as its own
  directory with its own name as the pattern, a directory as that directory with `test_*.py`;
- `./x test-tools [PATH...]`: runs every argv of `tool_test_argvs(ROOT, PATHS)`, each to its end, and exits 1 when
  any failed, else 0;
- `./x gate ARGS...`: passes ARGS on to `tools/gate/gate.py` (still in the container until task 7).

Tests run on temporary git repositories and temporary check directories with fake check modules; the fake checks
record their calls in a file outside the repository, so the tree stays clean.
"""
import contextlib, importlib, importlib.machinery, importlib.util, io, json, os, pathlib, shutil, subprocess, sys
import tempfile
import textwrap, types, unittest
from unittest import mock

import gate

ROOT = pathlib.Path(__file__).resolve().parents[2]
loader = importlib.machinery.SourceFileLoader("x_script", str(ROOT / "x"))
spec = importlib.util.spec_from_loader("x_script", loader)
x = importlib.util.module_from_spec(spec)
loader.exec_module(x)

GB = 10**9
STATEMENTS = range(1, 13)  # the gate statements (specs/process/README.md, "The gate")
DOCS_STATEMENTS = (9, 12)  # the statements whose checks cover docs: doc examples and links, Vale
# A fixture tree whose .vale.ini switches on its one docs file DOCS_TREE_DOC.
DOCS_TREE, DOCS_TREE_DOC = pathlib.Path(__file__).resolve().parent / "testdata/frame/docs-tree", "docs/guide.md"
DOCS_SKIPS = {"task": {"doctests"}}  # by tier, the docs checks the tier table lets skip on a change of docs only
WAIT = 300  # seconds a test waits for a process it started


def git(cwd, *args):
    return subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@x", "-c", "commit.gpgsign=false", *args],
                          cwd=cwd, check=True, capture_output=True, text=True, timeout=60).stdout.strip()


def statvfs(free):
    """A stand-in for os.statvfs: FREE bytes available to the user."""
    def fake(_path):
        blocks = (free + 100 * GB) // 4096
        return types.SimpleNamespace(f_bsize=4096, f_frsize=4096, f_blocks=blocks, f_bfree=free // 4096,
                                     f_bavail=free // 4096, f_files=0, f_ffree=0, f_favail=0, f_flag=0, f_namemax=255)
    return fake


class Repo(unittest.TestCase):
    """A temporary repository on branch main with one commit, which origin/main also names."""

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.tmp = pathlib.Path(tmp.name)
        self.root = self.tmp / "repo"
        self.root.mkdir()
        git(self.root, "init", "-q", "-b", "main")
        (self.root / ".gitignore").write_text("target/\n*.ignored\n")
        (self.root / "a.md").write_text("a\n")
        (self.root / "src.rs").write_text("fn a() {}\n")
        self.commit("start")
        git(self.root, "update-ref", "refs/remotes/origin/main", "HEAD")
        self.start = self.head()
        self.change = importlib.import_module("change")

    def commit(self, message):
        git(self.root, "add", "-A")
        git(self.root, "commit", "-q", "--allow-empty", "-m", message)

    def head(self):
        return git(self.root, "rev-parse", "HEAD")

    def write(self, path, text="changed\n", commit=False):
        (self.root / path).parent.mkdir(parents=True, exist_ok=True)
        (self.root / path).write_text(text)
        if commit:
            self.commit(path)

    def compute(self, base=None, **kw):
        return self.change.Change.compute(self.root, base or self.start, **kw)


class ChangeTest(Repo):
    def test_the_paths_since_the_base(self):
        self.write("crates/a/src/lib.rs", commit=True)
        self.write("docs/b.md", commit=True)
        c = self.compute()
        self.assertEqual(list(c.paths), ["crates/a/src/lib.rs", "docs/b.md"])
        self.assertEqual(c.base, self.start)

    def test_the_base_is_resolved_to_its_commit(self):
        self.write("b.rs", commit=True)
        git(self.root, "tag", "t0", self.start)
        for ref in ("t0", "main~1", self.start[:10]):
            self.assertEqual(self.compute(ref).base, self.start, ref)

    def test_commits_before_the_base_dont_count(self):
        self.write("old.rs", commit=True)
        middle = self.head()
        self.write("new.rs", commit=True)
        self.assertEqual(list(self.compute(middle).paths), ["new.rs"])

    def test_the_worktree_counts(self):
        self.write("committed.rs", commit=True)
        self.write("src.rs", "unstaged\n")
        self.write("staged.rs")
        git(self.root, "add", "staged.rs")
        self.write("untracked/new.py")
        self.write("x.ignored")
        self.write("target/out.txt")
        self.assertEqual(list(self.compute().paths), ["committed.rs", "src.rs", "staged.rs", "untracked/new.py"])

    def test_a_deleted_file_counts(self):
        (self.root / "src.rs").unlink()
        self.assertEqual(list(self.compute().paths), ["src.rs"])

    def test_a_rename_counts_both_paths_whatever_the_user_configuration(self):
        git(self.root, "config", "diff.renames", "copies")
        git(self.root, "config", "status.renames", "true")
        git(self.root, "mv", "src.rs", "moved.rs")
        self.commit("move")
        git(self.root, "mv", "a.md", "b.md")
        self.assertEqual(list(self.compute().paths), ["a.md", "b.md", "moved.rs", "src.rs"])

    def test_a_path_comes_back_as_it_is(self):
        git(self.root, "config", "core.quotePath", "true")
        self.write("dir/ä b.md", commit=True)
        self.write("neu ö.rs")
        self.assertEqual(list(self.compute().paths), ["dir/ä b.md", "neu ö.rs"])

    def test_each_path_once_and_sorted(self):
        self.write("z.rs", commit=True)
        self.write("b.rs", commit=True)
        self.write("z.rs", "again\n")
        self.assertEqual(list(self.compute().paths), ["b.rs", "z.rs"])

    def test_the_docs_are_the_markdown_paths(self):
        self.write("docs/z.md", commit=True)
        self.write("tools/a.py", commit=True)
        self.write("a.md", "edited\n")
        self.write("README.markdown")
        c = self.compute()
        self.assertEqual(list(c.docs), ["a.md", "docs/z.md"])

    def test_no_change_is_empty(self):
        c = self.compute()
        self.assertEqual((list(c.paths), list(c.docs)), ([], []))

    def test_the_plans_are_kept_as_given(self):
        self.assertEqual(tuple(self.compute(plans=("p.md", "q/r.md")).plans), ("p.md", "q/r.md"))
        self.assertEqual(tuple(self.compute().plans), ())

    def test_an_unknown_base_is_a_one_line_error_naming_it(self):
        for ref in ("nope", "0" * 40, "main~5"):
            with self.subTest(ref=ref), self.assertRaises(self.change.BaseError) as e:
                self.change.Change.compute(self.root, ref)
            self.assertIn(ref, str(e.exception))
            self.assertNotIn("\n", str(e.exception))

    def test_the_default_base_is_the_merge_base_with_origin_main(self):
        self.write("mine.rs", commit=True)
        git(self.root, "checkout", "-q", "-b", "other", self.start)
        self.write("theirs.rs", commit=True)
        git(self.root, "update-ref", "refs/remotes/origin/main", "HEAD")
        git(self.root, "checkout", "-q", "main")
        self.assertEqual(self.change.default_base(self.root), self.start)


FAKE = '''
import json, pathlib
from change import Skip

RECORD = pathlib.Path({record!r})


def note(**kw):
    with RECORD.open("a") as f:
        f.write(json.dumps(kw) + "\\n")


class Check:
    def __init__(self, name, statement, skip=None, ok=True, detail="", raises=False):
        self.name, self.statement = name, statement
        self.skip, self.ok, self.detail, self.raises = skip, ok, detail, raises

    def covers(self, tier, change):
        note(covers=self.name, tier=tier, paths=list(change.paths), docs=list(change.docs), base=change.base,
             plans=list(change.plans))
        if self.skip:
            return Skip(self.skip)

        def run(log):
            note(ran=self.name, log=str(log))
            if self.raises:
                raise ValueError("no such thing")
            return self.ok, self.detail
        return run


CHECKS = [{checks}]
'''


class GateCase(Repo):
    """Repo, with gate's globals pointed at it, an empty temporary check directory, and a disk with room."""

    def setUp(self):
        super().setUp()
        self.checks_dir = self.tmp / "checks"
        self.checks_dir.mkdir()
        self.record = self.tmp / "record.jsonl"
        self.target = self.root / "target"
        self.logs = self.target / "gate-logs"
        self.logs.mkdir(parents=True)
        for name, value in (("ROOT", self.root), ("LOGS", self.logs), ("SUMMARY", self.target / "gate-summary.txt"),
                            ("TARGET", self.target), ("CHECKS_DIR", self.checks_dir)):
            patcher = mock.patch.object(gate, name, value)
            patcher.start()
            self.addCleanup(patcher.stop)
        self.disk(500 * GB)

    def disk(self, free):
        patcher = mock.patch("os.statvfs", side_effect=statvfs(free))
        self.statvfs = patcher.start()
        self.addCleanup(patcher.stop)

    def module(self, name, *checks):
        """A fake check module NAME.py whose CHECKS are the `Check(...)` argument texts CHECKS."""
        text = FAKE.format(record=str(self.record), checks=", ".join(f"Check({c})" for c in checks))
        (self.checks_dir / f"{name}.py").write_text(textwrap.dedent(text))

    def standard(self):
        self.module("a", '"one", 1', '"nine", 9, skip="not at this tier"')
        self.module("b", '"six", 6, ok=False, detail="detail of six"')

    def records(self):
        if not self.record.exists():
            return []
        return [json.loads(line) for line in self.record.read_text().splitlines()]

    def ran(self):
        return [r["ran"] for r in self.records() if "ran" in r]

    def covered(self):
        return [r for r in self.records() if "covers" in r]

    def main(self, *argv):
        """(exit code, stdout, stderr) of gate.main(ARGV); a `sys.exit(message)` counts as Python prints it."""
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            try:
                code = gate.main(list(argv))
            except SystemExit as e:
                if isinstance(e.code, str):
                    err.write(e.code + "\n")
                    code = 1
                else:
                    code = e.code or 0
        return code, out.getvalue(), err.getvalue()

    def summary(self):
        path = self.target / "gate-summary.txt"
        return path.read_text().splitlines() if path.exists() else None

    def assert_refused(self, result, line):
        """RESULT, a main() result, is exit 1 with LINE (a regex) as the only stderr line, before any check or
        summary."""
        code, _, err = result
        self.assertEqual(code, 1)
        self.assertEqual(len(err.splitlines()), 1, err)
        self.assertRegex(err.splitlines()[0], line)
        self.assertEqual(self.records(), [], "no check is asked or run")
        self.assertIsNone(self.summary())


class RegistryTest(GateCase):
    def test_the_checks_of_every_module_in_statement_order(self):
        self.module("b", '"nine-b", 9', '"twelve", 12')
        self.module("a", '"nine-a", 9', '"one", 1')
        self.assertEqual([(c.statement, c.name) for c in gate.checks()],
                         [(1, "one"), (9, "nine-a"), (9, "nine-b"), (12, "twelve")])

    def test_a_new_module_joins_without_an_edit_of_the_gate(self):
        self.module("a", '"one", 1')
        self.assertEqual([c.name for c in gate.checks()], ["one"])
        self.module("c", '"three", 3')
        self.assertEqual([c.name for c in gate.checks()], ["one", "three"])

    @staticmethod
    def registered():
        with mock.patch.object(gate, "CHECKS_DIR", ROOT / "tools/gate/checks"):
            return gate.checks()

    def test_every_statement_is_covered_by_a_registered_check_in_statement_order(self):
        statements = [c.statement for c in self.registered()]
        self.assertEqual(sorted(set(statements)), list(STATEMENTS), "each statement has at least one check")
        self.assertEqual(statements, sorted(statements), "the checks run in statement order")

    def test_the_docs_checks_run_on_a_docs_only_change(self):
        tree = self.tmp / "docs-tree"
        shutil.copytree(DOCS_TREE, tree)
        git(tree, "init", "-q", "-b", "main")
        git(tree, "add", "-A")
        git(tree, "commit", "-q", "-m", "start")
        c = types.SimpleNamespace(paths=[DOCS_TREE_DOC], docs=[DOCS_TREE_DOC], base=self.start, plans=("p.md",))
        checks = [check for check in self.registered() if check.statement in DOCS_STATEMENTS]
        self.assertEqual({check.statement for check in checks}, set(DOCS_STATEMENTS))
        modules = [g for g in {id(g): g for g in (getattr(check.covers, "__globals__", {}) for check in checks)}.values()
                   if "ROOT" in g and pathlib.Path(g.get("__file__", "")).name == "docs.py"]
        self.assertEqual(len(modules), 1, "checks/docs.py's ROOT is pointed at the fixture tree")
        patcher = mock.patch.dict(modules[0], {"ROOT": tree})
        patcher.start()
        self.addCleanup(patcher.stop)
        for tier in ("task", "feature", "milestone"):
            for check in checks:
                if check.name in DOCS_SKIPS.get(tier, ()):
                    continue
                with self.subTest(tier=tier, check=check.name):
                    spec = check.covers(tier, c)
                    self.assertNotIsInstance(spec, self.change.Skip, getattr(spec, "reason", ""))
                    self.assertTrue(callable(spec))


class TierTest(GateCase):
    def test_every_check_is_asked_with_the_tier_and_the_change(self):
        self.standard()
        self.write("crates/a.rs", commit=True)
        self.write("docs/b.md")
        for tier, plan in (("task", ["--plan", "p.md"]), ("feature", ["--plan", "p.md", "q.md"]), ("milestone", [])):
            with self.subTest(tier=tier):
                self.record.unlink(missing_ok=True)
                self.main("--tier", tier, "--base", self.start, *plan)
                asked = self.covered()
                self.assertEqual([r["covers"] for r in asked], ["one", "six", "nine"])
                for r in asked:
                    self.assertEqual((r["tier"], r["paths"], r["docs"], r["base"], r["plans"]),
                                     (tier, ["crates/a.rs", "docs/b.md"], ["docs/b.md"], self.start, plan[1:]))

    def test_the_tier_is_required(self):
        self.standard()
        for argv in ([], ["--plan", "p.md"], ["--tier", "nope", "--plan", "p.md"]):
            with self.subTest(argv=argv):
                self.assert_refused(self.main(*argv), r"^gate: .*--tier")

    def test_the_task_and_feature_tiers_need_a_plan(self):
        self.standard()
        for tier in ("task", "feature"):
            with self.subTest(tier=tier):
                self.assert_refused(self.main("--tier", tier), r"^gate: no --plan$")

    def test_the_milestone_tier_needs_no_plan(self):
        self.standard()
        code, _, err = self.main("--tier", "milestone")
        self.assertEqual(err, "")
        self.assertEqual(self.ran(), ["one", "six"])
        self.assertEqual(code, 1, "six fails")

    def test_the_default_base_is_the_merge_base_with_origin_main(self):
        self.standard()
        self.write("mine.rs", commit=True)
        git(self.root, "checkout", "-q", "-b", "other", self.start)
        self.write("theirs.rs", commit=True)
        git(self.root, "update-ref", "refs/remotes/origin/main", "HEAD")
        git(self.root, "checkout", "-q", "main")
        self.main("--tier", "task", "--plan", "p.md")
        self.assertEqual({(r["base"], tuple(r["paths"])) for r in self.covered()}, {(self.start, ("mine.rs",))})

    def test_an_unknown_base_fails_before_anything_runs(self):
        self.standard()
        self.assert_refused(self.main("--tier", "task", "--base", "nope", "--plan", "p.md"),
                            r"^gate: unknown base: nope$")


class DiskTest(GateCase):
    def test_too_little_room_fails_before_anything_runs(self):
        self.standard()
        self.disk(40 * GB - 4096)
        self.assert_refused(self.main("--tier", "milestone"),
                            r"^gate: disk too full: 39 GB free, a gate needs about 40 GB$")

    def test_the_free_space_is_in_whole_gigabytes_rounded_down(self):
        self.standard()
        self.disk(12 * GB + GB // 2)
        self.assert_refused(self.main("--tier", "milestone"),
                            r"^gate: disk too full: 12 GB free, a gate needs about 40 GB$")

    def test_forty_gigabytes_are_enough(self):
        self.standard()
        self.disk(40 * GB)
        code, _, err = self.main("--tier", "milestone")
        self.assertEqual((code, err), (1, ""), "only six fails")
        self.assertEqual(self.ran(), ["one", "six"])

    def test_the_check_reads_the_targets_filesystem(self):
        self.standard()
        self.main("--tier", "milestone")
        paths = [pathlib.Path(call.args[0]) for call in self.statvfs.call_args_list]
        self.assertTrue(paths, "os.statvfs is read")
        self.assertTrue(any(self.target == p or self.target.is_relative_to(p) for p in paths), paths)


class SummaryTest(GateCase):
    def test_each_check_shows_pass_fail_or_its_skip_reason(self):
        self.standard()
        code, out, _ = self.main("--tier", "milestone")
        summary = self.summary()
        self.assertEqual(code, 1)
        self.assertEqual(summary[0], f"commit {self.head()}")
        self.assertEqual(summary[1], "tree clean")
        self.assertRegex(summary[2], r"^ 1 one\b.*\bpass\b")
        self.assertRegex(summary[3], r"^ 6 six\b.*\bfail\b.*detail of six\b")
        self.assertRegex(summary[4], r"^ 9 nine\b.*\bskipped: not at this tier\b")
        self.assertRegex(summary[-1], r"^gate fail\b")
        self.assertEqual(len(summary), 6)
        self.assertTrue(out.endswith("\n".join(summary) + "\n"), "the summary is printed last")

    def test_pass_and_skip_only_exit_zero(self):
        self.module("a", '"one", 1', '"nine", 9, skip="not at this tier"')
        code, _, _ = self.main("--tier", "milestone")
        self.assertEqual(code, 0)
        self.assertRegex(self.summary()[-1], r"^gate pass\b")

    def test_a_skipped_check_doesnt_run(self):
        self.standard()
        self.main("--tier", "milestone")
        self.assertNotIn("nine", self.ran())

    def test_a_check_logs_to_its_numbered_file(self):
        self.module("a", '"one", 1')
        self.main("--tier", "milestone")
        self.assertEqual([r["log"] for r in self.records() if "ran" in r], [str(self.logs / "01-one.log")])

    def test_an_exception_in_a_check_fails_it_and_the_rest_run(self):
        self.module("a", '"one", 1, raises=True', '"two", 2')
        code, _, _ = self.main("--tier", "milestone")
        self.assertEqual((code, self.ran()), (1, ["one", "two"]))
        self.assertRegex(self.summary()[2], r"^ 1 one\b.*\bfail\b.*ValueError: no such thing\b")
        self.assertRegex(self.summary()[3], r"^ 2 two\b.*\bpass\b")

    def test_a_dirty_tree_is_named(self):
        self.module("a", '"one", 1')
        self.write("untracked.rs")
        self.main("--tier", "milestone")
        self.assertEqual(self.summary()[:2], [f"commit {self.head()}", "tree dirty"])


class ToolTestsTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.tmp = pathlib.Path(tmp.name)

    @staticmethod
    def extras(argv):
        """The `--with` values between `uv run --no-project` and `python` of a discovery argv, checked for that shape."""
        argv = list(map(str, argv))
        assert argv[:3] == ["uv", "run", "--no-project"], argv
        end = argv.index("python")
        pairs = argv[3:end]
        assert len(pairs) % 2 == 0 and all(flag == "--with" for flag in pairs[::2]), argv
        return pairs[1::2]

    @classmethod
    def locations(cls, argvs):
        """{(directory, pattern)} of discovery argvs, each checked for the uv prefix."""
        found = set()
        for argv in argvs:
            argv = list(map(str, argv))
            cls.extras(argv)
            assert argv[argv.index("-m") + 1:argv.index("-m") + 3] == ["unittest", "discover"], argv
            found.add((pathlib.Path(argv[argv.index("-s") + 1]).resolve(), argv[argv.index("-p") + 1]))
        return found

    def test_x_runs_under_uv(self):
        self.assertEqual((ROOT / "x").read_text().splitlines()[0], "#!/usr/bin/env -S uv run --no-project --script")

    def test_every_tools_directory_with_tests_outside_testdata(self):
        for path in ("tools/a/test_one.py", "tools/a/test_two.py", "tools/b/c/test_three.py", "tools/a/testdata/test_no.py",
                     "tools/d/helper.py", "other/test_no.py"):
            (self.tmp / path).parent.mkdir(parents=True, exist_ok=True)
            (self.tmp / path).write_text("")
        self.assertEqual(self.locations(x.tool_test_argvs(self.tmp, [])),
                         {(self.tmp.resolve() / "tools/a", "test_*.py"), (self.tmp.resolve() / "tools/b/c", "test_*.py")})

    def with_packages(self):
        """A tree whose tools/hw names two packages of its lock (and comments), and tools/plain names none."""
        for path in ("tools/hw/test_hw.py", "tools/plain/test_plain.py"):
            (self.tmp / path).parent.mkdir(parents=True, exist_ok=True)
            (self.tmp / path).write_text("")
        (self.tmp / "env").mkdir()
        (self.tmp / "env/python-requirements.lock").write_text("anytree==2.13.0\npyusb==1.3.1\nzipp==3.23.0\n")
        (self.tmp / "tools/hw/test-packages.txt").write_text("# the packages the tests import\npyusb\n\nzipp\n")

    def argv_of(self, argvs, directory):
        [argv] = [list(map(str, a)) for a in argvs
                  if pathlib.Path(str(a[list(map(str, a)).index("-s") + 1])).resolve() == directory.resolve()]
        return argv

    def test_a_directory_names_its_extra_packages_pinned_from_the_lock(self):
        self.with_packages()
        argvs = x.tool_test_argvs(self.tmp, [])
        self.assertEqual(self.extras(self.argv_of(argvs, self.tmp / "tools/hw")), ["pyusb==1.3.1", "zipp==3.23.0"])
        self.assertEqual(self.extras(self.argv_of(argvs, self.tmp / "tools/plain")), [])
        given = x.tool_test_argvs(self.tmp, [str(self.tmp / "tools/hw/test_hw.py")])
        self.assertEqual(self.extras(self.argv_of(given, self.tmp / "tools/hw")), ["pyusb==1.3.1", "zipp==3.23.0"])

    def test_a_package_the_lock_lacks_is_a_one_line_error_naming_it(self):
        self.with_packages()
        (self.tmp / "tools/hw/test-packages.txt").write_text("pyusb\nnot-locked\n")
        with self.assertRaises(SystemExit) as cm:
            x.tool_test_argvs(self.tmp, [])
        self.assertIsInstance(cm.exception.code, str)
        self.assertNotIn("\n", cm.exception.code.strip())
        self.assertIn("not-locked", cm.exception.code)

    def test_given_paths(self):
        (self.tmp / "d").mkdir()
        (self.tmp / "d/test_one.py").write_text("")
        (self.tmp / "e").mkdir()
        self.assertEqual(self.locations(x.tool_test_argvs(ROOT, [str(self.tmp / "d/test_one.py"), str(self.tmp / "e")])),
                         {(self.tmp.resolve() / "d", "test_one.py"), (self.tmp.resolve() / "e", "test_*.py")})

    def test_the_command_runs_each_and_fails_when_one_fails(self):
        passing, failing = self.tmp / "p/test_passes.py", self.tmp / "f/test_fails.py"
        for path, body in ((passing, "self.assertTrue(True)"), (failing, "self.fail('no')")):
            path.parent.mkdir()
            path.write_text(f"import unittest\n\n\nclass T(unittest.TestCase):\n    def test_it(self):\n        {body}\n")

        def run(*paths):
            r = subprocess.run([ROOT / "x", "test-tools", *map(str, paths)], cwd=ROOT, stdin=subprocess.DEVNULL,
                               capture_output=True, text=True, timeout=WAIT)
            return r.returncode, r.stdout + r.stderr

        code, out = run(failing, passing)
        self.assertEqual(code, 1, out)
        self.assertEqual(out.count("Ran 1 test"), 2, "the passing tests run after the failing ones")
        self.assertEqual(run(passing)[0], 0)


class GateCommandTest(unittest.TestCase):
    def test_the_check_directory_is_tools_gate_checks(self):
        self.assertEqual(pathlib.Path(gate.CHECKS_DIR), ROOT / "tools/gate/checks")

    def test_the_arguments_reach_the_gate(self):
        """The native gate command (test_native_tools.py): gate.py under uv, never the container."""
        seen = []

        def record(argv, **_kw):
            seen.append(list(map(str, argv)))
            proc = mock.Mock()
            proc.wait.return_value = proc.poll.return_value = 0
            return proc

        def no_container(*_a, **_kw):
            raise AssertionError("the gate went to the container")

        import signal
        for sig in (signal.SIGTERM, signal.SIGINT, signal.SIGHUP):
            self.addCleanup(signal.signal, sig, signal.getsignal(sig))
        args = ["--tier", "task", "--base", "HEAD~1", "--plan", "p.md", "q.md"]
        with mock.patch.object(x.subprocess, "Popen", side_effect=record), \
                mock.patch.multiple(x, run_in_env_code=no_container, ensure_image=no_container), \
                mock.patch.object(sys, "argv", ["x", "gate", *args]), self.assertRaises(SystemExit) as e:
            x.main()
        self.assertEqual(e.exception.code, 0)
        self.assertEqual(len(seen), 1)
        script = seen[0].index(str(ROOT / "tools/gate/gate.py"))
        self.assertEqual(seen[0][script - 4:script], ["uv", "run", "--no-project", "--script"])
        self.assertEqual(seen[0][script + 1:], args)
        self.assertNotIn("podman", seen[0])


if __name__ == "__main__":
    unittest.main()
