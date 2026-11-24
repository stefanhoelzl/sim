"""Unit tests of the parts of checks/rust.py that the oracle tests (test_rust_checks.py) leave to the implementation:
the nextest config check, the retry in a workspace's own report directory, the instrumented build's record, the
cleanup of an unknown build and of the proc-macro users, the selection of the platform type-check, `--no-tests`, and
what cargo-machete reads. Each runs on the oracle tests' fixture with their fake cargo (test_rust_checks.RustChecks).
Run with `./x test-tools tools/gate/test_rust_parts.py`."""
import os, pathlib, unittest
from unittest import mock

import change, gate
from test_gate import write_junit
from test_rust_checks import FW_CRATES, FW_TESTED, IO_TOUCHED, PLATFORMS, ROOT_CRATES, ROOT_TESTED, RustChecks, git, values


class Parts(RustChecks):
    def empty_log(self, name):
        """An empty log file NAME, as the frame gives a run spec (gate.run_check)."""
        log = self.logs / name
        log.write_text("")
        return log


class NextestConfigsTest(Parts):
    """Each workspace's nextest config is checked as the gate uses it, in one line naming the file."""

    def edit(self, path, old, new):
        text = (self.root / path).read_text()
        self.assertIn(old, text)
        (self.root / path).write_text(text.replace(old, new, 1))

    def ws(self, ws_dir):
        return gate.workspace.load(self.root, ws_dir)

    def test_the_fixture_configs_pass(self):
        for ws_dir in ("", "fw"):
            self.assertEqual(self.rust.nextest_configs(self.ws(ws_dir)), (True, ""))

    def test_a_profile_without_its_junit_report_fails_in_one_line(self):
        self.edit("fw/.config/nextest.toml", '[profile.props]\njunit.path = "junit.xml"',
                  '[profile.props]\njunit.path = "r.xml"')
        self.assertEqual(self.rust.nextest_configs(self.ws("fw")),
                         (False, 'fw/.config/nextest.toml: [profile.props] needs junit.path = "junit.xml"'))
        (self.root / ".config/nextest.toml").write_text("profile = 1\n")
        self.assertEqual(self.rust.nextest_configs(self.ws("")),
                         (False, '.config/nextest.toml: [profile.default] needs junit.path = "junit.xml"'))

    def test_a_class_without_its_filter_or_a_missing_config_fails_in_one_line(self):
        self.edit("fw/.config/nextest.toml", 'default-filter = "binary(compile)"', "")
        self.assertEqual(self.rust.nextest_configs(self.ws("fw")),
                         (False, "fw/.config/nextest.toml: [profile.compile] has no default-filter"))
        (self.root / ".config/nextest.toml").unlink()
        self.assertEqual(self.rust.nextest_configs(self.ws("")),
                         (False, ".config/nextest.toml: No such file or directory"))

    def test_a_failing_config_fails_tests_and_coverage_and_coverage_runs_nothing_there(self):
        self.edit("fw/.config/nextest.toml", 'default-filter = "binary(compile)"', "")
        expected = (False, "fw/.config/nextest.toml: [profile.compile] has no default-filter")
        self.assertEqual(self.run_check("coverage", "feature", "Cargo.toml"), expected)
        self.assertFalse(self.calls("fw"), "no coverage command in the workspace whose config fails")
        self.assertTrue(self.calls("", "llvm-cov"), "the other workspace still runs")
        self.assertEqual(self.run_check("tests", "feature", "Cargo.toml"), expected)
        self.assertTrue(self.calls("fw", "nextest"), "the tests still run every part")


class TestsTest(Parts):
    def test_a_property_timeout_retries_against_the_report_of_its_workspace(self):
        junit, calls = self.root / "fw/target/nextest/props/junit.xml", []

        def run(_log, argv, env=None, cwd=None):
            argv = [str(a) for a in argv]
            calls.append((argv, cwd))
            if cwd != self.root / "fw" or "props" not in argv:
                return 0
            if "--exact" in argv:
                write_junit(junit, slow=(2.0, None))
                return 0
            write_junit(junit, slow=(180.0, "test timeout"))
            return 100

        spec = self.covers("tests", "feature", "Cargo.toml")
        with mock.patch.object(gate, "run", run):
            ok, detail = spec(self.empty_log("02-tests.log"))
        self.assertEqual((ok, detail), (True, "retried after timeout: slow (180.0 s, retry 2.0 s)"))
        retry = [argv for argv, cwd in calls if "--exact" in argv]
        self.assertEqual(len(retry), 1)
        self.assertEqual(values(retry[0], "-P"), ["props"])

    def test_the_property_class_builds_in_the_props_profile_and_the_compile_class_in_the_default(self):
        self.passes("tests", "feature", "Cargo.toml")
        for call in self.calls(sub="nextest"):
            profile = values(call["argv"], "-P")
            self.assertEqual(values(call["argv"], "--cargo-profile"), ["props"] if profile == ["props"] else [])

    def test_an_emptied_filter_fails_a_run_of_every_tested_crate_but_not_of_some(self):
        self.passes("tests", "feature", "crates/fx-io/src/lib.rs")
        self.assertTrue(all("--no-tests=fail" in c["argv"] for c in self.calls(sub="nextest")))
        self.passes("tests", "task", "crates/fx-io/src/lib.rs")
        self.assertTrue(all("--no-tests=pass" in c["argv"] for c in self.calls(sub="nextest")))
        self.passes("coverage", "task", "Cargo.toml")
        self.assertTrue(all("--no-tests=fail" in c["argv"] for c in self.calls(sub="llvm-cov") if "nextest" in c["argv"]),
                        "a workspace-wide path touches every crate")


