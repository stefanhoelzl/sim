"""Unit tests for cgprofile_legacy.py, the buckets of `./x profile` (moved out of tools/gate/test_cgprofile.py)."""
import argparse, unittest

import cgprofile_legacy as cgprofile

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


class ProfileArgsTest(unittest.TestCase):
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


if __name__ == "__main__":
    unittest.main()
