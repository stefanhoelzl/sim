"""The counting code of `./x bench` (bench.py) on a recorded run and on code written here: each test guards a count that
would be wrong, or dead, silently (tooling-guidelines.md)."""
import ast, gzip, pathlib, shutil, struct, sys, unittest
from unittest import mock

HERE = pathlib.Path(__file__).resolve().parent
sys.dont_write_bytecode = True
sys.path.insert(0, str(HERE))
import bench  # noqa: E402
import common  # noqa: E402

WORK = HERE.parents[1] / "target/test-bench"
BASE = 0x5000000  # the address of the code written here
STORE_BYTE = "4188460c"  # mov BYTE PTR [r14+0xc],al
STORE_DWORD = "4189460c"  # mov DWORD PTR [r14+0xc],eax
CMP_DWORD = "41837e0c00"  # cmp DWORD PTR [r14+0xc],0x0
RET = "c3"


def recorded(kind):
    return gzip.decompress((HERE / f"testdata/statemate.{kind}.gz").read_bytes()).decode()


def block_map(*blocks):
    """The block map of BLOCKS, each a list of instructions in hex, placed one after another at BASE."""
    lines, at = [], BASE
    for block in blocks:
        code = "".join(block)
        lines.append(f"block {at:x} {at + len(code) // 2:x} 8000 {code}")
        at += len(code) // 2
    return "\n".join(lines) + "\n"


def callgrind(costs, window="profile::window", total=None, positions="instr line", events="Ir"):
    """A callgrind file of COSTS [(address, count)]."""
    lines = ["# callgrind format", f"positions: {positions}", f"events: {events}", "fn=(1) generated"]
    lines += [f"{a:#x} 0 {n}" for a, n in costs]
    if window:
        lines += [f"fn=(2) {window}", "0x100 0 1", "cfn=(1)", f"calls=1 {BASE:#x}", "+3 0 999999"]
    total = sum(n for _, n in costs) + (1 if window else 0) if total is None else total
    return "\n".join([*lines, f"totals: {total}"]) + "\n"


def addresses(*instructions):
    """The address of each of INSTRUCTIONS (hex), one after another from BASE."""
    at, found = BASE, []
    for code in instructions:
        found.append(at)
        at += len(code) // 2
    return found


class Work(unittest.TestCase):
    def setUp(self):
        self.dir = WORK / self.id().rsplit(".", 1)[-1]
        shutil.rmtree(self.dir, ignore_errors=True)
        self.dir.mkdir(parents=True)


class RecordedTest(unittest.TestCase):
    def test_the_recorded_run_has_its_two_sums(self):
        """Guards: a count that loses or invents instructions. The run is statemate's before feature 14, recorded with
        its jumps; bench-estimate's spike counted its generated code (out/paths/f14-base.json), and callgrind its
        total."""
        self.assertEqual(bench.analyse(recorded("cg"), recorded("map")), {"generated": 9885040, "rust": 9925709 - 9885040})


class CodeTest(unittest.TestCase):
    def test_the_stubs_and_other_code_count_as_rust(self):
        """Guards: the stubs' or Rust's instructions counted as generated, or the cost of a call counted twice."""
        code = (STORE_DWORD, CMP_DWORD, RET)
        at = addresses(*code)
        cg = callgrind([(BASE - 16, 3), (at[-1] + 1, 5), *((a, 10) for a in at)])
        self.assertEqual(bench.analyse(cg, block_map(code)), {"generated": 30, "rust": 9})


class DeadTest(unittest.TestCase):
    def fails(self, words, cg, blocks):
        with self.assertRaises(common.BenchError) as e:
            bench.analyse(cg, blocks)
        self.assertIn(words, str(e.exception))

    def test_all_zero_fails(self):
        code = (STORE_BYTE, CMP_DWORD, RET)
        self.fails("no instructions of generated code", callgrind([(0x200, 5)]), block_map(code))

    def test_missing_counts_fail(self):
        code = (STORE_BYTE, CMP_DWORD, RET)
        costs = [(a, 1) for a in addresses(*code)]
        self.fails("its total is 999", callgrind(costs, total=999), block_map(code))
        self.fails("not by instruction", callgrind(costs, positions="line"), block_map(code))
        self.fails("not the instructions alone", callgrind(costs, events="Ir Dr"), block_map(code))
        self.fails("no block", callgrind(costs), "arena 5000000 5000010\n")

    def test_an_empty_window_and_a_missing_window_symbol_fail(self):
        code = (STORE_BYTE, CMP_DWORD, RET)
        self.fails("empty window", callgrind([], total=0).replace("0x100 0 1\n", ""), block_map(code))
        self.fails("profile::window", callgrind([(a, 1) for a in addresses(*code)], window=None), block_map(code))


