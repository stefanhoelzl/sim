"""The diff cut and the verdict of `./x mutants`: a cut that keeps a file cargo-gamma refuses or drops a changed one,
a verdict that counts a timeout as a kill or leaves a survivor out of survived.txt, and a run under the watchdog's
limits, whose aborts count as kills, would each pass a milestone's missing tests silently."""
import json, pathlib, shutil, sys, types, unittest, uuid
from unittest import mock

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import mutants  # noqa: E402

ROOT = mutants.ROOT


def file_diff(path, hunks=("@@ -1,2 +1,3 @@\n a\n+b\n c\n",)):
    """The `git diff` text of a change to the file PATH with HUNKS."""
    return (f"diff --git a/{path} b/{path}\nindex 1111111..2222222 100644\n--- a/{path}\n+++ b/{path}\n"
            + "".join(hunks))


class CutTest(unittest.TestCase):
    """cut(diff, the workspace-relative `src/` directories of the packages gamma.toml names) -> the diff of the files
    below them."""

    def test_only_the_files_below_a_named_packages_src_stay_with_their_hunks(self):
        kept = file_diff("crates/a/src/x/lib.rs", ("@@ -1,2 +1,3 @@\n a\n+b\n c\n",
                                                   "@@ -10,3 +11,2 @@\n d\n-e\n f\n"))
        diff = (file_diff("crates/a/tests/t.rs") + kept + file_diff("crates/b/src/lib.rs")
                + file_diff("crates/a/Cargo.toml"))
        self.assertEqual(mutants.cut(diff, ["crates/a/src"]), kept)

    def test_an_empty_cut_is_empty(self):
        self.assertEqual(mutants.cut(file_diff("crates/b/src/lib.rs"), ["crates/a/src"]), "")
        self.assertEqual(mutants.cut("", ["crates/a/src"]), "")


def mutant(status, line, mutator, reason=None, description="replace a with b", column=5):
    """One mutant of a gamma-report.json: its status, `statusReason`, and `description` (None: no key)."""
    m = {"id": f"{line}-{column}-{mutator}", "mutatorName": mutator, "status": status,
         "location": {"start": {"line": line, "column": column}, "end": {"line": line, "column": column + 3}}}
    if reason is not None:
        m["statusReason"] = reason
    if description is not None:
        m["description"] = description
    return m


# Each kind of outcome once, the files and the mutants within them out of order. cargo-gamma-lib's report.rs: a
# timeout and an out-of-memory mutant export as `Survived`, a not-built mutant, a flake, and a suppression as
# `Ignored`, each told apart by its statusReason.
REPORT = {"schemaVersion": "2", "files": {
    "src/z.rs": {"language": "rust", "source": "", "mutants": [
        mutant("Pending", 9, "relational.lt_to_le", description=None),
        mutant("Killed", 1, "arith.add_to_sub", reason="failed `t::a`"),
    ]},
    "src/a.rs": {"language": "rust", "source": "", "mutants": [
        mutant("Ignored", 30, "stmt.delete", reason="not built: the build could not be converged"),
        mutant("Survived", 20, "literal.int_zero", reason="timed out: the test run exceeded its budget"),
        mutant("CompileError", 3, "iter.max_to_min", reason="rustc E0599: no method"),
        mutant("Survived", 4, "bool.and_to_or", description="replace a && b with a || b", column=12),
        mutant("NoCoverage", 25, "fn_value.default", reason="no selected runtime test reached this mutation site"),
        mutant("Ignored", 7, "relational.eq_to_ne", reason="suppressed by directive: the cache"),
        mutant("Survived", 4, "stmt.delete", reason="out of memory: 2 GiB", column=3),
        mutant("Ignored", 40, "arith.mul_to_div", reason="flaky: t::b failed without the mutant"),
        mutant("Survived", 50, "literal.int_one", description=None),
    ]},
}}


