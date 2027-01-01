"""dmabench (specs/architecture/benchmarks.md, "dmabench"): its list, its expected lines, its reloads, the mix's shares,
and the structure of its ELFs. Each test guards a kernel that is silently not built or not checked, a line that comes
from a run, or an ELF that runs on a simulator by luck (tooling-guidelines.md)."""
import pathlib, re, struct, sys, tempfile, unittest
from unittest import mock

HERE = pathlib.Path(__file__).resolve().parent
sys.dont_write_bytecode = True
sys.path.insert(0, str(HERE))
import build  # noqa: E402
import common  # noqa: E402
import core  # noqa: E402
import dmabench_lines  # noqa: E402
from test_wall_time import Work  # noqa: E402

FW = common.ROOT / "bench/firmware/dmabench"
# The mix's sequence, each kernel with its share of the study's votes in % (specs/planned/dma/dma-report.md at 70e57ea9b,
# "Benchmarks and phases") and the bytes of a call, as the C model's debug build counted them on the kernel's own ELF
# (specs/planned/dma/dmabench-report.md at 70e57ea9b): the channels' beats times their size and the 2D unit's output.
# periph's tables and list's ring run on until main stops them, so those two vary by a few beats.
KERNELS = {"copy": (5.2, 32_896), "message-irq": (24.8, 8_928), "message-poll": (7.1, 3_928), "ring-in": (19.6, 4_992),
           "ring-out": (11.0, 24_576), "periph": (8.2, 5_996), "list": (7.4, 9_924), "2d-poll": (6.0, 52_480),
           "2d-irq": (3.6, 26_112), "head": (7.1, 148)}
ELFS = [f"dmabench-{k}" for k in KERNELS]
SHARE_BOUND = 0.6  # points
# Per kernel, the exceptions it takes, by the word of the vector table: SysTick 15, the line n 116 + n.
SYSTICK, LINE = 15, 116
VECTORS = {"copy": {LINE}, "message-irq": {SYSTICK, LINE, LINE + 1}, "message-poll": set(),
           "ring-in": {LINE + 1, LINE + 2, LINE + 9}, "ring-out": {LINE, LINE + 2}, "periph": {SYSTICK, LINE},
           "list": {LINE}, "2d-poll": set(), "2d-irq": {LINE + 8}, "head": {SYSTICK, LINE + 1}}
RAM_LIMIT = 160 * 1024  # the mix's data and the stack: Renode's RAM is 192 KB


class LinesTest(Work):
    def test_the_2d_arithmetic_is_the_specification_s(self):
        """Guards: an oracle whose blend is another than bench-dma.md's, by its hand-worked cases."""
        for foreground, alpha, background, want in ((0x336699, 0x80, 0xC25C, 0x7AB7), (0xFF8040, 0x40, 0x07E0, 0x46E2),
                                                    (0xFF8040, 0x80, 0x07E0, 0x85E4), (0x123456, 0, 0xABCD, 0xABCD)):
            self.assertEqual(dmabench_lines.blend(dmabench_lines.channels(foreground), alpha, background), want)
        self.assertEqual(dmabench_lines.to_565(*dmabench_lines.channels(0xFF123456)), 0x11AA)

    def test_the_file_holds_the_computed_lines(self):
        """Guards: an expected line taken from a run, or one of a kernel's older data."""
        found = [tuple(line.split(" ", 1)) for line in common.DMABENCH_EXPECTED.read_text().splitlines()
                 if line and not line.startswith("#")]
        self.assertEqual(found, dmabench_lines.lines())

    def test_every_elf_reads_its_lines_from_the_dmabench_file(self):
        """Guards: a kernel whose lines another list's file decides, and a mix whose lines aren't its kernels' own, in
        its sequence."""
        for b in build.DMABENCH:
            self.assertEqual(common.expected_file(b), common.DMABENCH_EXPECTED)
            self.assertEqual(b.split("-")[0], "dmabench")
        self.assertEqual([len(common.membench_lines(b)) for b in ELFS], [1] * len(ELFS))
        self.assertEqual(common.membench_lines("dmabench"), [common.membench_lines(b)[0] for b in ELFS])

    def test_a_line_changed_by_one_bit_fails(self):
        (self.dir / "r0.bin").write_bytes((1).to_bytes(4, "little"))
        for b in build.DMABENCH:
            lines = common.membench_lines(b)
            (self.dir / "out.bin").write_text("".join(f"{x}\n" for x in lines))
            common.verdict(b, ["1", "2", "0"], self.dir, build.BENCH_COREMARK_ITERATIONS)
            for k, line in enumerate(lines):
                value = int(re.search(r"^checksum: 0x([0-9a-f]{8})$", line)[1], 16)
                for bad_line in (*(f"checksum: 0x{value ^ (1 << bit):08x}" for bit in range(32)), None):
                    bad = [*lines[:k], *([bad_line] if bad_line else []), *lines[k + 1:]]
                    (self.dir / "out.bin").write_text("".join(f"{x}\n" for x in bad))
                    with self.subTest(b, line=k, bad=bad_line), self.assertRaises(common.RunFailed):
                        common.verdict(b, ["1", "2", "0"], self.dir, build.BENCH_COREMARK_ITERATIONS)