class CoverageTest(Parts):
    def built_record(self, ws_dir=""):
        return self.rust.built_tree_file(gate.workspace.load(self.root, ws_dir))

    def test_the_report_lies_next_to_the_log_and_a_stale_one_cannot_pass(self):
        self.passes("coverage", "task", "crates/fx-io/src/lib.rs")
        [run] = [c for c in self.calls("", "llvm-cov") if "nextest" in c["argv"]]
        out = pathlib.Path(values(run["argv"], "--output-path")[0])
        self.assertEqual(out, self.logs / "04-coverage-root.json")
        self.assertTrue(out.exists())
        spec = self.covers("coverage", "task", "crates/fx-io/src/lib.rs")
        with mock.patch.object(gate, "run", return_value=0):  # every command passes, and none writes a report
            self.assertEqual(spec(self.empty_log("04-coverage.log")), (False, "cargo llvm-cov wrote no coverage report"))
        self.assertFalse(out.exists(), "the report of the earlier run is gone")

    def test_the_built_tree_is_recorded_only_after_a_good_run_and_its_loss_cleans_everything(self):
        self.passes("coverage", "task", "crates/fx-io/src/lib.rs")
        self.assertEqual(self.built_record().read_text().strip(), git(self.root, "rev-parse", "HEAD^{tree}"))
        self.assertTrue(self.built_record().is_relative_to(self.root / "target"))
        self.assertFalse(self.built_record().is_relative_to(self.root / "target/native"), "outside cargo's target directory")
        os.environ["FAKE_CARGO_FAIL_ON"] = "--no-clean"
        self.assertFalse(self.run_check("coverage", "task", "crates/fx-io/src/lib.rs")[0])
        self.assertFalse(self.built_record().exists(), "an interrupted or failed run leaves the build unknown")
        os.environ.pop("FAKE_CARGO_FAIL_ON")
        self.passes("coverage", "task", "crates/fx-io/src/lib.rs")
        self.assertTrue(any("--workspace" in c["argv"] and "clean" in c["argv"] for c in self.calls("")))

    def test_a_built_tree_git_cant_read_cleans_everything(self):
        self.passes("coverage", "task", "crates/fx-io/src/lib.rs")
        self.built_record().write_text("0" * 40 + "\n")
        self.passes("coverage", "task", "crates/fx-io/src/lib.rs")
        cleans = [c["argv"] for c in self.calls("") if "clean" in c["argv"]]
        self.assertEqual([values(argv, "-p") for argv in cleans], [[]])
        self.assertIn("--workspace", cleans[0])

    def test_the_users_of_a_proc_macro_are_cleaned_on_every_run(self):
        self.write("crates/fx-core/Cargo.toml", (self.root / "crates/fx-core/Cargo.toml").read_text()
                   + "\n[lib]\nproc-macro = true\n")
        self.passes("coverage", "task", "crates/fx-io/src/lib.rs")
        self.passes("coverage", "task", "crates/fx-io/src/lib.rs")
        cleans = [c["argv"] for c in self.calls("") if "clean" in c["argv"] and "--profraw-only" not in c["argv"]]
        self.assertEqual([set(values(argv, "-p")) for argv in cleans], [{"fx-io", "fx-tool"}])
        self.assertEqual(values(cleans[0], "--target-dir"), [str(self.root / "target/native/llvm-cov-target")])

    def test_worktree_tree_sees_a_change_and_tree_diff_paths_names_it(self):
        head = git(self.root, "rev-parse", "HEAD^{tree}")
        self.assertEqual(self.rust.worktree_tree(), head)
        self.write("new.txt", "")
        changed = self.rust.worktree_tree()
        self.assertNotEqual(changed, head)
        self.assertEqual(self.rust.tree_diff_paths(head, changed), ["new.txt"])
        self.assertEqual(self.rust.tree_diff_paths(changed, changed), [])
        self.assertIsNone(self.rust.tree_diff_paths("0" * 40, changed))

    def test_a_git_step_that_fails_leaves_the_worktree_tree_unknown(self):
        for failing in ("read-tree", "add", "write-tree"):
            real = change.git

            def fake(root, *args, failing=failing, **kw):
                return (128, "") if args[0] == failing else real(root, *args, **kw)

            with self.subTest(failing=failing), mock.patch.object(change, "git", side_effect=fake):
                self.assertIsNone(self.rust.worktree_tree())


