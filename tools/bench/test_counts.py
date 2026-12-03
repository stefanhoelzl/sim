"""The measuring code of `./x bench` (counts.py) on a recorded run and on code written here: each test guards a count that
would be wrong, or dead, silently (tooling-guidelines.md)."""
import ast, gzip, pathlib, shutil, struct, sys, unittest
from unittest import mock

HERE = pathlib.Path(__file__).resolve().parent
sys.dont_write_bytecode = True
sys.path.insert(0, str(HERE))
import common  # noqa: E402
import counts  # noqa: E402

WORK = HERE.parents[1] / "target/test-bench"
BASE = 0x5000000  # the address of the code written here
STORE_BYTE = "4188460c"  # mov BYTE PTR [r14+0xc],al
STORE_DWORD = "4189460c"  # mov DWORD PTR [r14+0xc],eax
SET_BYTE = "410f95460c"  # setne BYTE PTR [r14+0xc]
CMP_DWORD = "41837e0c00"  # cmp DWORD PTR [r14+0xc],0x0
LOAD_BYTE = "410fb6460c"  # movzx eax,BYTE PTR [r14+0xc]
CONTEXT_LOAD = "8b44240c"  # mov eax,DWORD PTR [rsp+0xc]
NOP, RET = "90", "c3"


def recorded(kind):
    return gzip.decompress((HERE / f"testdata/statemate.{kind}.gz").read_bytes()).decode()


RECORDED_PINS = {"state": "r14", "context": "r15"}  # the recorded run reached the context through r15


def block_map(*blocks, pinned=(("state", "r14"), ("context", "rsp"))):
    """The block map of BLOCKS, each a list of instructions in hex, placed one after another at BASE."""
    lines, at = [f"pinned {name} {reg}" for name, reg in pinned], BASE
    for block in blocks:
        code = "".join(block)
        lines.append(f"block {at:x} {at + len(code) // 2:x} 8000 {code}")
        at += len(code) // 2
    return "\n".join(lines) + "\n"


def callgrind(costs, *jumps, window="profile::window", total=None, positions="instr line", events="Ir"):
    """A callgrind file of COSTS [(address, count)] with JUMPS [(source, target, times)]."""
    lines = ["# callgrind format", f"positions: {positions}", f"events: {events}", "fn=(1) generated"]
    lines += [line for s, t, n in jumps for line in (f"jump={n} {t:#x} 0", f"{s:#x} 0")]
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

    def straight(self, *code, n=10):
        """The numbers of one block of CODE, each instruction run N times."""
        return counts.analyse(callgrind([(a, n) for a in addresses(*code)]), block_map(code), self.dir)


class RecordedTest(Work):
    def test_the_recorded_run_has_the_failures_the_trace_found(self):
        """Guards: a path count that loses or invents failures. The run is statemate's before feature 14; lackey's
        trace of that code found 7856 (spikes/bench-estimate/out/lk/br-today.json), 0 of them inside a basic block."""
        with mock.patch.object(counts, "PINNED", RECORDED_PINS):
            numbers = counts.analyse(recorded("cg"), recorded("map"), self.dir)
        self.assertEqual(numbers["forwardings"], 7856)
        self.assertEqual(numbers["generated"], 9885040)  # the spike's count of it (out/paths/f14-base.json)
        self.assertEqual(numbers["estimate"], round(0.259 * numbers["generated"] + 11 * 7856))
        # Every state and context access of the run, r15's too: the counts before rsp became the context's register.
        self.assertEqual((numbers["loads"], numbers["stores"]), (1518193, 1215748))

    def test_no_history_finds_no_failure_of_the_recorded_run(self):
        """Guards: a history that isn't used (every failure of this run crosses basic blocks)."""
        with mock.patch.object(counts, "HISTORY", 0), mock.patch.object(counts, "PINNED", RECORDED_PINS):
            self.assertEqual(counts.analyse(recorded("cg"), recorded("map"), self.dir)["forwardings"], 0)


