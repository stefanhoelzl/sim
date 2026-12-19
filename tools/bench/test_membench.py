"""The verdict of a membench, irqbench, sigbench, or fpbench run (common.verdict) against its expected.txt: each test
guards a run whose checksum lines are wrong, missing, or out of order passing, or an expected file that can't decide a
benchmark (tooling-guidelines.md)."""
import os, pathlib, re, sys, unittest
from unittest import mock

HERE = pathlib.Path(__file__).resolve().parent
sys.dont_write_bytecode = True
sys.path.insert(0, str(HERE))
import build  # noqa: E402
import common  # noqa: E402
import core  # noqa: E402
from test_wall_time import Work  # noqa: E402

KERNEL, MIX = "membench-system-queue", "membench-system"
FAKE = (f"# a comment\n{KERNEL} checksum: 0x0000beef\n"
        + "".join(f"{MIX} checksum: 0x{k:08x}\n" for k in range(len(build.MEMBENCH_MIXES[MIX]))))


class VerdictTest(Work):
    def setUp(self):
        super().setUp()
        self.expected = self.dir / "expected.txt"
        self.expected.write_text(FAKE)

    def verdict(self, benchmark, output, r0=1):
        (self.dir / "out.bin").write_text(output)
        (self.dir / "r0.bin").write_bytes(r0.to_bytes(4, "little"))
        with mock.patch.object(common, "MEMBENCH_EXPECTED", self.expected):
            common.verdict(benchmark, ["1", "2", "0"], self.dir, build.COREMARK_ITERATIONS)

    def test_the_expected_lines_pass(self):
        self.verdict(KERNEL, "checksum: 0x0000beef\n")
        self.verdict(MIX, "".join(f"checksum: 0x{k:08x}\n" for k in range(len(build.MEMBENCH_MIXES[MIX]))))

    def test_a_wrong_missing_extra_or_reordered_line_fails(self):
        mix = [f"checksum: 0x{k:08x}\n" for k in range(len(build.MEMBENCH_MIXES[MIX]))]
        for benchmark, output in ((KERNEL, "checksum: 0x0000beee\n"), (KERNEL, ""), (KERNEL, "checksum: 0x0000BEEF\n"),
                                  (KERNEL, "checksum: 0x0000beef\nchecksum: 0x0000beef\n"),
                                  (KERNEL, "checksum: 0x0000beef\nERROR\n"), (MIX, "".join(mix[:-1])),
                                  (MIX, "".join([mix[1], mix[0], *mix[2:]]))):
            with self.subTest(benchmark, output=output[-30:]), self.assertRaises(common.RunFailed) as e:
                self.verdict(benchmark, output)
            self.assertIn(benchmark, str(e.exception))

    def test_r0_still_decides(self):
        with self.assertRaises(common.RunFailed):
            self.verdict(KERNEL, "checksum: 0x0000beef\n", r0=0)

    def test_a_benchmark_without_expected_lines_fails(self):
        with self.assertRaises(common.BenchError) as e:
            self.verdict("membench-arrays-dot", "checksum: 0x0000beef\n")
        self.assertIn("membench-arrays-dot", str(e.exception))


class MembenchRunTest(Work):
    def run_stub(self, output):
        argv = [sys.executable, "-B", HERE / "testdata/stub_sim.py", "120", 0, "1", output]
        return core.measure(argv, self.dir / "run", benchmark=KERNEL, cpus=[os.sched_getaffinity(0).pop()],
                            iterations=build.BENCH_COREMARK_ITERATIONS)

    def test_a_run_s_lines_decide_it(self):
        """Guards: a membench run measured whose checksum differs (core.measure through the stub simulator)."""
        line = f"{common.membench_lines(KERNEL)[0]}\n"
        self.run_stub(line)
        with self.assertRaises(common.RunFailed):
            self.run_stub(f"checksum: 0x{int(line.split('0x')[1], 16) ^ 1:08x}\n")


