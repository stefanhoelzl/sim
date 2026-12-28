"""One rule of each benchmark's expected file (specs/architecture/benchmarks.md, "The list"): Python chooses by
the build list a benchmark is in (common.expected_file), the benchmark tests of crates/sim-model-bench by the word its
name starts with (`list.rs`, its table EXPECTED). Each test guards the two readings parting, silently: a list whose
names carry another list's word, a word whose file isn't its list's, or a benchmark without lines that passes."""
import pathlib, re, sys, unittest

HERE = pathlib.Path(__file__).resolve().parent
sys.dont_write_bytecode = True
sys.path.insert(0, str(HERE))
import build  # noqa: E402
import common  # noqa: E402
from test_wall_time import Work  # noqa: E402

LIST_RS = common.ROOT / "crates/sim-model-bench/tests/benchmarks/list.rs"
# Each build list with its word; CoreMark's file is of another format, its word its own name.
LISTS = {"coremark": ["coremark"], "embench": list(build.EMBENCH_KERNELS),
         "membench": [*build.MEMBENCH, *build.MEMBENCH_CODE, *build.MEMBENCH_REGISTERS],
         "irqbench": [*build.IRQBENCH, *build.IRQBENCH_PENDSV, *build.IRQBENCH_SYSTICK],
         "sigbench": list(build.SIGBENCH), "fpbench": list(build.FPBENCH), "dmabench": list(build.DMABENCH)}


def rust_files():
    """{word: the expected file's path from the root} of list.rs's table EXPECTED, each `(word, include_str!(path))`."""
    found = re.findall(r'\(\s*"(\w+)",\s*include_str!\("(?:\.\./)+(bench/[^"]+)"\),?\s*\)', LIST_RS.read_text())
    return {word: common.ROOT / path for word, path in found}


class ExpectedFileTest(Work):
    def test_each_list_s_names_carry_its_word_alone(self):
        for word, names in LISTS.items():
            for name in names:
                with self.subTest(name):
                    self.assertEqual(name.split("-")[0], word)

    def test_the_lists_hold_every_benchmark(self):
        self.assertLessEqual(set(common.BENCHMARKS), {n for names in LISTS.values() for n in names})

    def test_rust_chooses_python_s_file_by_each_list_s_word(self):
        files = rust_files()
        self.assertIn("embench", files)
        for word, names in LISTS.items():
            if word == "coremark" or word not in files:  # sigbench: feature 7 gives the Rust test its word
                continue
            for name in names:
                with self.subTest(name):
                    self.assertEqual(files[word], common.expected_file(name))
        for word in files:
            self.assertIn(word, LISTS)
        coremark = re.search(r'COREMARK_EXPECTED: &str =\s*include_str!\("(?:\.\./)+(bench/[^"]+)"\)', LIST_RS.read_text())
        self.assertEqual(common.ROOT / coremark[1], common.EXPECTED)

    def test_rust_holds_the_word_of_every_list_of_the_benchmarks(self):
        words = {name.split("-")[0] for name in common.BENCHMARKS} - {"coremark"}
        self.assertLessEqual(words, set(rust_files()))

    def test_every_benchmark_but_coremark_has_lines_and_passes_only_with_them(self):
        (self.dir / "r0.bin").write_bytes((1).to_bytes(4, "little"))
        for name in [n for n in common.BENCHMARKS if n != "coremark"]:
            with self.subTest(name):
                lines = common.membench_lines(name)
                (self.dir / "out.bin").write_text("".join(f"{line}\n" for line in lines))
                common.verdict(name, ["1", "2", "0"], self.dir, build.COREMARK_ITERATIONS)
                (self.dir / "out.bin").write_text("")
                with self.assertRaises(common.RunFailed):
                    common.verdict(name, ["1", "2", "0"], self.dir, build.COREMARK_ITERATIONS)


if __name__ == "__main__":
    unittest.main()
