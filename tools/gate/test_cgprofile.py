"""Unit tests for cgprofile.py: python3 -m unittest discover -s tools/gate -p 'test_*.py'."""
import argparse, json, pathlib, subprocess, tempfile, unittest
from unittest import mock

import cgprofile

CG = """\
events: Ir
fn=(1) main
10 100
cfn=(2) 0x1000
calls=3 0x1000
10 900
fn=(2)
11 50
fn=(3) sim_machine::host::refresh
12 25
fl=(9) x.rs
+1 5
totals: 1080
"""


class ParseTest(unittest.TestCase):
    def test_self_cost_excludes_call_cost_and_resolves_compressed_names(self):
        total, self_ = cgprofile.parse_callgrind(CG)
        self.assertEqual(total, 1080)
        self.assertEqual(self_, {"main": 100, "0x1000": 50, "sim_machine::host::refresh": 30})
        self.assertEqual(sum(self_.values()), total - 900)  # the 900 of the call is the callee's, counted there

    def test_empty_file_has_no_cost(self):
        self.assertEqual(cgprofile.parse_callgrind(""), (0, {}))


class DifferenceTest(unittest.TestCase):
    def test_per_iteration_divides_the_difference_and_cancels_setup(self):
        self.assertEqual(cgprofile.per_iteration(1000 + 10 * 7, 1000 + 40 * 7, 10, 40), 7)

    def test_per_function_difference_counts_a_missing_key_as_zero(self):
        got = cgprofile.per_iteration({"a": 10, "gone": 5}, {"a": 40, "new": 30}, 10, 40)
        self.assertEqual(got, {"a": 1.0, "gone": -5 / 30, "new": 1.0})

    def test_counts_must_increase(self):
        with self.assertRaises(ValueError):
            cgprofile.per_iteration(1, 2, 40, 10)

    def test_threads_are_paired_by_number_and_a_worker_only_in_one_run_counts_zero_in_the_other(self):
        low = {1: (1000, {"f": 1000})}
        high = {1: (1400, {"f": 1400}), 2: (300, {"g": 300})}
        got = cgprofile.thread_costs(low, high, 10, 20)
        self.assertEqual(got[1], (40.0, {"f": 40.0}))
        self.assertEqual(got[2], (30.0, {"g": 30.0}))


class BucketTest(unittest.TestCase):
    def test_first_matching_rule_wins_and_generated_code_is_its_own_bucket(self):
        self.assertEqual(cgprofile.classify("0x7f00aa"), ("jit_guest", "generated code"))
        self.assertEqual(cgprofile.classify("sim_machine::Foo as System>::instant"), ("agenda", "machine instant"))
        self.assertEqual(cgprofile.classify("something_unknown"), cgprofile.OTHER)

    def test_copies_and_allocations_are_apart(self):
        self.assertEqual(cgprofile.classify("__memcpy_avx_unaligned_erms"), ("libc", "libc/copy"))
        self.assertEqual(cgprofile.classify("./malloc/./malloc/malloc.c:malloc"), ("libc", "libc/alloc"))

    def test_model_code_is_split_per_model(self):
        self.assertEqual(cgprofile.classify("sim_periph_stm32::usart::Usart::isr_value"), ("periph", "Usart"))

    def test_buckets_add_up_to_the_sum_of_the_functions(self):
        self_ = {"0x10": 5.0, "restore_inputs": 7.0, "mystery": 3.0, "memcpy": 1.0}
        by_bucket, by_sub = cgprofile.group(self_)
        self.assertEqual(by_bucket, {"jit_guest": 5.0, "input": 7.0, "other": 3.0, "libc": 1.0})
        self.assertEqual(sum(by_bucket.values()), sum(self_.values()))
        self.assertEqual(sum(by_sub.values()), sum(self_.values()))

    def test_every_builtin_rule_compiles_and_has_three_parts(self):
        cgprofile.load_rules("\n".join("\t".join(r) for r in cgprofile.RULES))

    def test_custom_rules_replace_the_buckets(self):
        rules = cgprofile.load_rules("# pieces\nA\tblock code\t^0x\n\nB\ttrampoline\ttrampoline\n")
        self.assertEqual(cgprofile.classify("0x1", rules), ("A", "block code"))
        self.assertEqual(cgprofile.classify("load_trampoline", rules), ("B", "trampoline"))
        self.assertEqual(cgprofile.classify("restore_inputs", rules), cgprofile.OTHER)

    def test_bad_rules_are_rejected(self):
        with self.assertRaises(ValueError):
            cgprofile.load_rules("only\ttwo")
        with self.assertRaises(Exception):
            cgprofile.load_rules("a\tb\t(unclosed")

    def test_table_has_per_element_column_and_shares(self):
        lines = cgprofile.format_table("t", 200.0, {"0x1": 150.0, "memcpy": 50.0}, per=("element", 10))
        text = "\n".join(lines)
        self.assertIn("| **jit_guest** | 150 | 75.00 % | 15.0 |", text)
        self.assertIn("### t: 200 Ir/iter", text)