class ExpectedTest(unittest.TestCase):
    """The committed file."""

    def test_every_membench_benchmark_has_its_lines(self):
        for b in build.MEMBENCH:
            with self.subTest(b):
                lines = common.membench_lines(b)
                self.assertEqual(len(lines), len(build.MEMBENCH_MIXES.get(b, [b])))
                for line in lines:
                    self.assertRegex(line, r"^checksum: 0x[0-9a-f]{8}$")

    def test_a_mix_prints_its_kernels_lines_in_its_sequence(self):
        """A call's result doesn't depend on the calls before it, so a mix's lines are its kernels' own."""
        for mix, kernels in build.MEMBENCH_MIXES.items():
            if mix not in build.MEMBENCH:  # membench-registers' mix prints polls lines (MembenchRegistersTest)
                continue
            with self.subTest(mix):
                self.assertEqual(common.membench_lines(mix), [common.membench_lines(k)[0] for k in kernels])

    def test_each_line_changed_by_one_bit_fails(self):
        """The once-check of the design note: every expected line with any one bit of its value flipped fails."""
        work = common.ROOT / "target/test-bench/one-bit"
        work.mkdir(parents=True, exist_ok=True)
        (work / "r0.bin").write_bytes((1).to_bytes(4, "little"))
        for b in build.MEMBENCH:
            lines = common.membench_lines(b)
            for k, line in enumerate(lines):
                value = int(re.search(r"0x([0-9a-f]{8})$", line)[1], 16)
                for bit in range(32):
                    bad = [*lines[:k], f"checksum: 0x{value ^ (1 << bit):08x}", *lines[k + 1:]]
                    (work / "out.bin").write_text("".join(f"{x}\n" for x in bad))
                    with self.subTest(b, line=k, bit=bit), self.assertRaises(common.RunFailed):
                        common.verdict(b, ["1", "2", "0"], work, build.BENCH_COREMARK_ITERATIONS)
            (work / "out.bin").write_text("".join(f"{x}\n" for x in lines))
            common.verdict(b, ["1", "2", "0"], work, build.BENCH_COREMARK_ITERATIONS)

    def test_the_benchmarks_hold_membench(self):
        self.assertEqual(common.BENCHMARKS, ["coremark", *build.EMBENCH_KERNELS, *build.MEMBENCH, *build.MEMBENCH_CODE,
                                             *build.MEMBENCH_REGISTERS, *build.IRQBENCH, *build.IRQBENCH_PENDSV,
                                             *build.IRQBENCH_SYSTICK, *build.SIGBENCH, *build.FPBENCH])
        self.assertEqual(len(build.MEMBENCH), 18)


class MembenchCodeTest(Work):
    """membench-code (specs/architecture/benchmarks.md, "membench"): membench-system's nine ELFs linked to RAM,
    checked by common.verdict against their lines and among the benchmarks since feature 5b."""

    def test_the_list_is_membench_system_s_elfs_under_the_code_names(self):
        """Guards: a membench-code ELF that isn't built or isn't a benchmark, or a test firmware that is one."""
        system = build.MEMBENCH_PARTS["system"]
        self.assertEqual(build.MEMBENCH_CODE, {**{f"membench-code-{k}": f"membench-system-{k}" for k in system},
                                               "membench-code": "membench-system"})
        self.assertLessEqual(set(build.MEMBENCH_CODE), set(common.BENCHMARKS))
        self.assertFalse(set(build.CODE_IN_RAM) & set(common.BENCHMARKS))
        self.assertEqual(build.CODE_IN_RAM, ["code-ram-loaded", "code-self-modifying"])

    def test_the_plainregs_firmware_is_no_benchmark(self):
        """Guards: the u585p map's test firmware (specs/architecture/benchmarks.md, "The test firmware of the u585p
        map") among the benchmarks of `./x bench`."""
        self.assertFalse(set(build.PLAINREGS) & set(common.BENCHMARKS))
        self.assertEqual(list(build.PLAINREGS), ["plainregs-reads", "plainregs-writes", "plainregs-callback-reads",
                                                 "plainregs-callback-writes"])

    def test_its_lines_are_membench_system_s(self):
        """No result of a kernel depends on an absolute address, so the RAM link prints the flash link's lines."""
        for code, system in build.MEMBENCH_CODE.items():
            with self.subTest(code):
                self.assertEqual(common.membench_lines(code), common.membench_lines(system))

    def test_a_run_with_one_wrong_line_fails(self):
        """Guards: a membench-code run whose output has one wrong line passing its verdict."""
        (self.dir / "r0.bin").write_bytes((1).to_bytes(4, "little"))
        for b in build.MEMBENCH_CODE:
            lines = common.membench_lines(b)
            (self.dir / "out.bin").write_text("".join(f"{x}\n" for x in lines))
            common.verdict(b, ["1", "2", "0"], self.dir, build.BENCH_COREMARK_ITERATIONS)
            for k, line in enumerate(lines):
                bad = [*lines[:k], line[:-1] + ("0" if line[-1] != "0" else "1"), *lines[k + 1:]]
                (self.dir / "out.bin").write_text("".join(f"{x}\n" for x in bad))
                with self.subTest(b, line=k), self.assertRaises(common.RunFailed):
                    common.verdict(b, ["1", "2", "0"], self.dir, build.BENCH_COREMARK_ITERATIONS)


