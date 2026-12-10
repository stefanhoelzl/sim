"""The scoped gate (specs/planned/ci/scoped-gate.md): which check groups a change runs, the paths of a change, the skip
lists' file, and the speed check on another host. Each test guards a check skipped silently where a change reaches it
(tooling-guidelines.md)."""
import os, pathlib, shutil, subprocess, sys, unittest
from unittest import mock

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.dont_write_bytecode = True
sys.path.insert(0, str(ROOT / "tools/gate"))
sys.path.insert(0, str(ROOT / "tools/bench"))
import bench  # noqa: E402
import change  # noqa: E402
import gate  # noqa: E402
import scope  # noqa: E402
import speed  # noqa: E402

WORK = ROOT / "target/tool-tests/scope"
ROOT_WS, FW_WS = scope.workspace_group(""), scope.workspace_group("hardware/fw")
GROUPS = [ROOT_WS, FW_WS, scope.TOOL_TESTS, scope.DOCS]


class RunsTest(unittest.TestCase):
    """The tree's skip lists against the misses of the measurement (specs/planned/ci/scoping-measurement.md)."""

    @classmethod
    def setUpClass(cls):
        workspace = scope.workspace
        cls.scope = scope.load(ROOT, [workspace.load(ROOT, d) for d in workspace.discover(ROOT)])

    def running(self, paths):
        return [g for g in GROUPS if self.scope.runs(g, paths)]

    def test_each_miss_of_the_measurement_runs_its_group(self):
        misses = {
            # #[path] in fw-core and fw-protocol; the crate docs of fw-host and fw-core; a member's crate docs.
            "hardware/fw/tests/cover.rs": FW_WS, "hardware/fw/README.md": FW_WS,
            "hardware/fw/protocol/fw-protocol/README.md": FW_WS,
            # The path dependencies of hardware/fw.
            "crates/sim/src/lib.rs": FW_WS,
            "crates/sim-test-support/README.md": [ROOT_WS, FW_WS],
            # A coverage-exempt file, which workspace.load checks exists.
            "crates/sim-test-support/src/watchdog/abort.rs": scope.TOOL_TESTS,
            # The bench class's build inputs and the linker of every native build.
            "tools/bench/build.py": ROOT_WS, "tools/tool/arm_gcc.py": ROOT_WS, "sources/manifest.toml": ROOT_WS,
            "tools/linker/cc-mold": ROOT_WS,
            # What the tool tests read: every workspace manifest, the expected outputs, the reference entries.
            "crates/sim/Cargo.toml": scope.TOOL_TESTS, "bench/firmware/coremark/expected.txt": scope.TOOL_TESTS,
            "bench/reference/reference.json": scope.TOOL_TESTS,
        }
        for path, groups in misses.items():
            for group in groups if isinstance(groups, list) else [groups]:
                with self.subTest(path, group=group):
                    self.assertTrue(self.scope.runs(group, [path]))

    def test_a_path_on_no_list_runs_every_group(self):
        for path in ("x", "a-new-directory/file.txt", "tools/gate/gate.py"):
            with self.subTest(path):
                self.assertEqual(self.running([path]), GROUPS)
                self.assertEqual(self.running(["specs/README.md", path]), GROUPS)

    def test_an_empty_change_runs_only_the_docs(self):
        self.assertEqual(self.running([]), [scope.DOCS])

    def test_a_change_of_only_specs_runs_only_the_docs(self):
        self.assertEqual(self.running(["specs/README.md", "specs/planned/ci/scoped-gate.md"]), [scope.DOCS])

    def test_a_top_level_glob_stays_in_its_segment(self):
        # `*.md` is a top-level file only; a README in a crate is crate docs.
        self.assertEqual(self.running(["AGENTS.md"]), [scope.DOCS])
        self.assertIn(ROOT_WS, self.running(["crates/sim/README.md"]))

    def test_no_change_runs_every_group(self):
        # No ref main, or --full: there is no change.
        self.assertEqual(self.running(None), GROUPS)


class ScopeFileTest(unittest.TestCase):
    """The skip lists' file against the discovered workspaces."""

    EXEMPT = {"": [], "hardware/fw": []}

    def text(self, *tables):
        return "\n".join(f'{t}\nskip = ["specs/**"]\n' for t in tables)

    def test_a_table_per_workspace_and_the_tool_tests_load(self):
        loaded = scope.parse(self.text('[workspace."."]', '[workspace."hardware/fw"]', "[tool-tests]"), self.EXEMPT)
        self.assertFalse(loaded.runs(ROOT_WS, ["specs/a.md"]))

    def test_a_discovered_workspace_without_a_table_is_an_error(self):
        with self.assertRaisesRegex(scope.ScopeError, "hardware/fw"):
            scope.parse(self.text('[workspace."."]', "[tool-tests]"), self.EXEMPT)

    def test_a_table_naming_no_workspace_is_an_error(self):
        text = self.text('[workspace."."]', '[workspace."hardware/fw"]', '[workspace."hardware/gone"]', "[tool-tests]")
        with self.assertRaisesRegex(scope.ScopeError, "hardware/gone"):
            scope.parse(text, self.EXEMPT)


def git(cwd, *args):
    env = {**os.environ, "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1"}
    return subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@t", *args], cwd=cwd, env=env, check=True,
                          capture_output=True, text=True, timeout=60).stdout.strip()


