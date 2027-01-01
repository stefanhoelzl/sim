"""The verdict of `./x coverage`: a file below 100 % regions fails and its uncovered regions are reported; a report
without a file of the measured crates fails. The marks of the unit tests' watchdog: a test binary without one fails."""
import json, pathlib, sys, unittest

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import coverage  # noqa: E402

ROOT = "/repo"


def summary(*files):
    """A `cargo llvm-cov --json --summary-only` report of FILES, each (path, covered regions, regions)."""
    return {"data": [{"files": [{"filename": f"{ROOT}/{path}", "summary": {"regions": {"covered": c, "count": n}}}
                                for path, c, n in files]}]}


def export(*functions):
    """A full llvm-cov export of FUNCTIONS, each (file, [(line, column, count)]): one code region per entry."""
    return {"data": [{"functions": [{"filenames": [f"{ROOT}/{file}"],
                                     "regions": [[line, col, line, col + 5, count, 0, 0, 0] for line, col, count in regions]}
                                    for file, regions in functions]}]}


def counted(path):
    return path.startswith("crates/a/")


class CoverageVerdictTest(unittest.TestCase):
    def test_every_file_at_full_coverage_passes(self):
        ok, _, lines = coverage.coverage_verdict(summary(("crates/a/src/lib.rs", 4, 4), ("crates/b/src/lib.rs", 1, 9)),
                                             lambda: self.fail("no export needed"), ROOT, counted)
        self.assertEqual((ok, lines), (True, []))

    def test_a_file_below_full_coverage_fails_and_names_its_uncovered_regions(self):
        full = export(("crates/a/src/lib.rs", [(3, 1, 2), (7, 5, 0)]),
                      ("crates/a/src/lib.rs", [(3, 1, 1), (7, 5, 0)]))  # a second copy of the function, as one per binary
        ok, detail, lines = coverage.coverage_verdict(summary(("crates/a/src/lib.rs", 1, 2), ("crates/a/src/x.rs", 3, 3)),
                                                  lambda: full, ROOT, counted)
        self.assertFalse(ok)
        self.assertIn("crates/a/src/lib.rs", detail)
        self.assertEqual(lines, ["crates/a/src/lib.rs: 1 of 2 regions", "  crates/a/src/lib.rs:7:5-7:10"])

    def test_a_region_only_another_copy_ran_is_still_uncovered(self):
        full = export(("crates/a/src/lib.rs", [(3, 1, 1), (7, 5, 0)]), ("crates/a/src/lib.rs", [(3, 1, 0), (7, 5, 1)]))
        lines = coverage.coverage_verdict(summary(("crates/a/src/lib.rs", 1, 2)), lambda: full, ROOT, counted)[2]
        self.assertEqual(len(lines), 2)

    def test_a_report_without_a_measured_file_fails(self):
        ok, _, _ = coverage.coverage_verdict(summary(("crates/b/src/lib.rs", 1, 1)), lambda: {}, ROOT, counted)
        self.assertFalse(ok)


def artifact(executable, test=True):
    """A `compiler-artifact` message of `cargo test --no-run --message-format json`."""
    return json.dumps({"reason": "compiler-artifact", "profile": {"test": test}, "executable": executable})


class MarkTest(unittest.TestCase):
    """The unit tests' marks: a test binary that ran without the watchdog fails the check, so that its tests ran
    without their limits."""

    MESSAGES = "\n".join([artifact("/t/deps/unit-1a"), artifact("/t/deps/sim-2b"), artifact(None),
                          artifact("/t/build/build-script-build", test=False),
                          json.dumps({"reason": "build-finished", "success": True}), "   Compiling sim v0.0.0"])

    def test_the_test_executables_are_those_of_test_artifacts(self):
        self.assertEqual(coverage.test_executables(self.MESSAGES), ["/t/deps/unit-1a", "/t/deps/sim-2b"])

    def test_a_binary_without_its_mark_fails(self):
        executables = coverage.test_executables(self.MESSAGES)
        self.assertEqual(coverage.unmarked(executables, {"unit-1a"}), ["/t/deps/sim-2b"])
        self.assertEqual(coverage.unmarked(executables, {"unit-1a", "sim-2b"}), [])


if __name__ == "__main__":
    unittest.main()