class CodeTest(Work):
    def test_a_load_wider_than_its_store_fails_each_time(self):
        for store in (STORE_BYTE, SET_BYTE):
            self.assertEqual(self.straight(store, CMP_DWORD, CONTEXT_LOAD, RET)["forwardings"], 10)

    def test_a_load_that_its_store_covers_does_not_fail(self):
        for code in ((STORE_BYTE, LOAD_BYTE), (STORE_DWORD, LOAD_BYTE), (STORE_DWORD, CMP_DWORD),
                     (STORE_BYTE, STORE_DWORD, CMP_DWORD), (STORE_BYTE, CONTEXT_LOAD)):
            with self.subTest(code):
                self.assertEqual(self.straight(*code, RET)["forwardings"], 0)

    def test_each_path_counts_with_its_share(self):
        """Guards: a predecessor's share ignored: the load's block runs 10 times, 4 after the byte store, 6 after the
        wide one (block 0 and block 1 jump to block 2)."""
        a, b, c = (STORE_BYTE, "eb06"), (STORE_DWORD, "eb00"), (CMP_DWORD, CONTEXT_LOAD, RET)
        at = addresses(*a, *b, *c)
        n = [4, 4, 6, 6, 10, 10, 10]
        cg = callgrind(list(zip(at, n)), (at[1], at[4], 4), (at[3], at[4], 6))
        self.assertEqual(counts.analyse(cg, block_map(a, b, c), self.dir)["forwardings"], 4)

    def test_the_stubs_and_other_code_count_as_rust(self):
        """Guards: the stubs' or Rust's instructions counted as generated, or the cost of a call counted twice."""
        code = (STORE_DWORD, CMP_DWORD, RET)
        at = addresses(*code)
        cg = callgrind([(BASE - 16, 3), (at[-1] + 1, 5), *((a, 10) for a in at)])
        numbers = counts.analyse(cg, block_map(code), self.dir)
        self.assertEqual((numbers["generated"], numbers["rust"]), (30, 9))
        self.assertEqual((numbers["loads"], numbers["stores"]), (10, 10))

    def test_a_block_s_trailing_zeros_hide_no_instruction(self):
        """Guards: the zeros that align a block taken as code that swallows the next block's first instruction, or a
        zero of the last instruction cut."""
        first = (STORE_BYTE, CMP_DWORD, "00", "00", "00")  # cmp's last byte is a zero of its own
        second = (STORE_BYTE, CMP_DWORD, CONTEXT_LOAD, RET)
        at = addresses(*first, *second)
        cg = callgrind([(a, 10) for k, a in enumerate(at) if k not in (2, 3, 4)])
        self.assertEqual(counts.analyse(cg, block_map(first, second), self.dir)["forwardings"], 20)


CONTEXT_BYTE = "88442408"  # mov BYTE PTR [rsp+0x8],al
CONTEXT_QWORD = "488b542408"  # mov rdx,QWORD PTR [rsp+0x8]
STAGED_QWORD = "488b542448"  # mov rdx,QWORD PTR [rsp+0x48]
STAGE, UNSTAGE = "488d6424c0", "488d642440"  # lea rsp,[rsp-0x40]; lea rsp,[rsp+0x40]


class DepthTest(Work):
    """The context through rsp: a field's place is the displacement less the stack's depth (budget-register.md)."""

    def test_a_field_inside_a_stage_is_the_field_outside_it(self):
        """Guards: the depth not followed through `lea rsp`: the field at 8 read inside a stage at 0x48."""
        self.assertEqual(self.straight(CONTEXT_BYTE, STAGE, STAGED_QWORD, UNSTAGE, RET)["forwardings"], 10)

    def test_a_stage_s_word_is_no_field(self):
        """Guards: a stage's word at [rsp+0x8] taken for the context's field at 8."""
        numbers = self.straight(STAGE, CONTEXT_BYTE, UNSTAGE, CONTEXT_QWORD, STORE_DWORD, RET)
        self.assertEqual((numbers["forwardings"], numbers["stores"]), (0, 10))

    def test_a_push_and_a_pop_move_the_depth(self):
        """Guards: a slow call's pushes left out: the field at 8 is [rsp+0x10] after a push."""
        code = ("56", "88442410", "5e", CONTEXT_QWORD, RET)  # push rsi; mov BYTE PTR [rsp+0x10],al; pop rsi
        self.assertEqual(self.straight(*code)["forwardings"], 10)

    def test_code_after_a_jump_has_the_depth_of_the_jump_to_it(self):
        """Guards: a cold path, written after a return, taken at depth 0 though its jump is inside a stage."""
        code = (CONTEXT_BYTE, STAGE, "7406", UNSTAGE, RET, STAGED_QWORD, RET)  # je to the staged load
        at = addresses(*code)
        n = [10, 10, 10, 0, 0, 10, 10]
        cg = callgrind([(a, k) for a, k in zip(at, n) if k], (at[2], at[5], 10))
        self.assertEqual(counts.analyse(cg, block_map(code), self.dir)["forwardings"], 10)