class VerdictTest(unittest.TestCase):
    """verdict(name, workspace directory, cargo-gamma's exit code, artifact directory) -> (ok, line), and
    survived.txt in the artifact directory."""

    def setUp(self):
        self.out = ROOT / "target/test-mutants" / uuid.uuid4().hex[:8]
        self.out.mkdir(parents=True)
        self.addCleanup(shutil.rmtree, self.out, True)
        self.rel = self.out.relative_to(ROOT)

    def write(self, report):
        (self.out / "gamma-report.json").write_text(json.dumps(report))

    def test_every_outcome_counted_and_every_one_but_a_kill_unviable_or_suppression_listed(self):
        self.write(REPORT)
        ok, line = mutants.verdict("hardware-fw", "hardware/fw", 0, self.out)
        self.assertFalse(ok)
        self.assertEqual(line, "hardware-fw: 1 killed, 2 survived, 1 timed out, 1 out of memory, 1 no coverage, "
                               "1 pending, 1 not built, 1 flaky, 1 unviable, 1 suppressed; "
                               f"survivors: {self.rel}/survived.txt")
        self.assertEqual((self.out / "survived.txt").read_text().splitlines(), [
            "hardware/fw/src/a.rs:4:3: out of memory: 2 GiB [stmt.delete]",
            "hardware/fw/src/a.rs:4:12: replace a && b with a || b [bool.and_to_or]",
            "hardware/fw/src/a.rs:20:5: timed out: the test run exceeded its budget [literal.int_zero]",
            "hardware/fw/src/a.rs:25:5: no selected runtime test reached this mutation site [fn_value.default]",
            "hardware/fw/src/a.rs:30:5: not built: the build could not be converged [stmt.delete]",
            "hardware/fw/src/a.rs:40:5: flaky: t::b failed without the mutant [arith.mul_to_div]",
            "hardware/fw/src/a.rs:50:5: [literal.int_one]",
            "hardware/fw/src/z.rs:9:5: [relational.lt_to_le]",
        ])

    def test_kills_unviable_and_suppressed_mutants_alone_pass(self):
        files = {"src/a.rs": {"language": "rust", "source": "", "mutants": [
            mutant("Killed", 1, "arith.add_to_sub", reason="failed `t::a`"),
            mutant("CompileError", 2, "iter.max_to_min"),
            mutant("Ignored", 3, "stmt.delete", reason="suppressed by directive: equivalent", description=None)]}}
        self.write({"schemaVersion": "2", "files": files})
        ok, line = mutants.verdict("root", "", 0, self.out)
        self.assertTrue(ok)
        self.assertEqual(line, "root: 1 killed, 0 survived, 0 timed out, 0 out of memory, 0 no coverage, 0 pending, "
                               "0 not built, 0 flaky, 1 unviable, 1 suppressed")
        self.assertEqual((self.out / "survived.txt").read_text(), "")

    def test_a_failed_run_fails_without_reading_the_report_in_its_directory(self):
        # An earlier run's report, every mutant killed: read, it would pass.
        self.write({"schemaVersion": "2", "files": {"src/a.rs": {"language": "rust", "source": "", "mutants": [
            mutant("Killed", 1, "arith.add_to_sub", reason="failed `t::a`")]}}})
        ok, line = mutants.verdict("root", "", 3, self.out)
        self.assertFalse(ok)
        self.assertEqual(line, f"root: cargo-gamma failed with exit 3; {self.rel}/console.log")
        self.assertFalse((self.out / "survived.txt").exists())

    def test_a_rerun_passes_every_listed_mutant_and_keeps_the_full_runs_list(self):
        # cargo-gamma's --only-survivors reruns plain survivors alone (cargo-gamma-lib's elements/digest.rs): the
        # rerun names every listed mutant by its ID, a timeout and an uncovered one included.
        self.write(REPORT)
        mutants.verdict("root", "", 0, self.out)
        full = (self.out / "survived.txt").read_text()
        mutants.empty(self.out, survivors=True)
        ids = mutants.rerun_ids(self.out, "")
        self.assertEqual(ids, ["4-3-stmt.delete", "4-12-bool.and_to_or", "20-5-literal.int_zero",
                               "25-5-fn_value.default", "30-5-stmt.delete", "40-5-arith.mul_to_div",
                               "50-5-literal.int_one", "9-5-relational.lt_to_le"])
        args = mutants.tool_args("cargo-gamma", self.out, "root", ids)
        self.assertEqual([v for a, v in zip(args, args[1:]) if a == "--mutant"], ids)
        self.assertNotIn("--in-diff", args)
        self.assertEqual(args[args.index("--artifact-dir") + 1], str(self.out / "rerun"))
        # The rerun kills the survivor at a.rs:4:12; the rest survive again.
        rerun = json.loads(json.dumps(REPORT))
        for m in rerun["files"]["src/a.rs"]["mutants"]:
            if m["id"] == "4-12-bool.and_to_or":
                m.update(status="Killed", statusReason="failed `t::c`")
        (self.out / "rerun/gamma-report.json").write_text(json.dumps(rerun))
        ok, line = mutants.verdict("root", "", 0, self.out / "rerun", self.out / "survived-rerun.txt")
        self.assertFalse(ok)
        self.assertTrue(line.startswith("root: 2 killed, 1 survived, 1 timed out, "), line)
        self.assertEqual((self.out / "survived.txt").read_text(), full)
        rerun_list = (self.out / "survived-rerun.txt").read_text().splitlines()
        self.assertEqual(rerun_list, [s for s in full.splitlines() if ":4:12:" not in s])


class SwitchTest(unittest.TestCase):
    def test_cargo_gammas_environment_lifts_the_watchdogs_limits(self):
        run, tool = mock.Mock(return_value=True), mutants.tool
        with mock.patch.object(tool.gamma, "path", return_value="cargo-gamma"), \
                mock.patch.object(tool.gamma, "env", return_value=[]), \
                mock.patch.object(tool.mold, "env", return_value=[]), \
                mock.patch.object(tool.testfloat, "env", return_value=[]), \
                mock.patch.object(mutants.workspace, "discover", return_value=[""]), \
                mock.patch.object(mutants.workspace, "load", return_value=types.SimpleNamespace(dir="")), \
                mock.patch.object(mutants, "src_dirs", return_value=[]), \
                mock.patch.object(mutants, "run_workspace", run):
            self.assertEqual(mutants.main(["--base", "main"]), 0)
        self.assertEqual(run.call_args.args[-1]["SIM_WATCHDOG_MUTANTS"], "1")  # the name watchdog.rs reads


if __name__ == "__main__":
    unittest.main()