class RunTest(Work):
    def run_stub(self, script):
        """bench.measure_one with a stub in place of valgrind: a shell SCRIPT run in the run's directory."""
        stub = self.dir / "valgrind"
        stub.write_text(f"#!/bin/sh\n{script}\n")
        stub.chmod(0o755)
        with mock.patch.object(bench.shutil, "which", return_value=str(stub)):
            return bench.measure_one(self.dir / "runner", self.dir / "embench-crc32.elf", self.dir / "out")

    def test_a_run_whose_self_check_failed_gives_no_numbers(self):
        """Guards: the numbers of a run that stopped elsewhere, failed its own verdict, or left nothing."""
        good = "printf '\\001\\000\\000\\000' >r0.bin; echo 'verify_benchmark: 1' >out.bin"
        for script, words in ((f"{good}; echo stops 12f; exit 1", "stops 12f, not 120"), (f"{good}; echo stops 10", "stops"),
                              (good, "stops"), ("echo stops 120", "r0"),
                              ("printf '\\000\\000\\000\\000' >r0.bin; echo stops 120", "r0"),
                              (f"{good}; echo stops 120; exit 1", "valgrind:")):
            with self.subTest(script), self.assertRaises(common.BenchError) as e:
                self.run_stub(script)
            self.assertIn(words, str(e.exception))

    def test_a_runner_s_error_is_named_and_kept(self):
        """Guards: valgrind's own lines, which end its stderr without -q, reported in the runner's place."""
        noise = 'case " $* " in *" -q "*) ;; *) echo "==1== Collected : 0" >&2;; esac'
        with self.assertRaises(common.BenchError) as e:
            self.run_stub(f"echo first >&2; echo 'profile: 3 flushes of the cache' >&2; {noise}; exit 1")
        self.assertEqual(str(e.exception), "embench-crc32: valgrind: profile: 3 flushes of the cache")
        self.assertIn("first", (self.dir / "out/embench-crc32/stderr.txt").read_text())

    def test_a_compile_error_is_named_and_kept(self):
        """Guards: cargo's progress or its last line reported in place of the error."""
        log = self.dir / "log"
        script = "echo '   Compiling sim' >&2; echo 'error[E0308]: mismatched types' >&2; echo 'error: could not compile' >&2; exit 101"
        with self.assertRaises(common.BenchError) as e:
            common.run(["sh", "-c", script], log=log)
        self.assertEqual(str(e.exception), "sh: error[E0308]: mismatched types")
        self.assertIn("could not compile", log.read_text())

    def test_a_leftover_of_an_earlier_run_is_not_read(self):
        """Guards: r0.bin, out.bin, or a callgrind file of an earlier run taken for this run's."""
        old = self.dir / "out/embench-crc32"
        old.mkdir(parents=True)
        (old / "r0.bin").write_bytes(b"\1\0\0\0")
        with self.assertRaises(common.BenchError):
            self.run_stub("echo stops 120")


class ElfHashTest(Work):
    def elf(self, text=b"code", debug=b"/home/a", address=0x08000000):
        """A 32-bit ELF file with one loaded segment TEXT at ADDRESS, then DEBUG outside it."""
        head = b"\x7fELF\x01\x01\x01" + bytes(9) + struct.pack("<HHIIIIIHHHHHH", 2, 40, 1, address, 52, 0, 0, 52, 32, 1,
                                                               0, 0, 0)
        path = self.dir / "x.elf"
        path.write_bytes(head + struct.pack("<8I", 1, 84, address, address, len(text), len(text), 5, 4) + text + debug)
        return common.elf_hash(path)

    def test_the_loaded_segments_decide_and_the_debug_information_does_not(self):
        base = self.elf()
        self.assertEqual(self.elf(debug=b"/another/worktree"), base)
        self.assertNotEqual(self.elf(text=b"cody"), base)
        self.assertNotEqual(self.elf(address=0x08000010), base)


class ImportTest(unittest.TestCase):
    def test_the_two_measurements_use_nothing_of_each_other(self):
        """Guards: measuring code outside the module the reference's key hashes, and a change of one tool's measurement
        that makes the other's stale."""
        def imports(name):
            tree = ast.parse((HERE / name).read_text())
            found = {a.name for n in ast.walk(tree) if isinstance(n, ast.Import) for a in n.names}
            return found | {n.module for n in ast.walk(tree) if isinstance(n, ast.ImportFrom)}
        ours = {p.stem for p in HERE.glob("*.py")} | {"sims"}
        self.assertEqual(imports("common.py") & ours, {"build"})
        self.assertEqual(imports("core.py") & ours, {"build", "common"})
        self.assertEqual(imports("bench.py") & ours, {"build", "common"})
        self.assertEqual(imports("reference.py") & ours, {"bench", "build", "common", "core", "sims"})
        for adapter in (HERE / "sims").glob("*.py"):
            shared = {"sims"} if adapter.name == "qemu_icount.py" else set()  # qemu.py, whose hash its key holds
            self.assertLessEqual(imports(f"sims/{adapter.name}") & ours, {"build", "core"} | shared)


if __name__ == "__main__":
    unittest.main()
