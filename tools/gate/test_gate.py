"""The coverage verdict of `./x gate`: a file below 100 % regions fails and its uncovered regions are reported; a report
without a file of the measured crates fails."""
import pathlib, sys, unittest

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import gate  # noqa: E402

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
        ok, _, lines = gate.coverage_verdict(summary(("crates/a/src/lib.rs", 4, 4), ("crates/b/src/lib.rs", 1, 9)),
                                             lambda: self.fail("no export needed"), ROOT, counted)
        self.assertEqual((ok, lines), (True, []))

    def test_a_file_below_full_coverage_fails_and_names_its_uncovered_regions(self):
        full = export(("crates/a/src/lib.rs", [(3, 1, 2), (7, 5, 0)]),
                      ("crates/a/src/lib.rs", [(3, 1, 1), (7, 5, 0)]))  # a second copy of the function, as one per binary
        ok, detail, lines = gate.coverage_verdict(summary(("crates/a/src/lib.rs", 1, 2), ("crates/a/src/x.rs", 3, 3)),
                                                  lambda: full, ROOT, counted)
        self.assertFalse(ok)
        self.assertIn("crates/a/src/lib.rs", detail)
        self.assertEqual(lines, ["crates/a/src/lib.rs: 1 of 2 regions", "  crates/a/src/lib.rs:7:5-7:10"])

    def test_a_region_only_another_copy_ran_is_still_uncovered(self):
        full = export(("crates/a/src/lib.rs", [(3, 1, 1), (7, 5, 0)]), ("crates/a/src/lib.rs", [(3, 1, 0), (7, 5, 1)]))
        lines = gate.coverage_verdict(summary(("crates/a/src/lib.rs", 1, 2)), lambda: full, ROOT, counted)[2]
        self.assertEqual(len(lines), 2)

    def test_a_report_without_a_measured_file_fails(self):
        ok, _, _ = gate.coverage_verdict(summary(("crates/b/src/lib.rs", 1, 1)), lambda: {}, ROOT, counted)
        self.assertFalse(ok)


if __name__ == "__main__":
    unittest.main()
