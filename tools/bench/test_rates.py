"""The bench peripherals' time base on the competitors (specs/architecture/bench-board.md, "The guest's time"): the rates' table
(rates.py), the rate in an adapter's command, and the rate in a reference entry's key. Each test guards a competitor
that runs an ELF of them, membench-registers', sigbench's, or dmabench's, at another rate than its table's, or an entry
of such a run that passes for current: the kernels' lines are the same at any rate, so no run shows either."""
import pathlib, sys, tomllib, unittest
from unittest import mock

HERE = pathlib.Path(__file__).resolve().parent
sys.dont_write_bytecode = True
sys.path.insert(0, str(HERE))
import build  # noqa: E402
import common  # noqa: E402
import core  # noqa: E402
import rates  # noqa: E402
import reference  # noqa: E402
import tool.arm_gcc  # noqa: E402
import tool.bench_peripherals  # noqa: E402
import tool.qemu  # noqa: E402
import tool.renode  # noqa: E402
from sims import qemu, qemu_icount, renode, sim, unicorn  # noqa: E402
from test_wall_time import Work  # noqa: E402

UNRATED = ["coremark", "irqbench", "empty"]


class RateCommandTest(Work):
    """The commands of fake programs: no competitor is built or run."""

    def setUp(self):
        super().setUp()
        for module in (tool.qemu, tool.renode, tool.arm_gcc, tool.bench_peripherals):
            patch = mock.patch.object(module, "path", return_value=pathlib.Path("/none/program"))
            patch.start()
            self.addCleanup(patch.stop)
        patch = mock.patch.object(core, "symbol", return_value=0x1001)
        patch.start()
        self.addCleanup(patch.stop)

    def command(self, adapter, benchmark):
        """What fixes the bench peripherals in ADAPTER's run of BENCHMARK: QEMU's arguments, or Renode's script."""
        run_dir = self.dir / adapter.NAME / benchmark
        argv, _, _ = adapter.command(pathlib.Path(f"/none/{benchmark}.elf"), run_dir, 0)
        if adapter is renode:
            return (run_dir.with_name(run_dir.name + ".renode") / "run.resc").read_text()
        return " ".join(map(str, argv))

    def test_an_elf_of_the_bench_peripherals_runs_at_its_own_rate(self):
        table = tomllib.loads((common.ROOT / "bench/rates.toml").read_text())
        self.assertEqual(list(table), [*build.MEMBENCH_REGISTERS, *build.SIGBENCH, *build.DMABENCH])
        for name in table:
            cycles, instructions = table[name]["cycles"] - table[name]["idle"], table[name]["instructions"]
            for adapter in (qemu, qemu_icount):
                with self.subTest(name, adapter=adapter.NAME):
                    self.assertIn(f"-device bench-peripherals,cycles={cycles},instructions={instructions} ",
                                  self.command(adapter, name))
            with self.subTest(name, adapter=renode.NAME):
                self.assertIn(f"{{ cycles: {cycles}; instructions: {instructions} }}", self.command(renode, name))

    def test_another_elf_runs_without_a_rate(self):
        for name in UNRATED:
            for adapter in (qemu, qemu_icount, renode):
                with self.subTest(name, adapter=adapter.NAME):
                    command = self.command(adapter, name)
                    self.assertRegex(command, r"(?i)bench-?peripherals")
                    self.assertNotRegex(command, r"(?i)\b(cycles|instructions)\b")


class RateTest(Work):
    def test_a_rate_leaves_out_the_cycles_without_an_instruction(self):
        """Guards: a bench clock that advances by the sleep of sim's window per instruction, many times too fast."""
        path = self.dir / "rates.toml"
        path.write_text('[dmabench-periph]\nelf = "e"\ncycles = 1000\nidle = 835\ninstructions = 100\n')
        with mock.patch.object(build, "RATES", path):
            self.assertEqual(build.bench_rate("dmabench-periph"), (165, 100))
            self.assertIsNone(build.bench_rate("coremark"))


