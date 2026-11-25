"""The speed check's verdict: each test guards a comparison that would pass a regression silently
(tooling-guidelines.md)."""
import pathlib, sys, unittest

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import speed  # noqa: E402

TOOLS = {"rustc": "rustc 1.99.0", "cpu": "AMD Ryzen 7 7840U w/ Radeon  780M Graphics", "libc": "glibc 2.42"}
BASE = 1_000_000


def counts(**instructions):
    return {**TOOLS, "instructions": instructions}


class VerdictTest(unittest.TestCase):
    def test_more_than_2_percent_above_fails(self):
        """Guards: a regression over the band passed, or a count of 0 (nothing counted) passed."""
        self.assertTrue(speed.verdict(counts(coremark=BASE, crc32=BASE), counts(coremark=BASE, crc32=BASE))[0])
        self.assertTrue(speed.verdict(counts(coremark=BASE), counts(coremark=1_019_000))[0])
        ok, detail, _ = speed.verdict(counts(coremark=BASE, crc32=BASE), counts(coremark=BASE, crc32=1_021_000))
        self.assertFalse(ok)
        self.assertIn("crc32", detail)
        self.assertFalse(speed.verdict(counts(coremark=BASE), counts(coremark=0))[0])
        self.assertFalse(speed.verdict(counts(coremark=0), counts(coremark=BASE))[0])

    def test_another_tool_needs_a_new_baseline(self):
        """Guards: counts compared across a rustc, CPU, or C library that changes them."""
        for tool in TOOLS:
            with self.subTest(tool):
                self.assertFalse(speed.verdict(counts(coremark=BASE), {**counts(coremark=BASE), tool: "other"})[0])


if __name__ == "__main__":
    unittest.main()