class FilesTest(unittest.TestCase):
    def test_threaded_runs_separate_and_schedule_threads_fairly(self):
        argv = cgprofile.valgrind_argv(True, "o")
        self.assertIn("--separate-threads=yes", argv)
        self.assertIn("--fair-sched=yes", argv)
        self.assertNotIn("--separate-threads=yes", cgprofile.valgrind_argv(False, "o"))

    def test_single_thread_argv_is_the_gate_argv_plus_only_the_out_file(self):
        self.assertEqual(cgprofile.valgrind_argv(False, "o"),
                         ["valgrind", *cgprofile.CALLGRIND_ARGS, "--callgrind-out-file=o"])

    def test_threaded_argv_is_the_perf_stage_argv_of_a_lockstep_workload(self):
        self.assertEqual(cgprofile.valgrind_argv(True, "o")[:-1], ["valgrind", *cgprofile.CALLGRIND_ARGS, *cgprofile.THREAD_ARGS])

    @staticmethod
    def args(config=None, lockstep=None):
        return argparse.Namespace(config=config, lockstep=lockstep)

    def test_without_config_the_runner_decides_and_threads_follow_the_workload(self):
        self.assertEqual(cgprofile.runner_config_args(self.args()), [])
        self.assertTrue(cgprofile.is_threaded(self.args(), True))
        self.assertFalse(cgprofile.is_threaded(self.args(), False))

    def test_config_is_passed_to_the_runner_and_only_production_is_threaded(self):
        self.assertEqual(cgprofile.runner_config_args(self.args("compile-first")), ["--config", "compile-first"])
        self.assertEqual(cgprofile.runner_config_args(self.args("production", 1024)),
                         ["--config", "production", "--lockstep", "1024"])
        self.assertEqual(cgprofile.label_of(self.args("production", 0)), "production-lockstep0")
        self.assertEqual(cgprofile.label_of(self.args()), "gate")
        self.assertTrue(cgprofile.is_threaded(self.args("production"), False))
        for config in ("compile-first", "interpret-only"):
            self.assertFalse(cgprofile.is_threaded(self.args(config), True))

    def test_stale_files_of_an_earlier_run_are_removed(self):
        with tempfile.TemporaryDirectory() as d:
            out = pathlib.Path(d) / "w.10.cg"
            for name in ("w.10.cg", "w.10.cg-01", "w.10.cg-03", "w.20.cg-01"):  # earlier hybrid run, more threads
                (pathlib.Path(d) / name).write_text("totals: 1\n")
            cgprofile.remove_outputs(out)
            self.assertEqual(cgprofile.thread_files(out), {})
            self.assertTrue((pathlib.Path(d) / "w.20.cg-01").is_file())  # other runs' files stay
            out.write_text("totals: 2\n")  # the fresh jit run
            self.assertEqual(cgprofile.thread_files(out), {1: out})