class RateKeyTest(Work):
    def key(self, adapter, benchmark):
        elf = self.dir / f"{benchmark}.elf"
        with mock.patch.object(common, "elf_hash", return_value="e"):
            return reference.entry_key({"cpu": "CPU 7"}, adapter, {"files": {}}, elf, 1)

    def test_a_key_differs_with_the_rate(self):
        for adapter in (qemu_icount, renode):
            with self.subTest(adapter.NAME):
                first = self.key(adapter, "sigbench-chain")
                self.assertEqual(first, self.key(adapter, "sigbench-chain"))
                cycles, instructions = build.bench_rate("sigbench-chain")
                with mock.patch.object(adapter, "rate", return_value=(cycles, instructions + 1)):
                    other = self.key(adapter, "sigbench-chain")
                why = reference.stale({(adapter.NAME, "sigbench-chain"): {"key": first}},
                                      {(adapter.NAME, "sigbench-chain"): other})
                self.assertEqual(why, {(adapter.NAME, "sigbench-chain"): "rate"})

    def test_a_key_without_a_rate_has_no_part_of_it(self):
        """Guards: a new part in every key, which would make every entry stale."""
        parts = {"machine", "measuring", "adapter", "simulator", "elf", "runs"}
        for adapter, benchmark in [*((a, b) for a in (qemu, qemu_icount, renode) for b in UNRATED),
                                   (sim, "sigbench-chain"), (sim, "coremark"), (unicorn, "coremark")]:
            with self.subTest(benchmark, adapter=adapter.NAME):
                self.assertEqual(set(self.key(adapter, benchmark)), parts)


class RateTableTest(Work):
    COUNTED = {"sigbench-chain": {"elf": "a" * 64, "cycles": 7, "idle": 0, "instructions": 4},
               "sigbench": {"elf": "b" * 64, "cycles": 9, "idle": 2, "instructions": 5}}

    def command(self, *argv):
        with mock.patch.object(rates, "count_all", return_value=self.COUNTED), \
                mock.patch.object(build, "RATES", self.dir / "rates.toml"), mock.patch("builtins.print"):
            rates.main(list(argv))

    def test_the_comparison_passes_only_the_counted_table(self):
        self.command("--write")
        self.command()
        path = self.dir / "rates.toml"
        written = path.read_text()
        for old, new in [("instructions = 4", "instructions = 3"), ("cycles = 9", "cycles = 8"), ("aaaa", "caaa"),
                         ("[sigbench-chain]", "[sigbench-other]")]:
            with self.subTest(new):
                path.write_text(written.replace(old, new, 1))
                with self.assertRaises(common.BenchError):
                    self.command()

    def test_a_table_with_another_idle_or_none_fails(self):
        """Guards: a stale count of the cycles asleep, which moves no cycle of the window."""
        self.command("--write")
        path = self.dir / "rates.toml"
        written = path.read_text()
        for new in ("idle = 1\n", ""):
            with self.subTest(new):
                path.write_text(written.replace("idle = 2\n", new, 1))
                with self.assertRaises(common.BenchError):
                    self.command()

    def test_a_count_gives_the_window_its_idle_cycles_and_its_instructions(self):
        for output, want in (("cycles 7 idle 0 instructions 4\n", (7, 0, 4)),
                             ("cycles 90 idle 70 instructions 11\n", (90, 70, 11))):
            with self.subTest(output), mock.patch.object(common, "run", return_value=output):
                self.assertEqual(rates.count(pathlib.Path("instructions"), pathlib.Path("sigbench.elf")), want)

    def test_a_malformed_table_is_a_failure_that_a_write_repairs(self):
        path = self.dir / "rates.toml"
        path.write_text("[sigbench\n")
        with self.assertRaises(common.BenchError):
            self.command()
        self.command("--write")
        self.command()

    def test_a_count_of_another_form_fails(self):
        for output in ("", "cycles 7\n", "cycles 7 idle 0 instructions 0\n", "cycles 0 idle 0 instructions 4\n",
                       "cycles 7 instructions 4\n"):
            with self.subTest(output), mock.patch.object(common, "run", return_value=output):
                with self.assertRaises(common.BenchError):
                    rates.count(pathlib.Path("instructions"), pathlib.Path("sigbench.elf"))


if __name__ == "__main__":
    unittest.main()
