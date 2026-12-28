"""The scoped gate (specs/architecture/testing.md, "The scoped gate and CI"): which check groups a change runs, the
paths of a change, the skip lists' file. Each test guards a check skipped silently where a change reaches it
(tooling-guidelines.md)."""
import os, pathlib, shutil, subprocess, sys, unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.dont_write_bytecode = True
sys.path.insert(0, str(ROOT / "tools/gate"))
sys.path.insert(0, str(ROOT / "tools/bench"))
import change  # noqa: E402
import gate  # noqa: E402
import scope  # noqa: E402

WORK = ROOT / "target/tool-tests/scope"
ROOT_WS, FW_WS = scope.workspace_group(""), scope.workspace_group("hardware/fw")
GROUPS = [ROOT_WS, FW_WS, scope.TOOL_TESTS, scope.DOCS]


class RunsTest(unittest.TestCase):
    """The tree's skip lists against the misses of the measurement (specs/planned/ci/scoping-measurement.md at
    53b89502d)."""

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

    def test_the_bench_machine_s_files_that_a_tool_test_reads_run_the_tool_tests(self):
        """Guards: a change of a file under crates/ that a tool test reads skipping the tool tests
        (tools/bench/test_expected.py reads list.rs, tools/bench/test_sig_traces.py the traces), and the rest of
        crates/ running them for no reason."""
        for path in ("crates/sim-model-bench/tests/benchmarks/list.rs",
                     "crates/sim-model-bench/tests/data/sig-traces.txt",
                     "crates/sim-model-bench/tests/data/dma-traces.txt"):
            with self.subTest(path):
                self.assertTrue((ROOT / path).is_file())
                self.assertIn(scope.TOOL_TESTS, self.running([path]))
        for path in ("crates/sim/src/lib.rs", "crates/sim-engine/examples/hello.rs",
                     "crates/sim-arch-armv8m/tests/isa/main.rs", "crates/sim-arch-armv8m/tests/exceptions/main.rs",
                     "crates/sim-engine/tests/cuts/cases.rs", "crates/sim/tests/compile/main.rs",
                     "crates/sim-model-bench/tests/unit/main.rs", "crates/sim-test-support/README.md"):
            with self.subTest(path):
                self.assertNotIn(scope.TOOL_TESTS, self.running([path]))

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

    def test_the_capture_boards_run_on_their_library_their_data_and_x_alone(self):
        # The library, a board's data, a board's checked-in pin assignment, and the runner reach the boards' builds.
        for path in ("hardware/boards/lib/src/place.py", "hardware/boards/uv.lock",
                     "hardware/boards/stm32u585/src/units.py", "hardware/boards/stm32u585/build/pins.json", "x"):
            with self.subTest(path):
                self.assertTrue(self.scope.runs(scope.BOARD, [path]))
        # And the simulator's code, the firmware, the docs, and no change at all don't.
        for paths in (["crates/sim/src/lib.rs"], ["hardware/fw/Cargo.toml"], ["specs/README.md", "AGENTS.md"], []):
            with self.subTest(paths):
                self.assertFalse(self.scope.runs(scope.BOARD, paths))
        # A change of the boards alone runs neither the firmware's checks nor the tool tests.
        self.assertEqual(self.running(["hardware/boards/lib/src/place.py", "hardware/boards/stm32u585/src/units.py"]),
                         [scope.DOCS])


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
    """gate.select: each check of a group the change can't reach comes out as a skip with its reason, never as a
    check that runs."""

    SCOPE = scope.parse('[workspace."."]\nskip = ["specs/**"]\n[workspace."hardware/fw"]\nskip = ["crates/**"]\n'
                        '[tool-tests]\nskip = []\n', {"": [], "hardware/fw": []})

    def groups(self):
        def never(_log):
            raise AssertionError("ran")
        return [(ROOT_WS, [("fmt .", never)]),
                (FW_WS, [("fmt hardware/fw", never)]), (scope.DOCS, [("links", never)])]

    def test_an_unreached_group_is_a_skip_with_its_reason(self):
        checks, skipped = gate.select(self.groups(), self.SCOPE, ["crates/a.rs"])
        self.assertEqual([name for name, _ in checks], ["fmt .", "links"])
        self.assertEqual(skipped, [("fmt hardware/fw", "no change reaches it")])


if __name__ == "__main__":
    unittest.main()