class MembenchRegistersTest(Work):
    """membench-registers (specs/architecture/benchmarks.md, "membench"): its kernels and its mix,
    checked by common.verdict against their lines, polls lines included, and among the benchmarks since 6b."""

    def test_every_kernel_of_the_part_has_its_elf(self):
        """Guards: a kernel whose ELF is silently never built, so its lines are never checked: the list is derived from
        MEMBENCH_PARTS and MEMBENCH_SOLO by name."""
        self.assertEqual(build.MEMBENCH_REGISTERS, [
            *(f"membench-registers-{k}" for k in ("poll-short", "timebase", "status", "items", "writes", "config")),
            "membench-registers-poll-long", "membench-registers"])

    def test_the_mix_prints_its_kernels_polls_lines_then_their_checksums(self):
        """A call's result and its polls don't depend on the calls before it, so the mix's lines are its kernels' own:
        each kernel's verify prints its polls line, then the mix prints every checksum line, in its sequence."""
        kernels = [common.membench_lines(k) for k in build.MEMBENCH_MIXES["membench-registers"]]
        self.assertEqual(common.membench_lines("membench-registers"),
                         [*(lines[0] for lines in kernels if len(lines) == 2), *(lines[-1] for lines in kernels)])

    def test_each_line_changed_by_one_bit_fails(self):
        """The once-check of the design note: every checksum and polls line, any one bit of its value flipped, fails."""
        (self.dir / "r0.bin").write_bytes((1).to_bytes(4, "little"))
        for b in build.MEMBENCH_REGISTERS:
            lines = common.membench_lines(b)
            for k, line in enumerate(lines):
                name, value = line.split(": ")
                number = int(value, 16) if value.startswith("0x") else int(value)
                for bit in range(32):
                    flipped = number ^ (1 << bit)
                    bad = [*lines[:k], f"{name}: {f'0x{flipped:08x}' if value.startswith('0x') else flipped}",
                           *lines[k + 1:]]
                    (self.dir / "out.bin").write_text("".join(f"{x}\n" for x in bad))
                    with self.subTest(b, line=k, bit=bit), self.assertRaises(common.RunFailed):
                        common.verdict(b, ["1", "2", "0"], self.dir, build.BENCH_COREMARK_ITERATIONS)
            (self.dir / "out.bin").write_text("".join(f"{x}\n" for x in lines))
            common.verdict(b, ["1", "2", "0"], self.dir, build.BENCH_COREMARK_ITERATIONS)


