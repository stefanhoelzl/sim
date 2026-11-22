"""Unit tests for l4.py: python3 -m unittest discover -s tools/gate -p 'test_*.py'."""
import json, pathlib, stat, tempfile, unittest
import unittest.mock

import l4

ONE = {"harness": "console", "timeout_s": 5,
       "harness_config": {"type": "one_line", "regex": ["Hello World! (.*)", "Booting"]}}
MULTI = {"harness": "console", "harness_config": {"type": "multi_line", "regex": ["a", "b"]}}


class VerdictTest(unittest.TestCase):
    def test_one_line_needs_every_regex_on_some_line(self):
        self.assertIsNone(l4.console_verdict(ONE, "Booting x\nHello World! board\n"))
        self.assertEqual(l4.console_verdict(ONE, "Booting x\nHello World\n"), "no console line matches /Hello World! (.*)/")
        self.assertEqual(l4.console_verdict(ONE, ""), "no console line matches /Hello World! (.*)/")

    def test_multi_line_needs_the_regexes_in_order(self):
        self.assertIsNone(l4.console_verdict(MULTI, "a\nxx\nb"))
        self.assertIsNone(l4.console_verdict(MULTI, "ab"))
        self.assertEqual(l4.console_verdict(MULTI, "b\na"), "no console line matches /b/ in order")

    def test_ztest_needs_the_success_line_and_no_failure_line(self):
        zt = {"harness": "ztest (twister default)"}
        self.assertIsNone(l4.console_verdict(zt, "E: >>> ZEPHYR FATAL ERROR\nPROJECT EXECUTION SUCCESSFUL\n"))
        self.assertEqual(l4.console_verdict(zt, "START - a\n"), "no PROJECT EXECUTION SUCCESSFUL line")
        self.assertEqual(l4.console_verdict({"harness": "ztest"}, "PROJECT EXECUTION SUCCESSFUL\nPROJECT EXECUTION FAILED"),
                         "ztest reports PROJECT EXECUTION FAILED")

    def test_corevalidation_needs_a_complete_report_with_a_passed_summary_and_no_failed_case(self):
        cv = {"harness": l4.COREVALIDATION}
        report = ("<report><tc><res>PASSED</res></tc><tc><res>NOT EXECUTED</res></tc>"
                  "<summary><fail>0</fail><tres>PASSED</tres></summary></report>")
        no_report = "no complete CoreValidation XML report"
        self.assertIsNone(l4.console_verdict(cv, report))
        self.assertEqual(l4.console_verdict(cv, ""), no_report)
        self.assertEqual(l4.console_verdict(cv, report.replace("</report>", "")), no_report)
        self.assertEqual(l4.console_verdict(cv, report.replace("<report>", "")), no_report)
        self.assertEqual(l4.console_verdict(cv, report.replace("NOT EXECUTED", "FAILED")),
                         "a CoreValidation test case is FAILED")
        self.assertEqual(l4.console_verdict(cv, report.replace("<summary>", "").replace("</summary>", "")),
                         "no <summary> in the CoreValidation report")
        for broken in (report.replace("<fail>0", "<fail>1"), report.replace("<tres>PASSED", "<tres>FAILED")):
            self.assertEqual(l4.console_verdict(cv, broken),
                             "CoreValidation summary is not <fail>0</fail> <tres>PASSED</tres>")

    def test_other_harnesses_and_types_are_failures_not_passes(self):
        self.assertIn("neither console nor ztest", l4.console_verdict({"harness": "shell"}, ""))
        self.assertIn("'x' is not supported", l4.console_verdict({"harness": "console", "harness_config": {"type": "x"}}, ""))