class DeadTest(Work):
    def test_an_unknown_change_of_rsp_fails(self):
        """Guards: a depth silently wrong after a change of rsp the count doesn't follow."""
        code = (STORE_BYTE, CMP_DWORD, "4889c4", RET)  # mov rsp,rax
        self.fails("change of rsp", callgrind([(a, 1) for a in addresses(*code)]), block_map(code))

    def fails(self, words, cg, blocks):
        with self.assertRaises(common.BenchError) as e:
            counts.analyse(cg, blocks, self.dir)
        self.assertIn(words, str(e.exception))

    def test_an_unknown_register_layout_fails(self):
        code = (STORE_BYTE, CMP_DWORD, RET)
        cg = callgrind([(a, 1) for a in addresses(*code)])
        for pinned in ((("state", "r13"), ("context", "r15")), (("state", "r15"), ("context", "r14")),
                       (("state", "r14"),), (), (("state", "r14"), ("context", "r15"), ("flags", "r12"))):
            with self.subTest(pinned):
                self.fails("pins", cg, block_map(code, pinned=pinned))

    def test_code_through_other_registers_fails(self):
        """Guards: a count that is silently dead because the accesses moved to another register."""
        code = ("4189450c", "41837d0c00", RET)  # through r13
        self.fails("no state loads", callgrind([(a, 1) for a in addresses(*code)]), block_map(code))

    def test_all_zero_fails(self):
        for code, words in (((STORE_BYTE, RET), "no state loads"), ((CMP_DWORD, RET), "no state stores"),):
            with self.subTest(words):
                self.fails(words, callgrind([(a, 1) for a in addresses(*code)]), block_map(code))
        code = (STORE_BYTE, CMP_DWORD, RET)
        self.fails("no instructions of generated code", callgrind([(0x200, 5)]), block_map(code))

    def test_missing_counts_fail(self):
        code = (STORE_BYTE, CMP_DWORD, RET)
        costs = [(a, 1) for a in addresses(*code)]
        self.fails("its total is 999", callgrind(costs, total=999), block_map(code))
        self.fails("not by instruction", callgrind(costs, positions="line"), block_map(code))
        self.fails("not the instructions alone", callgrind(costs, events="Ir Dr"), block_map(code))
        self.fails("no block", callgrind(costs), "pinned state r14\npinned context rsp\n")

    def test_an_empty_window_and_a_missing_window_symbol_fail(self):
        code = (STORE_BYTE, CMP_DWORD, RET)
        self.fails("empty window", callgrind([], total=0).replace("0x100 0 1\n", ""), block_map(code))
        self.fails("profile::window", callgrind([(a, 1) for a in addresses(*code)], window=None), block_map(code))

    def test_an_undecodable_executed_address_fails(self):
        code = (STORE_BYTE, CMP_DWORD, "06", RET)  # 06: no instruction in 64-bit mode
        at = addresses(*code)
        self.fails("no instruction", callgrind([(a, 1) for a in at]), block_map(code))
        self.fails("no instruction", callgrind([(at[0] + 1, 1)]), block_map((STORE_BYTE, CMP_DWORD, RET)))

    def test_objdump_failing_or_silent_fails(self):
        code = (STORE_BYTE, CMP_DWORD, RET)
        cg = callgrind([(a, 1) for a in addresses(*code)])
        with mock.patch.object(common, "run", return_value=""):
            self.fails("no instruction", cg, block_map(code))
        with mock.patch.object(common, "run", side_effect=common.BenchError("objdump: exit 1")):
            self.fails("objdump", cg, block_map(code))


class RunTest(Work):
    def run_stub(self, script):
        """counts.measure with a stub in place of valgrind: a shell SCRIPT run in the run's directory."""
        stub = self.dir / "valgrind"
        stub.write_text(f"#!/bin/sh\n{script}\n")
        stub.chmod(0o755)
        with mock.patch.object(counts.shutil, "which", return_value=str(stub)):
            return counts.measure(self.dir / "runner", self.dir / "crc32.elf", self.dir / "out")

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
        self.assertEqual(str(e.exception), "crc32: valgrind: profile: 3 flushes of the cache")
        self.assertIn("first", (self.dir / "out/crc32/stderr.txt").read_text())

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
        old = self.dir / "out/crc32"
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
        self.assertEqual(imports("counts.py") & ours, {"build", "common"})
        self.assertEqual(imports("core.py") & ours, {"build", "common"})
        self.assertEqual(imports("bench.py") & ours, {"build", "common", "counts"})
        self.assertEqual(imports("reference.py") & ours, {"bench", "build", "common", "core", "sims"})
        for adapter in (HERE / "sims").glob("*.py"):
            shared = {"sims"} if adapter.name == "qemu_icount.py" else set()  # qemu.py, whose hash its key holds
            self.assertLessEqual(imports(f"sims/{adapter.name}") & ours, {"build", "core"} | shared)


if __name__ == "__main__":
    unittest.main()