class IrqbenchTest(Work):
    """irqbench (specs/architecture/benchmarks.md, "irqbench"): the SVC kernels and their mix, checked by
    common.verdict against their lines of bench/firmware/irqbench/expected.txt, and every irqbench ELF a benchmark of
    `./x bench`."""

    KERNELS = ["svc-call", "svc-number", "svc-unprivileged"]

    def test_the_list_is_derived_by_name_and_holds_no_benchmark(self):
        """Guards: a kernel whose ELF is silently never built, so its lines are never checked, a kernel built from
        another kernel's entry points, or an irqbench ELF missing from the benchmarks of `./x bench`, which sim runs
        since it takes an SVC."""
        self.assertEqual(list(build.IRQBENCH), [*(f"irqbench-{k}" for k in self.KERNELS), "irqbench"])
        for k in self.KERNELS:
            with self.subTest(k):
                self.assertEqual(build.IRQBENCH[f"irqbench-{k}"][0], f"irqbench_{k.replace('-', '_')}")
        self.assertLessEqual(set(build.IRQBENCH), set(common.BENCHMARKS))

    def test_membench_lines_reads_each_list_s_file(self):
        """Guards: one list's lines read from the other list's file, so that a name in the wrong file decides a run."""
        membench, irqbench = self.dir / "membench.txt", self.dir / "irqbench.txt"
        membench.write_text(f"{KERNEL} checksum: 0x00000001\nirqbench-svc-call checksum: 0x00000002\n")
        irqbench.write_text(f"irqbench-svc-call checksum: 0x00000003\n{KERNEL} checksum: 0x00000004\n")
        with mock.patch.object(common, "MEMBENCH_EXPECTED", membench), \
                mock.patch.object(common, "IRQBENCH_EXPECTED", irqbench):
            self.assertEqual(common.membench_lines(KERNEL), ["checksum: 0x00000001"])
            self.assertEqual(common.membench_lines("irqbench-svc-call"), ["checksum: 0x00000003"])
            (self.dir / "r0.bin").write_bytes((1).to_bytes(4, "little"))
            (self.dir / "out.bin").write_text("checksum: 0x00000003\n")
            common.verdict("irqbench-svc-call", ["1", "2", "0"], self.dir, build.BENCH_COREMARK_ITERATIONS)
            (self.dir / "out.bin").write_text("checksum: 0x00000002\n")
            with self.assertRaises(common.RunFailed):
                common.verdict("irqbench-svc-call", ["1", "2", "0"], self.dir, build.BENCH_COREMARK_ITERATIONS)

    def test_every_elf_has_its_lines_and_the_mix_prints_its_kernels(self):
        """A call's result doesn't depend on the calls before it, so the mix's lines are its kernels' own, in its
        sequence; each ELF's lines come from the irqbench file."""
        for b in build.IRQBENCH:
            with self.subTest(b):
                for line in common.membench_lines(b):
                    self.assertRegex(line, r"^checksum: 0x[0-9a-f]{8}$")
                self.assertIn(f"{b} {common.membench_lines(b)[0]}", common.IRQBENCH_EXPECTED.read_text().splitlines())
        self.assertEqual(common.membench_lines("irqbench"),
                         [common.membench_lines(f"irqbench-{k}")[0] for k in self.KERNELS])

    def test_a_run_with_one_wrong_line_fails(self):
        """Guards: an irqbench run whose output has one wrong line passing its verdict."""
        (self.dir / "r0.bin").write_bytes((1).to_bytes(4, "little"))
        for b in build.IRQBENCH:
            lines = common.membench_lines(b)
            (self.dir / "out.bin").write_text("".join(f"{x}\n" for x in lines))
            common.verdict(b, ["1", "2", "0"], self.dir, build.BENCH_COREMARK_ITERATIONS)
            for k, line in enumerate(lines):
                bad = [*lines[:k], line[:-1] + ("0" if line[-1] != "0" else "1"), *lines[k + 1:]]
                (self.dir / "out.bin").write_text("".join(f"{x}\n" for x in bad))
                with self.subTest(b, line=k), self.assertRaises(common.RunFailed):
                    common.verdict(b, ["1", "2", "0"], self.dir, build.BENCH_COREMARK_ITERATIONS)