class RunCaseTest(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.TemporaryDirectory()
        self.addCleanup(self.dir.cleanup)
        self.corpus = pathlib.Path(self.dir.name)
        (self.corpus / "manifest.json").write_text(json.dumps({"tests": [
            {"name": "hello", "elf": "hello.elf", "pass_fail": ONE},
            {"name": "slow", "elf": "slow.elf", "pass_fail": {**ONE, "timeout_s": 1}}]}))

    def board(self, script):
        path = self.corpus / "board"
        path.write_text("#!/bin/sh\n" + script + "\n")
        path.chmod(path.stat().st_mode | stat.S_IXUSR)
        return str(path)

    def test_a_passing_run_gets_the_budget_stats_and_the_image(self):
        board = self.board('[ "$1" = --for=7ms ] && [ "$2" = --stats ] && [ "$3" = "' + str(self.corpus / "hello.elf") +
                           '" ] && printf "Booting z\\nHello World! b\\n" && echo "SIM-STATS sim_ps=1 cpu_cycles=42" >&2')
        failure, cost = l4.run_case(board, self.corpus, "hello", "7ms")
        self.assertIsNone(failure)
        self.assertRegex(cost, r"^42 cycles, \d+\.\d\d s wall$")
        failures, costs = l4.run_cases(self.corpus, {"s": self.corpus}, [l4.Case("s", "hello", "7ms", board="board")])
        self.assertEqual(failures, [])
        self.assertRegex(costs[0], r"^hello: 42 cycles, ")
        self.assertEqual(l4.run_cases(self.corpus, {}, [l4.Case("s", "hello", "7ms", board="board")]),
                         (["hello: corpus of suite s not built (run ./x corpus)"], []))

    def test_each_case_runs_on_the_board_binary_it_names(self):
        self.board("printf \"Booting\\nHello World! a\\n\"")
        other = self.corpus / "other"
        other.write_text("#!/bin/sh\nexit 3\n")
        other.chmod(0o755)
        corpora = {"s": self.corpus}
        self.assertEqual(l4.run_cases(self.corpus, corpora, [l4.Case("s", "hello", "1ms", board="board")])[0], [])
        got = l4.run_cases(self.corpus, corpora, [l4.Case("s", "hello", "1ms", board="other")])[0]
        self.assertEqual(got, ["hello: exit status 3: no message"])

    def test_the_corevalidation_cases_run_on_the_armcm33_board_and_the_rest_on_the_full_board(self):
        on_cmsis = [c.name for c in l4.CASES if c.board == l4.CMSIS]
        self.assertEqual(on_cmsis, [f"CoreValidation-CM33-GCC-{o}" for o in ("none", "balanced", "size", "speed")])
        self.assertEqual({c.board for c in l4.CASES if c.board != l4.CMSIS}, {l4.FULL})

    def test_failures_name_the_case_and_the_reason(self):
        self.assertIn("not in the corpus manifest", l4.run_case("x", self.corpus, "nope", "1ms")[0])
        got, cost = l4.run_case(self.board('echo "board: stopped: Lockup" >&2; exit 2'), self.corpus, "hello", "1ms")
        self.assertEqual(got, "hello: exit status 2: board: stopped: Lockup")
        self.assertRegex(cost, r"^\d+\.\d\d s wall$")
        got = l4.run_case(self.board("exit 3"), self.corpus, "hello", "1ms")[0]
        self.assertEqual(got, "hello: exit status 3: no message")
        got = l4.run_case(self.board("echo Booting"), self.corpus, "hello", "1ms")[0]
        self.assertIn("hello: no console line matches /Hello World! (.*)/; console: 'Booting\\n'", got)
        self.assertEqual(l4.run_case(self.board("exec sleep 5"), self.corpus, "slow", "1ms"),
                         ("slow: no end within 1 s of wall-clock time", None))

    def test_the_cases_name_the_images_of_the_acceptance_scope(self):
        names = [c.name for c in l4.CASES]
        for expected in ("sample.basic.helloworld", "sample.basic.helloworld.hw_stack_protection", "arch.arm.interrupt",
                         "arch.arm.swap.common.fpu_sharing", "arch.arm.user.stack.float",
                         "CoreValidation-CM33-GCC-none", "CoreValidation-CM33-GCC-speed"):
            self.assertIn(expected, names)


def gpio_line(pin, at_ns, level="high", port="gpioh.pin"):
    """A `SIM-GPIO` line of the `--gpio=` trace of pin `pin` of `port` at `at_ns` nanoseconds."""
    return f"SIM-GPIO pin={port}[{pin}] level={level} at={at_ns // 1_000_000}.{at_ns % 1_000_000:06d}ms\n"


def trace(*changes):
    """The `gpio_trace` of gpioh.pin of the (pin, milliseconds) `changes`, through their trace lines."""
    return l4.gpio_trace("".join(gpio_line(pin, round(ms * 1_000_000)) for pin, ms in changes), "gpioh.pin")


MS = 1_000_000  # nanoseconds


class PinsTest(unittest.TestCase):
    ONE = l4.Pins("gpioh.pin", 0x80, 0x80, period_ms=101)  # RCC_ClockConfig's rule on PH7
    TWO = l4.Pins("gpioh.pin", 0xC0, 0xC0, period_ms=202, alternate_ms=101)  # GPIO_IOToggle's rule

    def test_the_trace_lines_of_the_pin_array_are_parsed_by_pin_number(self):
        err = ("SIM-STATS x=1\n" + gpio_line(7, 841_000) + gpio_line(6, 101_832_150, "low") +
               gpio_line(7, 202_832_100, "low") + gpio_line(7, 5 * MS, port="gpioi.pin") + gpio_line(3, MS, port="gpioh"))
        self.assertEqual(l4.gpio_trace(err, "gpioh.pin"),
                         {7: [(841_000, "high"), (202_832_100, "low")], 6: [(101_832_150, "low")]})
        self.assertEqual(l4.gpio_trace(err, "gpioi.pin"), {7: [(5 * MS, "high")]})
        self.assertEqual(l4.gpio_trace(err, "gpioa.pin"), {})

    def test_a_malformed_trace_line_is_no_change(self):
        for line in ("SIM-GPIO pin=gpioh.pin[7] level=high at=1.5ms\n", "SIM-GPIO pin=gpioh.pin[7] level=up at=1.000000ms\n",
                     "SIM-GPIO pin=gpioh.pin7 level=high at=1.000000ms\n", " SIM-GPIO pin=gpioh.pin[7] level=high at=1.000000ms\n",
                     "SIM-GPIO pin=gpioh.pin[7] level=high at=1.000000ms x\n", "SIM-GPIO port=h moder=0x1 odr=0x2\n"):
            self.assertEqual(l4.gpio_trace(line, "gpioh.pin"), {}, line)

    def test_the_real_traces_of_the_toggling_examples_pass(self):
        # u585-full --for=650ms --gpio=gpioh.pin of the corpus images (the RCC_ClockConfig set-up edges first)
        io_toggle = trace((7, 0.841), (6, 101.83215), (7, 202.8321), (6, 303.832025), (7, 404.832143), (6, 505.832068),
                          (7, 606.832187))
        self.assertIsNone(l4.pins_verdict(self.TWO, io_toggle))
        clock_config = trace((7, 0.892406), (6, 0.896356), (7, 0.909512), (7, 101.87885), (7, 202.8789), (7, 303.878781))
        self.assertIsNone(l4.pins_verdict(l4.Pins("gpioh.pin", 0xC0, 0x80, period_ms=101), clock_config))

    def test_a_quiet_output_pin_fails(self):
        self.assertEqual(l4.pins_verdict(l4.Pins("gpioh.pin", 0xC0), trace((6, 1))), "gpioh.pin[7] shows no change")
        self.assertIsNone(l4.pins_verdict(l4.Pins("gpioh.pin", 0xC0), trace((6, 1), (7, 2))))

    def test_a_toggling_pin_needs_three_changes(self):
        self.assertEqual(l4.pins_verdict(self.ONE, trace((7, 1), (7, 102))), "gpioh.pin[7] shows 2 change(s), fewer than 3")
        self.assertEqual(l4.pins_verdict(l4.Pins("gpioh.pin", 0, 0x80, period_ms=101), {}),
                         "gpioh.pin[7] shows 0 change(s), fewer than 3")

    def test_a_spacing_of_a_toggling_pin_lies_within_a_millisecond_of_its_period(self):
        self.assertIsNone(l4.pins_verdict(self.ONE, trace((7, 1), (7, 102), (7, 203))))  # on the period
        self.assertIsNone(l4.pins_verdict(self.ONE, trace((7, 1), (7, 102), (7, 202))))  # period - 1
        self.assertIsNone(l4.pins_verdict(self.ONE, trace((7, 1), (7, 102), (7, 203.999999))))
        self.assertEqual(l4.pins_verdict(self.ONE, trace((7, 1), (7, 102), (7, 201.999999))),
                         "gpioh.pin[7] change at 102.000000 ms and 201.999999 ms, 99.999999 ms apart, outside [100, 102) ms")
        self.assertIn("102.000000 ms apart, outside [100, 102) ms",
                      l4.pins_verdict(self.ONE, trace((7, 1), (7, 102), (7, 204))))
        self.assertIn("at 203.000000 ms and 306.000000 ms",  # every spacing from the second change on
                      l4.pins_verdict(self.ONE, trace((7, 1), (7, 102), (7, 203), (7, 306))))

    def test_the_first_change_is_no_spacing(self):
        # a set-up change 30 ms before the first toggle, and a first delay from any phase of a tick
        self.assertIsNone(l4.pins_verdict(self.ONE, trace((7, 1), (7, 31), (7, 132), (7, 233))))
        self.assertIsNone(l4.pins_verdict(self.ONE, trace((7, 0.9), (7, 101.87), (7, 202.87))))

    def test_two_toggling_pins_that_alternate_pass(self):
        self.assertIsNone(l4.pins_verdict(self.TWO, trace((7, 1), (6, 102), (7, 203), (6, 304), (7, 405), (6, 506))))

    def test_two_toggling_pins_that_change_in_the_same_instant_fail(self):
        got = l4.pins_verdict(self.TWO, trace((7, 1), (6, 1), (7, 203), (6, 203), (7, 405), (6, 405)))
        self.assertEqual(got, "gpioh.pin[6] and gpioh.pin[7] change in the same instant, at 203.000000 ms")

    def test_two_toggling_pins_that_change_out_of_turn_fail(self):
        # each pin keeps its period from its second change on, but PH7 changes twice between two changes of PH6
        got = l4.pins_verdict(self.TWO, trace((7, 1), (6, 102), (7, 203), (7, 405), (6, 506), (7, 607), (6, 708)))
        self.assertEqual(got, "gpioh.pin[7] changes twice in a row, at 203.000000 ms and 405.000000 ms")

    def test_two_toggling_pins_too_close_or_too_far_apart_fail(self):
        got = l4.pins_verdict(self.TWO, trace((7, 1), (6, 52), (7, 203), (6, 254), (7, 405), (6, 456)))
        self.assertEqual(got, "gpioh.pin[7] and gpioh.pin[6] change at 203.000000 ms and 254.000000 ms, "
                              "51.000000 ms apart, outside [100, 102) ms")
        self.assertIn("102.000000 ms apart", l4.pins_verdict(self.TWO, trace((7, 1), (6, 103), (7, 203), (6, 305),
                                                                               (7, 405), (6, 507))))

    def test_a_rule_without_alternation_does_not_check_the_turns(self):
        both = l4.Pins("gpioh.pin", 0xC0, 0xC0, period_ms=202)
        self.assertIsNone(l4.pins_verdict(both, trace((7, 1), (6, 1), (7, 203), (6, 203), (7, 405), (6, 405))))

    def test_a_rule_without_toggling_pins_only_checks_the_outputs(self):
        self.assertIsNone(l4.pins_verdict(l4.Pins("gpioh.pin", 0x80), trace((7, 1))))

    def test_the_core_ends_outside_the_fault_handlers_and_not_locked_up(self):
        line = lambda exc, lock: f"SIM-STATS x=1\nSIM-CORE exception={exc} lockup={lock}\nSIM-GPIO port=h moder=0x1 odr=0x2\n"
        for exc in (0, 2, 11, 15, 16):  # thread mode, NMI, SVCall, SysTick, an interrupt: normal ends
            self.assertIsNone(l4.core_verdict(line(exc, 0)), exc)
        for exc in (3, 4, 5, 6, 7):
            self.assertIn(f"fault handler (exception {exc})", l4.core_verdict(line(exc, 0)))
        self.assertIn("locked up", l4.core_verdict(line(0, 1)))
        self.assertEqual(l4.core_verdict("SIM-STATS x=1\n"), "no SIM-CORE line")

    def test_an_unreadable_core_gives_its_reason(self):
        out = "SIM-STATS x=1\nSIM-CORE unreadable: guest memory fault at 0xe000edf0\n"
        self.assertEqual(l4.core_verdict(out), "the core was unreadable: guest memory fault at 0xe000edf0")

    def test_the_clock_is_the_cycles_over_the_simulated_time(self):
        self.assertIsNone(l4.clock_verdict(150, 47_900_000, 300))
        self.assertIn("averaged 4.0 MHz", l4.clock_verdict(150, 1_200_000, 300))


class RunPinsCaseTest(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.TemporaryDirectory()
        self.addCleanup(self.dir.cleanup)
        self.corpus = pathlib.Path(self.dir.name)
        (self.corpus / "manifest.json").write_text(json.dumps({"tests": [
            {"name": "led", "elf": "led.elf", "pass_fail": {"channel": "no console"}}]}))

    def board(self, script):
        path = self.corpus / "board"
        path.write_text("#!/bin/sh\n" + script + "\n")
        path.chmod(path.stat().st_mode | stat.S_IXUSR)
        return str(path)

    def stderr_board(self, stderr):
        """A board that prints `stderr` (text without single quotes) and records its arguments in `calls`."""
        return self.board('echo "$@" >> ' + str(self.corpus / "calls") + "\nprintf '%s' '" + stderr + "' >&2")

    TOGGLING = "".join(gpio_line(pin, ms * MS) for pin, ms in ((7, 1), (6, 102), (7, 203), (6, 304), (7, 405), (6, 506)))
    RUNNING = "SIM-STATS cpu_cycles=104000000\nSIM-CORE exception=0 lockup=0\n"

    def test_a_case_with_a_pin_rule_runs_once_to_its_budget_and_judges_the_trace(self):
        board = self.stderr_board(self.RUNNING + self.TOGGLING)
        case = l4.Case("c", "led", "650ms", pins=l4.Pins("gpioh.pin", 0xC0, 0xC0, period_ms=202, alternate_ms=101),
                       min_mhz=150)
        failure, cost = l4.run_pins_case(board, self.corpus, case)
        self.assertIsNone(failure)
        self.assertRegex(cost, r"^104000000 cycles, \d+\.\d\d s wall$")
        calls = (self.corpus / "calls").read_text().splitlines()
        self.assertEqual(calls, [f"--for=650ms --stats --gpio=gpioh.pin {self.corpus / 'led.elf'}"])
        # the clock over the one run's budget: 104 M cycles in 650 ms average 160 MHz
        got = l4.run_pins_case(board, self.corpus, case._replace(min_mhz=161))[0]
        self.assertEqual(got, "led: the core averaged 160.0 MHz, below the 161 MHz of the booted clock tree")

    def test_failures_name_the_case_and_the_rule(self):
        stuck = self.stderr_board(self.RUNNING + gpio_line(6, MS) + gpio_line(7, 2 * MS))
        case = l4.Case("c", "led", "650ms", pins=l4.Pins("gpioh.pin", 0xC0, 0x80, period_ms=101))
        self.assertEqual(l4.run_pins_case(stuck, self.corpus, case)[0],
                         "led: gpioh.pin[7] shows 1 change(s), fewer than 3")
        slow_clock = self.board('printf "SIM-STATS cpu_cycles=1200000\\nSIM-CORE exception=0 lockup=0\\n" >&2')
        got = l4.run_pins_case(slow_clock, self.corpus, l4.Case("c", "led", "300ms", min_mhz=150))[0]
        self.assertIn("led: the core averaged 4.0 MHz", got)
        nostats = self.board('echo "SIM-CORE exception=0 lockup=0" >&2')
        self.assertIn("no cpu_cycles", l4.run_pins_case(nostats, self.corpus, l4.Case("c", "led", "1ms", min_mhz=1))[0])
        self.assertEqual(l4.run_pins_case(nostats, self.corpus, case)[0], "led: gpioh.pin[6] shows no change")
        self.assertIn("exit status 2: stopped",
                      l4.run_pins_case(self.board("echo stopped >&2; exit 2"), self.corpus, case)[0])
        self.assertIn("not in the corpus manifest", l4.run_pins_case(stuck, self.corpus, case._replace(name="nope"))[0])

    def test_a_core_that_faulted_or_locked_up_fails_whatever_the_pins_and_clock_reached(self):
        case = l4.Case("c", "led", "650ms", pins=l4.Pins("gpioh.pin", 0xC0, 0xC0, period_ms=202, alternate_ms=101),
                       min_mhz=150)
        for line, want in [("exception=3 lockup=0", "ended in a fault handler (exception 3)"),
                           ("exception=7 lockup=0", "ended in a fault handler (exception 7)"),
                           ("exception=0 lockup=1", "ended locked up")]:
            board = self.stderr_board(f"SIM-STATS cpu_cycles=104000000\nSIM-CORE {line}\n" + self.TOGGLING)
            got = l4.run_pins_case(board, self.corpus, case)[0]
            self.assertEqual(got, f"led: the core {want}")
        failure, cost = l4.run_pins_case(self.stderr_board("SIM-STATS cpu_cycles=104000000\n" + self.TOGGLING),
                                         self.corpus, case)
        self.assertEqual(failure, "led: no SIM-CORE line")
        self.assertRegex(cost, r"^104000000 cycles, ")

    def test_a_run_past_the_wall_clock_bound_fails(self):
        with unittest.mock.patch.object(l4, "PINS_TIMEOUT_S", 1):
            got = l4.run_pins_case(self.board("exec sleep 5"), self.corpus, l4.Case("c", "led", "1ms", min_mhz=1))
        self.assertEqual(got, ("led: no end within 1 s of wall-clock time", None))

    def test_run_cases_dispatches_on_the_kind_of_case(self):
        board = self.board('printf "SIM-STATS cpu_cycles=48000000\\nSIM-CORE exception=0 lockup=0\\n" >&2')
        failures, costs = l4.run_cases(self.corpus, {"c": self.corpus}, [l4.Case("c", "led", "300ms", min_mhz=150, board="board")])
        self.assertEqual(failures, [])
        self.assertRegex(costs[0], r"^led: 48000000 cycles, \d+\.\d\d s wall$")


class SelectionTest(unittest.TestCase):
    def test_excluded_examples_are_no_cases_and_say_why(self):
        self.assertFalse({c.name for c in l4.CASES} & set(l4.EXCLUDED))
        self.assertTrue(all(len(reason) > 20 for reason in l4.EXCLUDED.values()))

    def test_the_cube_cases_are_judged_by_pins_or_clock_not_by_a_console(self):
        for case in l4.CASES:
            if case.suite == "stm32cubeu5":
                self.assertTrue(case.pins or case.min_mhz, case.name)

    def test_the_toggling_cases_trace_the_led_pins_long_enough_for_three_changes(self):
        # the budget is the instant of the last of the six pin samples the rule replaced: 300 ms + 5 x 70 ms; a toggling
        # pin's first change comes within one period of the loop's start and each further one a period later, so three
        # changes take at most three periods, plus the 1 ms the rule allows on each spacing, after the loop starts; the
        # check bounds only that part: the boot before the loop (reset to the clock setup) must fit in what the budget
        # leaves over, 41 ms for the 202 ms period, which this check doesn't measure
        for case in l4.CASES:
            if case.pins and case.pins.toggling:
                self.assertEqual(case.pins.port, "gpioh.pin", case.name)
                self.assertEqual(case.budget, "650ms", case.name)
                self.assertGreater(case.pins.period_ms, 0, case.name)
                budget_ms = int(case.budget.removesuffix("ms"))
                self.assertGreaterEqual(budget_ms, 3 * (case.pins.period_ms + 1), case.name)


if __name__ == "__main__":
    unittest.main()
