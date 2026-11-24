"""The verdict of `./x mutants`: a missed mutant is reported as missed and fails the run."""
import pathlib, sys, unittest

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import mutants  # noqa: E402

OUTCOMES = {"outcomes": [{"scenario": "Baseline", "summary": "Success"},
                         {"scenario": {"Mutant": {}}, "summary": "CaughtMutant"},
                         {"scenario": {"Mutant": {}}, "summary": "MissedMutant"}]}


class VerdictTest(unittest.TestCase):
    def test_a_missed_mutant_is_reported_and_fails(self):
        ok, line = mutants.verdict("g", 2, OUTCOMES, "m.txt")
        self.assertFalse(ok)
        self.assertEqual(line, "g: 1 caught, 1 missed, 0 timeout, 0 unviable; missed: m.txt")

    def test_all_caught_passes(self):
        self.assertTrue(mutants.verdict("g", 0, {"outcomes": OUTCOMES["outcomes"][:2]}, "m.txt")[0])


if __name__ == "__main__":
    unittest.main()