class ChangeTest(unittest.TestCase):
    """The paths of a change on a scratch repository: the working tree against the base, and the untracked files."""

    def setUp(self):
        self.repo = WORK / self.id().rsplit(".", 1)[-1]
        shutil.rmtree(self.repo, ignore_errors=True)
        (self.repo / "crates/a").mkdir(parents=True)
        git(self.repo, "init", "-q", "-b", "main")
        for name in ("crates/a/lib.rs", "crates/a/old.rs", "README.md"):
            (self.repo / name).write_text(f"{name}\n")
        git(self.repo, "add", ".")
        git(self.repo, "commit", "-q", "-m", "base")
        git(self.repo, "checkout", "-q", "-b", "feature")
        self.base, _ = change.base(self.repo, full=False)

    def test_the_base_is_the_merge_base_with_main(self):
        point = git(self.repo, "rev-parse", "HEAD")
        git(self.repo, "checkout", "-q", "main")
        (self.repo / "on-main.txt").write_text("main moved on\n")
        git(self.repo, "add", "on-main.txt")
        git(self.repo, "commit", "-q", "-m", "main moves on")
        git(self.repo, "checkout", "-q", "feature")
        base, text = change.base(self.repo, full=False)
        self.assertNotEqual(git(self.repo, "rev-parse", "main"), point)
        self.assertEqual(base, point)
        self.assertIn("merge-base with main", text)
        self.assertEqual(change.paths(self.repo, base), [])

    def test_an_uncommitted_edit_an_untracked_file_and_a_deletion(self):
        (self.repo / "crates/a/lib.rs").write_text("edited\n")
        (self.repo / "new.txt").write_text("new\n")
        (self.repo / "README.md").unlink()
        self.assertEqual(sorted(change.paths(self.repo, self.base)), ["README.md", "crates/a/lib.rs", "new.txt"])

    def test_a_move_out_of_crates_lists_both_names(self):
        (self.repo / "tools").mkdir()
        git(self.repo, "mv", "crates/a/old.rs", "tools/old.rs")
        git(self.repo, "commit", "-q", "-m", "move")
        self.assertEqual(sorted(change.paths(self.repo, self.base)), ["crates/a/old.rs", "tools/old.rs"])

    def test_no_main_or_full_is_no_change(self):
        self.assertEqual(change.base(self.repo, full=True)[0], None)
        git(self.repo, "branch", "-q", "-m", "main", "trunk")
        self.assertEqual(change.base(self.repo, full=False)[0], None)


class SelectTest(unittest.TestCase):
    """gate.select: a group the change can't reach and a host-bound check on another host each come out as a skip
    with its reason, never as a check that runs."""

    SCOPE = scope.parse('[workspace."."]\nskip = ["specs/**"]\n[workspace."hardware/fw"]\nskip = ["crates/**"]\n'
                        '[tool-tests]\nskip = []\n', {"": [], "hardware/fw": []})

    def groups(self):
        def never(_log):
            raise AssertionError("ran")
        return [(ROOT_WS, [("fmt .", never), ("speed .", gate.host_bound(lambda _log: never(_log)))]),
                (FW_WS, [("fmt hardware/fw", never)]), (scope.DOCS, [("links", never)])]

    def test_an_unreached_group_and_another_host_are_skips_with_their_reasons(self):
        checks, skipped = gate.select(self.groups(), self.SCOPE, ["crates/a.rs"], lambda: "other host (CPU B)")
        self.assertEqual([name for name, _ in checks], ["fmt .", "links"])
        self.assertEqual(skipped, [("speed .", "other host (CPU B)"), ("fmt hardware/fw", "no change reaches it")])

    def test_the_same_host_runs_the_host_bound_check(self):
        checks, skipped = gate.select(self.groups(), self.SCOPE, None, lambda: None)
        self.assertEqual([name for name, _ in checks], ["fmt .", "speed .", "fmt hardware/fw", "links"])
        self.assertEqual(skipped, [])

    def test_the_workspaces_checks_mark_the_speed_check_host_bound(self):
        ws = next(w for w in (scope.workspace.load(ROOT, d) for d in scope.workspace.discover(ROOT)) if w.speed)
        bound = [name for name, check in gate.workspace_checks(ws, "gate") if getattr(check, "host_bound", False)]
        self.assertEqual(bound, ["speed ."])


def numbers(**tools):
    return {"tools": {**{t: f"{t} 1.0" for t in bench.TOOLS}, **tools}, "elfs": {"coremark": "0" * 64},
            "benchmarks": {"coremark": {"generated": 1_000, "rust": 10}}}


class HostTest(unittest.TestCase):
    """The speed check on a host with another CPU model is skipped before it measures; on the same CPU it runs."""

    def test_another_cpu_skips_before_measuring(self):
        with mock.patch.object(bench, "measure", side_effect=AssertionError("measured")):
            reason = speed.host_skip(lambda: bench.text(numbers(cpu="CPU A")), lambda: "CPU B")
        self.assertEqual(reason, "other host (CPU B)")

    def test_the_same_cpu_with_another_rustc_runs_and_fails(self):
        tree = bench.text(numbers(cpu="CPU A"))
        self.assertIsNone(speed.host_skip(lambda: tree, lambda: "CPU A"))
        ok, detail = speed.judge(bench.parse(tree), numbers(cpu="CPU A", rustc="rustc 2.0"), "no local main")
        self.assertFalse(ok)
        self.assertIn(speed.ANEW, detail)

    def test_an_unparsable_file_runs_and_fails(self):
        self.assertIsNone(speed.host_skip(lambda: "not toml [", lambda: "CPU B"))
        ok, detail = speed.judge(speed.numbers(lambda: "not toml ["), numbers(), "no local main")
        self.assertFalse(ok)
        self.assertIn(speed.ANEW, detail)


if __name__ == "__main__":
    unittest.main()