class ListTest(unittest.TestCase):
    def test_the_list_is_derived_by_name(self):
        """Guards: a kernel whose ELF is silently never built, or one built from another kernel's entry points or
        file."""
        self.assertEqual(list(build.DMABENCH), [*ELFS, "dmabench"])
        self.assertIsNone(build.DMABENCH["dmabench"])
        for k in KERNELS:
            with self.subTest(k):
                prefix, calls, scale = build.DMABENCH[f"dmabench-{k}"]
                self.assertEqual(prefix, f"dmabench_{k.replace('-', '_')}")
                self.assertGreater(calls, 0)
                self.assertGreater(scale, 0)
                self.assertTrue((FW / f"{k.replace('-', '_')}.c").exists())


class ReloadTest(Work):
    """The reloads of the kernels with a tick, at rates of the test's own."""

    def setUp(self):
        super().setUp()
        self.rates({name: (1, 1) for name in build.DMABENCH})

    def rates(self, rates):
        """The table of RATES {ELF: (its cycles awake, its instructions)}, each window with as many cycles asleep."""
        path = self.dir / "rates.toml"
        path.write_text("".join(f'[{name}]\nelf = "e"\ncycles = {2 * cycles}\nidle = {cycles}\n'
                                f"instructions = {instructions}\n" for name, (cycles, instructions) in rates.items()))
        patch = mock.patch.object(build, "RATES", path)
        patch.start()
        self.addCleanup(patch.stop)

    def test_the_reloads(self):
        """A tick of 8 000 and of 48 000 cycles, in sim's cycles, in QEMU's counts of 50 instructions, and in Renode's of
        100, whose period is its reload: at one cycle per instruction, and at 1.6, 5 000 and 30 000 instructions."""
        for rate, counts in (((1, 1), {"sim": (7999, 47999), "qemu-an505": (159, 959), "renode-l552": (80, 480)}),
                             ((8, 5), {"sim": (7999, 47999), "qemu-an505": (99, 599), "renode-l552": (50, 300)})):
            self.rates({name: rate for name in build.DMABENCH})
            for target, (short, long) in counts.items():
                for name, want in (("dmabench-message-irq", short), ("dmabench-periph", short), ("dmabench-head", long)):
                    with self.subTest(name, target=target, rate=rate):
                        self.assertEqual(build.systick_reload(name, name, target), want)

    def test_a_kernel_s_reload_in_the_mix_goes_by_the_mix_s_rate(self):
        """Guards: a tick of the mix at a kernel's own rate, while the mix's bench clock runs at another."""
        self.rates({**{name: (1, 1) for name in build.DMABENCH}, "dmabench": (2, 1)})
        found = build.sizes("qemu-an505")["reloads"]
        self.assertEqual(found["dmabench-periph"], {"dmabench-periph": 159})
        self.assertEqual(found["dmabench"], {"dmabench-message-irq": 79, "dmabench-periph": 79, "dmabench-head": 479})

    def test_a_changed_rate_changes_the_key_of_the_competitors_builds_alone(self):
        """Guards: a competitor's ELF of an older rate's tick that the cache hands out after rates.py --write."""
        def keys():
            return {target: build.cache_key("c", "e", "g", build.sizes(target))
                    for target in (None, "qemu-an505", "renode-l552")}
        before = keys()
        self.assertEqual(before, keys())
        for changed in ("dmabench-head", "dmabench"):
            self.rates({**{name: (1, 1) for name in build.DMABENCH}, changed: (3, 2)})
            with self.subTest(changed):
                self.assertEqual({target for target, key in keys().items() if key != before[target]},
                                 {"qemu-an505", "renode-l552"})

    def test_a_competitor_s_build_needs_the_rate_of_each_elf_with_a_tick(self):
        """Guards: a tick at a cycle per instruction where the table has no entry yet. The gate's build, from which the
        rates come, reads none."""
        self.rates({})
        self.assertEqual(build.sizes()["reloads"]["dmabench-head"], {"dmabench-head": 47999})
        for target in ("qemu-an505", "renode-l552"):
            with self.subTest(target), self.assertRaises(build.BuildError):
                build.sizes(target)

    def test_an_elf_gets_the_reloads_of_its_kernels(self):
        """Guards: a kernel with a tick that the mix, or its own ELF, builds without one."""
        ticks = ["message-irq", "periph", "head"]
        for k in KERNELS:
            self.assertEqual(len(build.dmabench_reloads(f"dmabench-{k}", "sim")), int(k in ticks))
        self.assertEqual(len(build.dmabench_reloads("dmabench", "sim")), len(ticks))


