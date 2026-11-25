"""The speed check's verdict: a count more than 2 % above its baseline fails, one just inside passes, one below passes
and is reported; a count of 0 (a window that matched nothing) fails, and so does a baseline of 0. Each would otherwise
let a slowdown through silently (tooling-guidelines.md)."""
import pathlib, sys, unittest

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import speed  # noqa: E402

VERSIONS = {"valgrind": "valgrind-3.22.0", "rustc": "rustc 1.99.0"}
BASE = 1_000_000


def counts(**ir):
    return {**VERSIONS, "ir": ir}


class VerdictTest(unittest.TestCase):
    def test_1_9_percent_above_passes(self):
        ok, _, _ = speed.verdict(counts(coremark=BASE, crc32=BASE), counts(coremark=1_019_000, crc32=BASE))
        self.assertTrue(ok)

    def test_2_1_percent_above_fails_and_names_the_benchmark(self):
        ok, detail, _ = speed.verdict(counts(coremark=BASE, crc32=BASE), counts(coremark=BASE, crc32=1_021_000))
        self.assertFalse(ok)
        self.assertIn("crc32", detail)

    def test_below_passes_and_is_reported(self):
        ok, _, lines = speed.verdict(counts(coremark=BASE), counts(coremark=900_000))
        self.assertTrue(ok)
        self.assertTrue(any("coremark" in line and "below" in line for line in lines), lines)

    def test_a_count_of_0_fails(self):
        ok, detail, _ = speed.verdict(counts(coremark=BASE), counts(coremark=0))
        self.assertFalse(ok)
        self.assertIn("coremark", detail)

    def test_a_baseline_of_0_is_rejected(self):
        ok, detail, _ = speed.verdict(counts(coremark=0), counts(coremark=BASE))
        self.assertFalse(ok)
        self.assertIn("coremark", detail)


if __name__ == "__main__":
    unittest.main()