class IrqbenchInterruptsTest(Work):
    """irqbench's interrupt kernels (specs/architecture/benchmarks.md): PendSV's and SysTick's, two lists
    of build.py, checked by common.verdict against their lines of bench/firmware/irqbench/expected.txt."""

    LISTS = {"IRQBENCH_PENDSV": ["pendsv-switch"], "IRQBENCH_SYSTICK": ["systick-poll", "systick-wfi", "systick-preempt"]}
    KERNELS = [f"irqbench-{k}" for kernels in LISTS.values() for k in kernels]

    def test_each_list_is_derived_by_name(self):
        """Guards: a kernel whose ELF is silently never built, so its lines are never checked, a kernel built from
        another kernel's entry points or file or with an empty window."""
        for name, kernels in self.LISTS.items():
            found = getattr(build, name)
            self.assertEqual(list(found), [f"irqbench-{k}" for k in kernels])
            for k in kernels:
                with self.subTest(k):
                    prefix, calls, scale = found[f"irqbench-{k}"]
                    self.assertEqual(prefix, f"irqbench_{k.replace('-', '_')}")
                    self.assertGreater(calls, 0)
                    self.assertGreater(scale, 0)
                    self.assertTrue((common.ROOT / f"bench/firmware/irqbench/{k.replace('-', '_')}.c").exists())

    def test_each_derived_reload_fits_syst_rvr(self):
        """Guards: a reload over SYST_RVR's 24 bits, which the register cuts to a shorter tick, or of 0, which stops the
        timer. Not a wrong tick length within them: no line depends on it."""
        for name in build.IRQBENCH_SYSTICK:
            for target in build.BENCH_TARGETS:
                with self.subTest(name, target=target):
                    reload = build.irqbench_reload(name, target)
                    self.assertGreaterEqual(reload, 1)
                    self.assertLess(reload, 1 << 24)

    def test_each_name_carries_irqbench_s_word_and_reads_its_file(self):
        """Guards: a kernel's lines read from another list's file, by Python's rule or by Rust's, the name's word
        (test_expected.py)."""
        for b in self.KERNELS:
            with self.subTest(b):
                self.assertEqual(b.split("-")[0], "irqbench")
                self.assertEqual(common.expected_file(b), common.IRQBENCH_EXPECTED)
                lines = common.membench_lines(b)
                self.assertEqual(len(lines), 1)
                self.assertRegex(lines[0], r"^checksum: 0x[0-9a-f]{8}$")

    def test_a_run_with_one_wrong_line_fails(self):
        """Guards: a run whose line has one bit flipped, is missing, or is followed by another passing its verdict."""
        (self.dir / "r0.bin").write_bytes((1).to_bytes(4, "little"))
        for b in self.KERNELS:
            line = common.membench_lines(b)[0]
            (self.dir / "out.bin").write_text(f"{line}\n")
            common.verdict(b, ["1", "2", "0"], self.dir, build.BENCH_COREMARK_ITERATIONS)
            value = int(line.split("0x")[1], 16)
            for bad in (*(f"checksum: 0x{value ^ (1 << bit):08x}\n" for bit in range(32)), "", f"{line}\n{line}\n"):
                (self.dir / "out.bin").write_text(bad)
                with self.subTest(b, bad=bad), self.assertRaises(common.RunFailed):
                    common.verdict(b, ["1", "2", "0"], self.dir, build.BENCH_COREMARK_ITERATIONS)