class PerfCompareTest(unittest.TestCase):
    def test_at_the_limit_passes_and_above_fails(self):
        self.assertEqual(cgprofile.compare({"w": 1000.0}, {"w": 1020.0})[0], [])
        self.assertEqual(cgprofile.compare({"w": 1000.0}, {"w": 1020.5})[0],
                         ["w: 1020 Ir/iteration, baseline 1000: +2.05 % (limit 2 %)"])

    def test_faster_passes_and_shows_in_the_table(self):
        failures, table = cgprofile.compare({"w": 1000.0}, {"w": 500.0})
        self.assertEqual(failures, [])
        self.assertEqual(table, ["w\t1000\t500\t-50.00 %"])

    def test_a_workload_on_one_side_only_fails(self):
        failures, _ = cgprofile.compare({"old": 1.0}, {"new": 1.0})
        self.assertEqual(failures, ["new: no baseline (./x perf-baseline updates the file)",
                                    "old: in the baseline, not measured (./x perf-baseline updates the file)"])

    def test_no_figures_on_either_side_fail(self):
        self.assertEqual(cgprofile.compare({}, {}), (["no figures: nothing measured, nothing in the baseline"], []))

    def test_a_baseline_with_no_measurement_at_all_fails(self):
        failures, table = cgprofile.compare({"w": 1.0}, {})
        self.assertEqual(failures, ["w: in the baseline, not measured (./x perf-baseline updates the file)"])
        self.assertEqual(table, [])

    def test_a_cost_that_is_not_positive_fails(self):
        self.assertEqual(cgprofile.compare({"w": 10.0}, {"w": 0.0})[0], ["w: 0 Ir/iteration (not positive)"])

    def test_a_worker_figure_below_its_floor_is_listed_not_compared(self):
        baseline = {"w:main": 10_000_000.0, "w:worker": 100_000.0}  # the floor is 5 % of main: 500,000
        failures, table = cgprofile.compare(baseline, {"w:main": 10_000_000.0, "w:worker": 499_999.0})
        self.assertEqual(failures, [])
        self.assertEqual(len(table), 2)
        baseline = {"w:main": 100_000.0, "w:worker": 60_000.0}  # above max(50,000, 5,000): compared
        self.assertEqual(len(cgprofile.compare(baseline, {"w:main": 100_000.0, "w:worker": 90_000.0})[0]), 1)
        self.assertEqual(cgprofile.compare({"w:worker": 0.0}, {"w:worker": 0.0}), ([], ["w:worker\t0\t0\t+0.00 %"]))

    def test_a_worker_figure_that_grows_past_its_floor_is_compared(self):
        baseline = {"w:main": 100_000.0, "w:worker": 56.0}
        failures, _ = cgprofile.compare(baseline, {"w:main": 100_000.0, "w:worker": 10_000_000.0})
        self.assertEqual(failures, ["w:worker: 10000000 Ir/iteration, baseline 56: +17857042.86 % (limit 2 %)"])

    def test_a_worker_figure_that_grows_from_nothing_is_compared(self):
        failures, table = cgprofile.compare({"w:worker": 0.0}, {"w:worker": 900_000.0})
        self.assertEqual(failures, ["w:worker: 900000 Ir/iteration, baseline 0: up from nothing (limit 2 %)"])
        self.assertEqual(len(table), 1)

    def test_a_capture_counts_a_worker_figure_that_is_above_its_floor_in_either_run(self):
        self.assertEqual(cgprofile.disagreeing({"w:worker": 56.0}, {"w:worker": 900_000.0}), ["w:worker"])
        self.assertEqual(cgprofile.disagreeing({"w:worker": 900_000.0}, {"w:worker": 56.0}), ["w:worker"])
        self.assertEqual(cgprofile.disagreeing({"w:worker": 56.0}, {"w:worker": 58.0}), [])


class PerfBaselineTest(unittest.TestCase):
    def capture(self, *runs):
        with tempfile.TemporaryDirectory() as d, mock.patch.object(cgprofile, "measure_costs", side_effect=list(runs)):
            path = pathlib.Path(d) / "perf-baseline.json"
            try:
                cgprofile.write_baseline(pathlib.Path(d), pathlib.Path(d) / "log", path)
            except SystemExit as e:
                return str(e), path.exists()
            return json.loads(path.read_text()), True

    def test_two_runs_that_agree_are_written(self):
        self.assertEqual(self.capture({"b": 2000.0, "a": 1000.04}, {"b": 2000.0, "a": 1000.04}), ({"a": 1000.0, "b": 2000.0}, True))

    def test_two_runs_that_disagree_write_nothing(self):
        text, written = self.capture({"a": 1000.0}, {"a": 1002.0})
        self.assertFalse(written)
        self.assertIn("a: 1000, 1002", text)

    def test_a_worker_below_its_floor_need_not_agree(self):
        low = {"w:main": 10_000_000.0, "w:worker": 100.0}
        self.assertEqual(self.capture(low, {"w:main": 10_000_000.0, "w:worker": 5000.0})[1], True)