class MixTest(unittest.TestCase):
    def test_the_shares_are_the_study_s(self):
        """Guards: a count of the mix that gives a kernel another share of the bytes than its votes, by more than the
        human's bound."""
        found = re.findall(r"^\s*X\(dmabench_(\w+), +(\d+)\)", (FW / "main_dmabench.c").read_text(), re.M)
        self.assertEqual([name.replace("_", "-") for name, _ in found], list(KERNELS))
        moved = {k: int(count) * KERNELS[k][1] for k, (_, count) in zip(KERNELS, found)}
        for k, (share, _) in KERNELS.items():
            with self.subTest(k):
                self.assertLessEqual(abs(100 * moved[k] / sum(moved.values()) - share), SHARE_BOUND)


class ElfTest(unittest.TestCase):
    """The ELFs of the gate's build, linked here alone."""

    @classmethod
    def setUpClass(cls):
        work = common.ROOT / "target/test-bench"
        work.mkdir(parents=True, exist_ok=True)
        scratch = tempfile.TemporaryDirectory(dir=work, prefix="dmabench-")
        cls.addClassCleanup(scratch.cleanup)
        cls.dir = pathlib.Path(scratch.name)
        build.build_dmabench(cls.dir, build.sizes())

    def vectors(self, elf):
        address = core.symbol(elf, "vectors")
        return struct.unpack("<126I", common.loaded(elf, address, 4 * 126))

    def test_an_elf_s_vectors_hold_its_kernel_s_handlers(self):
        """Guards: a line whose vector is another kernel's handler, or the failing one, and a table that the lines'
        vectors don't follow at the word 116."""
        for k, taken in VECTORS.items():
            elf = self.dir / f"dmabench-{k}.elf"
            table, prefix = self.vectors(elf), f"dmabench_{k.replace('-', '_')}"
            for word in (SYSTICK, *range(LINE, LINE + 10)):
                name = "tick" if word == SYSTICK else f"line{word - LINE}"
                fails = "Exception_Handler" if word == SYSTICK else f"Line{word - LINE}_Handler"
                with self.subTest(k, word=word):
                    self.assertEqual(table[word], core.symbol(elf, f"{prefix}_{name}" if word in taken else fails) | 1)

    def test_the_mix_branches_to_each_kernel_s_handlers(self):
        """Guards: a line that the mix's table of a kernel leaves out, or gives to another kernel."""
        elf = self.dir / "dmabench.elf"
        table = self.vectors(elf)
        for word in (SYSTICK, *range(LINE, LINE + 10)):
            name = "SysTick_Handler" if word == SYSTICK else f"Line{word - LINE}_Handler"
            self.assertEqual(table[word], core.symbol(elf, name) | 1)
        for k, taken in VECTORS.items():
            prefix = f"dmabench_{k.replace('-', '_')}"
            handlers = struct.unpack("<11I", common.loaded(elf, core.symbol(elf, f"{prefix}_handlers"), 44))
            want = [core.symbol(elf, f"{prefix}_line{n}") | 1 if LINE + n in taken else 0 for n in range(10)]
            want.append(core.symbol(elf, f"{prefix}_tick") | 1 if SYSTICK in taken else 0)
            with self.subTest(k):
                self.assertEqual(list(handlers), want)

    def test_every_sleep_is_a_16_bit_instruction(self):
        """Guards: a WFI.W or a WFE.W, which Renode's guard doesn't see, so that a sleep entered with the interrupt
        pending would last up to 10 000 instructions (specs/architecture/bench-competitors.md, "Limits")."""
        sleeps = {"copy": "wfi", "message-irq": "wfi wfe", "message-poll": "", "ring-in": "wfe", "ring-out": "wfi",
                  "periph": "wfi", "list": "wfi", "2d-poll": "", "2d-irq": "", "head": "wfi"}
        for b in build.DMABENCH:
            elf = self.dir / f"{b}.elf"
            text = common.run([build.gcc().with_name("arm-none-eabi-objdump"), "-d", elf])
            found = re.findall(r"^\s*[0-9a-f]+:\t([0-9a-f ]+?)\s*\t(wf[ie])(\.w)?\b", text, re.M)
            with self.subTest(b):
                self.assertTrue(all(code in ("bf30", "bf20") for code, _, _ in found), found)
                want = set(sleeps[b.removeprefix("dmabench-")].split()) if b != "dmabench" else {"wfi", "wfe"}
                self.assertEqual({name for _, name, _ in found}, want)

    def test_the_mix_fits_its_ram(self):
        elf = self.dir / "dmabench.elf"
        used = core.symbol(elf, "__bss_end") - core.symbol(elf, "__data_start") + 8192  # sections.ld's stack
        self.assertLessEqual(used, RAM_LIMIT)


if __name__ == "__main__":
    unittest.main()