class SelectionTest(Parts):
    def test_the_platform_type_check_leaves_the_harness_only_crates_out(self):
        self.passes("build", "feature", "Cargo.toml")
        for triple in PLATFORMS:
            [check] = [c for c in self.calls("") if self.targets(c) == [triple]]
            self.assertEqual(self.selected(check, ROOT_CRATES), set(ROOT_CRATES) - {"fx-tool"})

    def test_each_workspace_builds_into_its_own_target_directory(self):
        self.passes("build", "task", "Cargo.toml")
        dirs = {c["cwd"]: c["target_dir"] for c in self.calls(sub="build")}
        self.assertEqual(dirs, {str(self.root): str(self.root / "target/native"),
                                str(self.root / "fw"): str(self.root / "target/native/workspace/fw")})

    def test_machete_reads_the_member_directories_only(self):
        self.passes("unused-deps", "milestone", "Cargo.toml")
        [root] = self.calls("", "machete")
        self.assertEqual(root["argv"][2:], [str(self.root / d) for d in sorted(ROOT_CRATES.values())])

    def test_a_changed_deny_toml_runs_licenses_at_the_task_tier(self):
        self.passes("licenses", "task", "fw/deny.toml")
        self.assertTrue(self.calls("fw", "deny"))

    def test_the_selected_crates_count_and_no_other(self):
        self.passes("doctests", "milestone", "Cargo.toml")
        self.assertEqual(self.union(self.calls("", "test"), ROOT_CRATES), ROOT_TESTED)
        self.assertEqual(self.union(self.calls("fw", "test"), FW_CRATES), FW_TESTED)
        self.passes("doctests", "task", "crates/fx-io/src/lib.rs")
        self.assertEqual(self.union(self.calls("", "test"), ROOT_CRATES), IO_TOUCHED)

    def test_a_workspace_without_members_counts_as_none_beside_one_with(self):
        self.write("empty/Cargo.toml", "[workspace]\nmembers = []\n")
        self.passes("build", "task", "Cargo.toml")
        self.assertFalse(self.calls("empty"))


class DocExamplesTest(Parts):
    """The Markdown examples run as the doctests of the workspace data's `doc-examples` crate (gate-tiers.md, "What
    moves to `legacy/tools/`"): at the task tier when the change holds docs, always at the feature and milestone
    tiers; without such a crate they skip with `no doc-examples crate`."""

    def name_examples_crate(self, crate):
        manifest = self.root / "Cargo.toml"
        text = manifest.read_text()
        self.assertIn('coverage-exempt = ["fx-tool"]\n', text)
        manifest.write_text(text.replace('coverage-exempt = ["fx-tool"]\n',
                                         f'coverage-exempt = ["fx-tool"]\ndoc-examples = "{crate}"\n'))

    def doctested(self, ws_dir, members):
        return self.union(self.calls(ws_dir, "test"), members)

    def test_a_docs_change_at_the_task_tier_runs_the_examples_crate(self):
        self.name_examples_crate("fx-tool")
        ok, detail = self.run_check("doctests", "task", "docs/guide.md")
        self.assertEqual((ok, detail), (True, ""))
        self.assertEqual(self.doctested("", ROOT_CRATES), {"fx-tool"})
        self.assertEqual(self.calls("fw"), [])

    def test_a_task_without_docs_runs_only_the_touched_crates(self):
        self.name_examples_crate("fx-tool")
        self.passes("doctests", "task", "crates/fx-io/src/lib.rs")
        self.assertEqual(self.doctested("", ROOT_CRATES), IO_TOUCHED)

    def test_the_feature_and_milestone_tiers_always_run_the_examples_crate(self):
        self.name_examples_crate("fx-tool")
        for tier in ("feature", "milestone"):
            with self.subTest(tier=tier):
                self.passes("doctests", tier, "crates/fx-io/src/lib.rs")
                self.assertEqual(self.doctested("", ROOT_CRATES), ROOT_TESTED | {"fx-tool"})
                self.assertEqual(self.doctested("fw", FW_CRATES), FW_TESTED)

    def test_without_an_examples_crate_a_docs_only_task_skips_naming_it(self):
        self.assertEqual(self.skips("doctests", "task", "docs/guide.md"), "no doc-examples crate")
        self.assertEqual(self.skips("doctests", "task", "tools/gate/gate.py"), "no touched crate with tests")

    def test_without_an_examples_crate_the_other_doctests_run_and_say_so(self):
        ok, detail = self.run_check("doctests", "feature", "crates/fx-io/src/lib.rs")
        self.assertEqual((ok, detail), (True, "skipped: no doc-examples crate"))
        ok, detail = self.run_check("doctests", "task", "crates/fx-io/src/lib.rs")
        self.assertEqual((ok, detail), (True, ""))


if __name__ == "__main__":
    unittest.main()