class SigbenchTest(Work):
    """sigbench (specs/architecture/benchmarks.md, "sigbench"): its five kernels and their mix, checked by
    common.verdict against their lines of bench/firmware/sigbench/expected.txt, and benchmarks, after irqbench's, with
    sim's bench models."""

    KERNELS = ["periodic", "deadline", "sampling", "chain", "clocks"]

    def test_the_list_is_derived_by_name_and_its_benchmarks_follow_irqbench(self):
        """Guards: a kernel whose ELF is silently never built, so its lines are never checked, a kernel built from
        another kernel's entry points or file, or a sigbench ELF missing from the benchmarks of `./x bench`, or among
        them before irqbench's."""
        self.assertEqual(list(build.SIGBENCH), [*(f"sigbench-{k}" for k in self.KERNELS), "sigbench"])
        self.assertIsNone(build.SIGBENCH["sigbench"])
        for k in self.KERNELS:
            with self.subTest(k):
                prefix, calls = build.SIGBENCH[f"sigbench-{k}"]
                self.assertEqual(prefix, f"sigbench_{k}")
                self.assertGreater(calls, 0)
                self.assertTrue((common.ROOT / f"bench/firmware/sigbench/{k}.c").exists())
        at = common.BENCHMARKS.index("sigbench-periodic")
        self.assertEqual(common.BENCHMARKS[at:at + len(build.SIGBENCH)], list(build.SIGBENCH))
        irqbench = [*build.IRQBENCH, *build.IRQBENCH_PENDSV, *build.IRQBENCH_SYSTICK]
        self.assertEqual(common.BENCHMARKS[at - len(irqbench):at], irqbench)

    def test_membench_lines_reads_the_sigbench_file(self):
        """Guards: a sigbench ELF's lines read from another list's file, so that a name in the wrong file decides a
        run."""
        membench, sigbench = self.dir / "membench.txt", self.dir / "sigbench.txt"
        membench.write_text(f"{KERNEL} checksum: 0x00000001\nsigbench-chain checksum: 0x00000002\n")
        sigbench.write_text(f"sigbench-chain checksum: 0x00000003\n{KERNEL} checksum: 0x00000004\n")
        with mock.patch.object(common, "MEMBENCH_EXPECTED", membench), \
                mock.patch.object(common, "SIGBENCH_EXPECTED", sigbench):
            self.assertEqual(common.membench_lines(KERNEL), ["checksum: 0x00000001"])
            self.assertEqual(common.membench_lines("sigbench-chain"), ["checksum: 0x00000003"])
            (self.dir / "r0.bin").write_bytes((1).to_bytes(4, "little"))
            (self.dir / "out.bin").write_text("checksum: 0x00000003\n")
            common.verdict("sigbench-chain", ["1", "2", "0"], self.dir, build.BENCH_COREMARK_ITERATIONS)
            (self.dir / "out.bin").write_text("checksum: 0x00000002\n")
            with self.assertRaises(common.RunFailed):
                common.verdict("sigbench-chain", ["1", "2", "0"], self.dir, build.BENCH_COREMARK_ITERATIONS)

    def test_every_elf_has_its_lines_without_polls_and_the_mix_prints_its_kernels(self):
        """A call's result doesn't depend on the calls before it, so the mix's lines are its kernels' own, in its
        sequence; each ELF's lines come from the sigbench file and hold checksums only, never a count of polls."""
        for b in build.SIGBENCH:
            with self.subTest(b):
                lines = common.membench_lines(b)
                for line in lines:
                    self.assertRegex(line, r"^checksum: 0x[0-9a-f]{8}$")
                self.assertIn(f"{b} {lines[0]}", common.SIGBENCH_EXPECTED.read_text().splitlines())
        self.assertEqual(common.membench_lines("sigbench"),
                         [common.membench_lines(f"sigbench-{k}")[0] for k in self.KERNELS])

    def test_a_run_with_one_wrong_line_fails(self):
        """Guards: a sigbench run whose output has one wrong line, or a line with one bit flipped, passing its
        verdict."""
        (self.dir / "r0.bin").write_bytes((1).to_bytes(4, "little"))
        for b in build.SIGBENCH:
            lines = common.membench_lines(b)
            (self.dir / "out.bin").write_text("".join(f"{x}\n" for x in lines))
            common.verdict(b, ["1", "2", "0"], self.dir, build.BENCH_COREMARK_ITERATIONS)
            for k, line in enumerate(lines):
                value = int(re.search(r"0x([0-9a-f]{8})$", line)[1], 16)
                for bad_line in (*(f"checksum: 0x{value ^ (1 << bit):08x}" for bit in range(32)), None):
                    bad = [*lines[:k], *([bad_line] if bad_line else []), *lines[k + 1:]]
                    (self.dir / "out.bin").write_text("".join(f"{x}\n" for x in bad))
                    with self.subTest(b, line=k, bad=bad_line), self.assertRaises(common.RunFailed):
                        common.verdict(b, ["1", "2", "0"], self.dir, build.BENCH_COREMARK_ITERATIONS)


