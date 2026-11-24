"""Unit tests for l4_legacy.py, the cases of the legacy boards (moved out of tools/gate/test_l4.py)."""
import unittest

import l4_legacy
import l4  # tools/gate/l4.py, on the path through l4_legacy


class CasesTest(unittest.TestCase):
    def test_the_corevalidation_cases_run_on_the_armcm33_board_and_the_rest_on_the_full_board(self):
        on_cmsis = [c.name for c in l4_legacy.CASES if c.board == l4_legacy.CMSIS]
        self.assertEqual(on_cmsis, [f"CoreValidation-CM33-GCC-{o}" for o in ("none", "balanced", "size", "speed")])
        self.assertEqual({c.board for c in l4_legacy.CASES if c.board != l4_legacy.CMSIS}, {l4.FULL})

    def test_the_cases_name_the_images_of_the_acceptance_scope(self):
        names = [c.name for c in l4_legacy.CASES]
        for expected in ("sample.basic.helloworld", "sample.basic.helloworld.hw_stack_protection", "arch.arm.interrupt",
                         "arch.arm.swap.common.fpu_sharing", "arch.arm.user.stack.float",
                         "CoreValidation-CM33-GCC-none", "CoreValidation-CM33-GCC-speed"):
            self.assertIn(expected, names)

    def test_excluded_examples_are_no_cases_and_say_why(self):
        self.assertFalse({c.name for c in l4_legacy.CASES} & set(l4_legacy.EXCLUDED))
        self.assertTrue(all(len(reason) > 20 for reason in l4_legacy.EXCLUDED.values()))

    def test_the_cube_cases_are_judged_by_pins_or_clock_not_by_a_console(self):
        for case in l4_legacy.CASES:
            if case.suite == "stm32cubeu5":
                self.assertTrue(case.pins or case.min_mhz, case.name)

    def test_the_toggling_cases_trace_the_led_pins_long_enough_for_three_changes(self):
        # the budget is the instant of the last of the six pin samples the rule replaced: 300 ms + 5 x 70 ms; a toggling
        # pin's first change comes within one period of the loop's start and each further one a period later, so three
        # changes take at most three periods, plus the 1 ms the rule allows on each spacing, after the loop starts; the
        # check bounds only that part: the boot before the loop (reset to the clock setup) must fit in what the budget
        # leaves over, 41 ms for the 202 ms period, which this check doesn't measure
        for case in l4_legacy.CASES:
            if case.pins and case.pins.toggling:
                self.assertEqual(case.pins.port, "gpioh.pin", case.name)
                self.assertEqual(case.budget, "650ms", case.name)
                self.assertGreater(case.pins.period_ms, 0, case.name)
                budget_ms = int(case.budget.removesuffix("ms"))
                self.assertGreaterEqual(budget_ms, 3 * (case.pins.period_ms + 1), case.name)




if __name__ == "__main__":
    unittest.main()