class MeasureTest(unittest.TestCase):
    """measure_costs on a stand-in runner: a script in the place of valgrind and of the runner."""

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.dir = pathlib.Path(tmp.name)
        self.runner = self.dir / "runner"
        self.runner.write_text("#!/bin/sh\nprintf 'plain\\t1\\nstep\\t1\\tlockstep\\n'\n")
        self.runner.chmod(0o755)

    def fake_valgrind(self, argv, **_):
        out = pathlib.Path(next(a for a in argv if a.startswith("--callgrind-out-file=")).split("=", 1)[1])
        workload, iters = argv[argv.index("--workload") + 1], int(argv[argv.index("--iters") + 1])
        if "--separate-threads=yes" in argv:
            out.with_name(out.name + "-01").write_text(f"totals: {iters * 100}\n")
            out.with_name(out.name + "-02").write_text(f"totals: {iters * 7}\n")
            out.with_name(out.name + "-03").write_text(f"totals: {iters * 3}\n")
        else:
            out.write_text(f"totals: {iters * 50 + 9}\n")
        return subprocess.CompletedProcess(argv, 0 if workload else 1, "", "")

    def test_costs_are_per_iteration_with_threads_told_apart(self):
        real = subprocess.run

        def run(argv, **kwargs):
            return self.fake_valgrind(argv) if argv[0] == "valgrind" else real(argv, **kwargs)

        with mock.patch.object(cgprofile, "build_runner", return_value=self.runner), \
                mock.patch.object(cgprofile, "PERF_RUNNERS", [{"example": "r", "package": "p"}]), \
                mock.patch.object(subprocess, "run", run):
            costs = cgprofile.measure_costs(self.dir / "out", self.dir / "log")
        self.assertEqual(costs, {"plain": 50.0, "step:main": 100.0, "step:worker": 10.0})

    def test_a_runner_that_does_not_build_raises(self):
        with mock.patch.object(cgprofile, "build_runner", return_value=None), self.assertRaisesRegex(RuntimeError, "does not build"):
            cgprofile.measure_costs(self.dir / "out", self.dir / "log")

    def test_a_workload_in_two_runners_is_an_error(self):
        with self.assertRaisesRegex(ValueError, "workload plain is in"):
            cgprofile.runner_workloads([self.runner, self.runner])

    def test_a_failed_run_raises(self):
        failed = subprocess.CompletedProcess([], 1, "", "error: boom\n")
        with mock.patch.object(subprocess, "run", return_value=failed), self.assertRaisesRegex(RuntimeError, "error: boom"):
            cgprofile.callgrind_ir(self.runner, "w", 10, self.dir / "o", False)

    def test_a_lockstep_run_without_the_main_thread_raises(self):
        ok = subprocess.CompletedProcess([], 0, "", "")
        with mock.patch.object(subprocess, "run", return_value=ok), self.assertRaisesRegex(RuntimeError, "no output of the main"):
            cgprofile.callgrind_ir(self.runner, "w", 10, self.dir / "o", True)

    def test_build_runner_says_where_the_binary_is(self):
        log = self.dir / "log"
        with mock.patch.object(subprocess, "run", return_value=subprocess.CompletedProcess([], 0)), \
                mock.patch.object(cgprofile, "TARGET", self.dir):
            self.assertEqual(cgprofile.build_runner(log, "gate", cgprofile.PERF_RUNNERS[0]), self.dir / "gate/examples/perf_runner")
        with mock.patch.object(subprocess, "run", return_value=subprocess.CompletedProcess([], 1)):
            self.assertIsNone(cgprofile.build_runner(log, "gate", cgprofile.PERF_RUNNERS[0]))
        self.assertIn("--profile gate", log.read_text())

    def test_a_workload_that_hangs_fails(self):
        with mock.patch.object(cgprofile, "valgrind_argv", return_value=["sh", "-c", "exec sleep 30", "sh"]), \
                mock.patch.object(cgprofile, "CALLGRIND_TIMEOUT", 0.2), \
                self.assertRaisesRegex(RuntimeError, r"callgrind w --iters 10: timeout after 0\.2 s"):
            cgprofile.callgrind_ir(self.runner, "w", 10, self.dir / "o", False)

    def test_a_build_that_hangs_does_not_build(self):
        log = self.dir / "log"
        hang = subprocess.TimeoutExpired("cargo", cgprofile.BUILD_TIMEOUT)
        with mock.patch.object(subprocess, "run", side_effect=hang) as run:
            self.assertIsNone(cgprofile.build_runner(log, "gate", cgprofile.PERF_RUNNERS[0]))
        self.assertEqual((run.call_args.kwargs["timeout"], run.call_args.kwargs["stdin"]),
                         (cgprofile.BUILD_TIMEOUT, subprocess.DEVNULL))
        self.assertIn(f"timeout after {cgprofile.BUILD_TIMEOUT} s", log.read_text())

    def test_a_runner_list_that_hangs_fails(self):
        self.runner.write_text("#!/bin/sh\nexec sleep 30\n")
        with mock.patch.object(cgprofile, "CALLGRIND_TIMEOUT", 0.2), self.assertRaises(subprocess.TimeoutExpired):
            cgprofile.runner_workloads([self.runner])

    def test_totals_and_first_error(self):
        with self.assertRaisesRegex(ValueError, "no 'totals:' line"):
            cgprofile.callgrind_total("events: Ir\n")
        self.assertEqual(cgprofile.first_error_line("note\nerror: x\nlast\n"), "error: x")
        self.assertEqual(cgprofile.first_error_line("note\nlast\n"), "last")
        self.assertEqual(cgprofile.first_error_line(""), "")


if __name__ == "__main__":
    unittest.main()