class FpbenchTest(Work):
    """fpbench (specs/architecture/benchmarks.md): the hard-float kernels, a list of build.py, checked by
    common.verdict against their lines of bench/firmware/fpbench/expected.txt, and benchmarks, last."""

    KERNELS = ["filter", "control", "matrix", "switch"]

    def test_the_list_is_derived_by_name_and_its_benchmarks_are_last(self):
        """Guards: a kernel whose ELF is silently never built, so its lines are never checked, a kernel built from
        another kernel's entry points or file or with an empty window, or an fpbench ELF missing from the
        benchmarks of `./x bench`, or among them before sigbench's."""
        self.assertEqual(list(build.FPBENCH), [f"fpbench-{k}" for k in self.KERNELS])
        for k in self.KERNELS:
            with self.subTest(k):
                prefix, calls, scale = build.FPBENCH[f"fpbench-{k}"]
                self.assertEqual(prefix, f"fpbench_{k}")
                self.assertGreater(calls, 0)
                self.assertGreater(scale, 0)
                self.assertTrue((common.ROOT / f"bench/firmware/fpbench/{k}.c").exists())
        self.assertEqual(common.BENCHMARKS[-len(build.FPBENCH):], list(build.FPBENCH))
        self.assertEqual(common.BENCHMARKS[-len(build.FPBENCH) - 1], "sigbench")

    def test_each_name_reads_the_fpbench_file(self):
        """Guards: a kernel's lines read from another list's file, so that a name in the wrong file decides a run."""
        for b in build.FPBENCH:
            with self.subTest(b):
                self.assertEqual(common.expected_file(b), common.ROOT / "bench/firmware/fpbench/expected.txt")
                lines = common.membench_lines(b)
                self.assertEqual(len(lines), 1)
                self.assertRegex(lines[0], r"^checksum: 0x[0-9a-f]{8}$")

    def test_only_these_elfs_have_the_fpu_s_flags(self):
        """Guards: a kernel that runs in soft float, whose lines are the same and whose window measures no FPU."""
        self.assertIn("-mfloat-abi=soft", build.CFLAGS)
        self.assertNotIn("-mfloat-abi=soft", build.FP_CFLAGS)
        for flag in ("-mfpu=fpv5-sp-d16", "-mfloat-abi=hard", "-ffp-contract=off", "-fno-math-errno"):
            with self.subTest(flag):
                self.assertIn(flag, build.FP_CFLAGS)
                self.assertNotIn(flag, build.CFLAGS)

    def test_a_run_with_one_wrong_line_fails(self):
        """Guards: a run whose line has one bit flipped, is missing, or is followed by another passing its verdict."""
        (self.dir / "r0.bin").write_bytes((1).to_bytes(4, "little"))
        for b in build.FPBENCH:
            line = common.membench_lines(b)[0]
            (self.dir / "out.bin").write_text(f"{line}\n")
            common.verdict(b, ["1", "2", "0"], self.dir, build.BENCH_COREMARK_ITERATIONS)
            value = int(line.split("0x")[1], 16)
            for bad in (*(f"checksum: 0x{value ^ (1 << bit):08x}\n" for bit in range(32)), "", f"{line}\n{line}\n"):
                (self.dir / "out.bin").write_text(bad)
                with self.subTest(b, bad=bad), self.assertRaises(common.RunFailed):
                    common.verdict(b, ["1", "2", "0"], self.dir, build.BENCH_COREMARK_ITERATIONS)


if __name__ == "__main__":
    unittest.main()
