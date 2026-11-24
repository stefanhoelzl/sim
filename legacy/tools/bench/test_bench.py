"""Unit tests of the benchmark tooling (pure logic only; run by the gate: python3 -m unittest discover)."""
import ast, importlib.util, json, os, pathlib, re, subprocess, sys, tempfile, time, tomllib, unittest
from unittest import mock

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[2]  # the repository: legacy/bench/, sources/
sys.path.insert(0, str(HERE))
import bench  # noqa: E402
import matrix  # noqa: E402

spec = importlib.util.spec_from_file_location("bench_build", ROOT / "legacy/bench/build.py")
build = importlib.util.module_from_spec(spec)
spec.loader.exec_module(build)


class Topology(unittest.TestCase):
    def test_cpu_list(self):
        self.assertEqual(bench.parse_cpu_list("0-3,8,10-11\n"), [0, 1, 2, 3, 8, 10, 11])
        self.assertEqual(bench.parse_cpu_list(""), [])

    def test_one_thread_per_physical_core(self):
        smt = {0: "0-1", 1: "0-1", 2: "2-3", 3: "2-3", 4: "4,12", 12: "4,12"}
        self.assertEqual(bench.physical_cores(smt), [0, 2, 4])
        self.assertEqual(bench.physical_cores({0: "0", 1: "1"}), [0, 1])

    def test_choose_avoids_core_zero(self):
        self.assertEqual(bench.choose_cpus([0, 2, 4, 6], 2), [4, 6])
        self.assertEqual(bench.choose_cpus([0, 2], 2), [0, 2])
        with self.assertRaises(ValueError):
            bench.choose_cpus([0, 2], 3)


class Parsing(unittest.TestCase):
    SCRIPT = ("   qemu-system-arm  11/11  1000000 cycles:u:  \n"
              "      CPU 0/TCG  11/14  1000000 cycles:u:  \n"
              "      CPU 0/TCG  11/14  1000000 cycles:u:  \n"
              "      CPU 0/TCG  11/14  1000000 instructions:u:  \n"
              "      call_rcu  11/12  1000000 cycles:u:  \n"
              "PERF_RECORD_FORK(1:2)\n")

    def test_perf_script_sums_the_periods_per_thread(self):
        self.assertEqual(bench.parse_perf_script(self.SCRIPT),
                         {(11, 11): {"comms": ["qemu-system-arm"], "cycles": 1_000_000, "instructions": 0},
                          (11, 14): {"comms": ["CPU 0/TCG"], "cycles": 2_000_000, "instructions": 1_000_000},
                          (11, 12): {"comms": ["call_rcu"], "cycles": 1_000_000, "instructions": 0}})
        self.assertEqual(bench.parse_perf_script(""), {})

    def test_thread_keeps_every_comm_it_was_seen_under(self):
        script = ("  qemu-system-arm  11/14  1000000 cycles:u:  \n"
                  "        CPU 0/TCG  11/14  1000000 cycles:u:  \n"
                  "        CPU 0/TCG  11/14  1000000 cycles:u:  \n")
        self.assertEqual(bench.parse_perf_script(script)[(11, 14)]["comms"], ["qemu-system-arm", "CPU 0/TCG"])

    def test_soc_thread_rule_per_simulator(self):
        soc = bench.is_soc_thread
        self.assertTrue(soc("ours", 7, 7, ["u585-bench"]))
        self.assertFalse(soc("ours", 7, 9, ["jit-compile"]), "a compile worker is not an SoC thread")
        self.assertTrue(soc("unicorn", 7, 7, ["bench-unicorn"]))
        for sim in ("qemu", "qemu-icount"):
            self.assertTrue(soc(sim, 7, 9, ["CPU 0/TCG"]), "vCPU thread")
            self.assertTrue(soc(sim, 7, 9, ["ALL CPUs/TCG"]), "round-robin TCG (-icount)")
            self.assertTrue(soc(sim, 7, 7, ["qemu-system-arm"]), "the main loop runs devices, timers and DMA")
            self.assertFalse(soc(sim, 7, 8, ["call_rcu"]), "RCU housekeeping")
        self.assertTrue(soc("renode", 7, 20, ["bench.cpu[0]"]))
        for tid, comm in ((7, "renode"), (19, "Shell thread"), (21, "MasterTimeSourc"), (22, ".NET Tiered Com")):
            self.assertFalse(soc("renode", 7, tid, [comm]), comm)
        with self.assertRaises(ValueError):
            bench.is_soc_thread("nosuchsim", 1, 1, ["x"])

    def test_soc_thread_matches_any_comm_seen_for_the_tid(self):
        self.assertTrue(bench.is_soc_thread("qemu", 7, 9, ["qemu-system-arm", "CPU 0/TCG"]), "vCPU thread before its rename")
        self.assertTrue(bench.is_soc_thread("renode", 7, 20, ["dotnet", "bench.cpu[0]"]))
        self.assertFalse(bench.is_soc_thread("renode", 7, 20, ["dotnet", "Shell thread"]))

    def test_thread_totals_soc_and_all(self):
        total, soc = bench.thread_totals("qemu", bench.parse_perf_script(self.SCRIPT))
        # vCPU thread 2 Mc + main loop 1 Mc; call_rcu only in the total
        self.assertEqual((total, soc), ({"cycles": 4_000_000, "instructions": 1_000_000}, 3_000_000))

    def test_comm_race_attributes_the_vcpu_thread_to_the_old_name(self):
        # perf attributed the vCPU thread's samples to 'qemu-system-arm' only (seen 2026-10-25): the old
        # name-only rule found no vCPU thread and raised "no main thread"
        threads = bench.parse_perf_script("  qemu-system-arm  11/11  1000000 cycles:u:  \n"
                                          "  qemu-system-arm  11/14  2000000 cycles:u:  \n"
                                          "  qemu-system-arm  11/14  1000000 cycles:u:  \n"
                                          "         CPU 0/TCG  11/14  1000000 cycles:u:  \n")
        total, soc = bench.thread_totals("qemu", threads)
        self.assertEqual((total["cycles"], soc), (5_000_000, 5_000_000))

    def test_no_soc_thread_with_samples_is_below_one_sample_period_not_an_error(self):
        # Renode: only start-up threads sampled; ours: only a worker thread sampled
        threads = {(1, 2): {"comms": ["Shell thread"], "cycles": 5_000_000, "instructions": 0}}
        self.assertEqual(bench.thread_totals("renode", threads), ({"cycles": 5_000_000, "instructions": 0}, 0))
        self.assertEqual(bench.thread_totals("ours", {(1, 2): {"comms": ["w"], "cycles": 3, "instructions": 1}}),
                         ({"cycles": 3, "instructions": 1}, 0))
        self.assertEqual(bench.thread_totals("qemu", {}), ({"cycles": 0, "instructions": 0}, 0))

    def test_schedstat(self):
        self.assertEqual(bench.parse_schedstat("123456789 4000 17\n"), 123456789)

    def test_psi(self):
        text = "some avg10=1.50 avg60=2.00 avg300=3.00 total=123\nfull avg10=0.00 avg60=0.00 avg300=0.00 total=0\n"
        self.assertEqual(bench.parse_psi(text), {"avg10": 1.5, "total_us": 123})
        with self.assertRaises(ValueError):
            bench.parse_psi("")

    def test_foreign_stall(self):
        p = lambda t: {"avg10": 0.0, "total_us": t}  # noqa: E731
        self.assertAlmostEqual(bench.foreign_stall(p(0), p(300_000), p(0), p(100_000), 2.0), 0.1)
        self.assertEqual(bench.foreign_stall(p(0), p(100), p(0), p(500), 1.0), 0.0)
        self.assertEqual(bench.foreign_stall(p(0), p(10**9), p(0), p(0), 1.0), 1.0)
        self.assertEqual(bench.foreign_stall(p(0), p(1), p(0), p(0), 0.0), 0.0)

    def test_result_fields(self):
        out = "noise\nBENCH scenario=S3-timer target=qemu-an505 irqs=100 sim_us=1000\nBENCH-END ok\n"
        self.assertEqual(bench.result_fields(out),
                         {"scenario": "S3-timer", "target": "qemu-an505", "irqs": "100", "sim_us": "1000"})
        self.assertEqual(bench.result_fields("nothing"), {})


class Statistics(unittest.TestCase):
    def test_stats(self):
        s = bench.stats([10.0, 10.0, 10.0])
        self.assertEqual((s["median"], s["mad"], s["cv"], s["n"], s["unreliable"]), (10.0, 0.0, 0.0, 3, False))
        s = bench.stats([1.0, 2.0, 10.0])
        self.assertEqual((s["median"], s["mad"]), (2.0, 1.0))
        self.assertTrue(s["unreliable"])
        self.assertEqual(bench.stats([5.0])["cv"], 0.0)
        self.assertIsNone(bench.stats([]))


COREMARK_OK = "\n".join(bench.COREMARK_KNOWN + [bench.COREMARK_NO_TIMEBASE, "Errors detected",
                                                "BENCH scenario=S1-coremark target=x iterations=1", "BENCH-END ok"])


class Validation(unittest.TestCase):
    def test_ok_and_failures(self):
        good = "BENCH scenario=S3-timer target=x irqs=100000\nBENCH-END ok\n"
        self.assertEqual(bench.validate("S3-timer", good, 0, "x"), (True, ""))
        self.assertFalse(bench.validate("S2-const", "BENCH scenario=S2-const x\nBENCH-END fail\n", 1, "x")[0])
        self.assertIn("result line", bench.validate("S2-ptr", good, 0, "x")[1])
        bad = "BENCH scenario=S3-dma target=x data=bad\nBENCH-END ok\n"
        self.assertIn("data=bad", bench.validate("S3-dma", bad, 0, "x")[1])

    def test_s2_acc_on_every_target(self):
        for target, status in bench.S2_UART_STATUS.items():
            want = bench.s2_acc(matrix.S2_ITERS, status)
            good = f"BENCH scenario=S2-ptr target={target} iters={matrix.S2_ITERS} acc=0x{want:08x}\nBENCH-END ok\n"
            self.assertEqual(bench.validate("S2-ptr", good, 0, target), (True, ""), target)
            wrong = good.replace(f"acc=0x{want:08x}", "acc=0x00000000")
            ok, detail = bench.validate("S2-ptr", wrong, 0, target)
            self.assertFalse(ok, f"{target}: the old always-zero checksum no longer passes")
            self.assertIn("S2 acc 0x00000000", detail)
        ok, detail = bench.validate("S2-const", "BENCH scenario=S2-const target=u585\nBENCH-END ok\n", 0, "u585")
        self.assertEqual(ok, False)
        self.assertRegex(detail, r"^S2 acc None, expected 0x[0-9a-f]{8}$")

    def test_s2_acc_follows_the_firmware_loop(self):
        # rotl32(acc + s + i, 5) ^ s, i = 0, 1, ...
        self.assertEqual(bench.s2_acc(1, 1), 33, "rotl(1, 5) ^ 1")
        self.assertEqual(bench.s2_acc(2, 1), 1121, "rotl(33 + 1 + 1, 5) ^ 1")
        self.assertEqual(bench.s2_acc(0, 5), 0)
        self.assertEqual(bench.s2_acc(1, 0x8000_0000), 0x8000_0010, "the rotate carries the top bit round")
        for status in bench.S2_UART_STATUS.values():
            self.assertNotEqual(bench.s2_acc(1000, status), bench.s2_acc(1000, status ^ 1), "every read value counts")
        self.assertNotEqual(bench.s2_acc(1000, 0), bench.s2_acc(1001, 0), "a zero status still checks the loop count")
        self.assertEqual(bench.S2_UART_STATUS["u585"], 0x0280_00C0 | 1 << 21, "USART-007-isr-reset-usart reset value + TEACK")

    def test_s4_result(self):
        self.assertEqual(matrix.s4_result(0, 7), 7)
        self.assertNotEqual(matrix.s4_result(2, 7), matrix.s4_result(1, 7), "every function changes the result")
        self.assertNotEqual(matrix.s4_result(5, 7), matrix.s4_result(5, 8))
        good = f"BENCH scenario=S4-startup target=x funcs={matrix.S4_FUNCS} result=0x{bench.S4_RESULT:08x}\nBENCH-END ok\n"
        self.assertEqual(bench.validate("S4-startup", good, 0, "x"), (True, ""))
        for wrong in (good.replace(f"{bench.S4_RESULT:08x}", "00000000"), good.replace(f"funcs={matrix.S4_FUNCS}", "funcs=1"),
                      good.replace("result=", "res=")):
            self.assertFalse(bench.validate("S4-startup", wrong, 0, "x")[0], wrong)

    def test_s3_counts_and_time(self):
        def line(sc, fields):
            return f"BENCH scenario={sc} target=x {fields}\nBENCH-END ok\n"
        t = matrix.S3_TICKS
        for sc, fields, ok in [
            ("S3-timer", f"irqs={t} sim_us={t * 10}", True),
            ("S3-timer", f"irqs={t - 1} sim_us={t * 10}", False),
            ("S3-multitimer", f"irqs={t},{t * 2 // 5},{t * 4 // 25} sim_us=1", True),
            ("S3-multitimer", f"irqs={t},39861,15906 sim_us=1", True),  # Renode's rates
            ("S3-multitimer", f"irqs={t},{t * 2 // 5},{t // 2} sim_us=1", False),
            ("S3-multitimer", f"irqs={t},38900,{t * 4 // 25} sim_us=1", False),
            ("S3-multitimer", f"irqs={t + 1},{t * 2 // 5},{t * 4 // 25} sim_us=1", False),
            ("S3-multitimer", f"irqs={t},1 sim_us=1", False),
            ("S3-dma", f"blocks={matrix.S3_BLOCKS} irqs={matrix.S3_BLOCKS} data=ok", True),
            ("S3-dma", f"blocks={matrix.S3_BLOCKS} irqs={matrix.S3_BLOCKS - 1} data=ok", False),
            ("S3-timdma", f"transfers={t} irqs={t // 1000} sim_us=1", True),
            ("S3-timdma", f"transfers={t - 1000} irqs={t // 1000 - 1} sim_us=1", False),
        ]:
            self.assertEqual(bench.validate(sc, line(sc, fields), 0, "x")[0], ok, (sc, fields))

    def test_s2_unknown_target_fails(self):
        out = "BENCH scenario=S2-const target=x acc=0x00000000\nBENCH-END ok\n"
        ok, detail = bench.validate("S2-const", out, 0, "no-such-target")
        self.assertFalse(ok)
        self.assertIn("no expected status value", detail)

    def test_embench(self):
        def out(**fields):
            kv = " ".join(f"{k}={v}" for k, v in {"target": "x", "cpu_mhz": matrix.EMBENCH_CPU_MHZ, "correct": 1,
                                                  **fields}.items())
            return f"BENCH scenario=S5-crc32 {kv}\nBENCH-END ok\n"
        self.assertEqual(bench.validate("S5-crc32", out(), 0, "x"), (True, ""))
        for bad in (out(correct=0), out(correct=-1), out(cpu_mhz=1), out().replace("BENCH-END ok", "BENCH-END fail"),
                    out().replace("S5-crc32", "S5-edn")):
            self.assertFalse(bench.validate("S5-crc32", bad, 0, "x")[0], bad)
        self.assertIn("verify_benchmark", bench.validate("S5-crc32", out(correct=0), 0, "x")[1])

    def test_verify_ours_runs_each_kernel_on_the_cpu_only_machine(self):
        good = f"BENCH scenario=S5-{{}} target=u585 cpu_mhz={matrix.EMBENCH_CPU_MHZ} correct=1\nBENCH-END ok\n"
        calls = []

        def fake_run(argv, **kw):
            calls.append(argv)
            sc = pathlib.Path(argv[-1]).stem
            if sc == "S5-edn":
                raise subprocess.TimeoutExpired(argv, kw["timeout"])
            out = good.format(sc[3:]).replace("correct=1", "correct=0") if sc == "S5-st" else good.format(sc[3:])
            return subprocess.CompletedProcess(argv, 0, out, "")
        failures = bench.verify_ours("/fw", "/bin/u585-cpu-only", ["S5-crc32", "S5-edn", "S5-st"], run=fake_run)
        self.assertEqual(set(failures), {"S5-edn", "S5-st"})
        self.assertIn("no result within", failures["S5-edn"])
        self.assertIn("verify_benchmark", failures["S5-st"])
        self.assertEqual(calls[0], ["/bin/u585-cpu-only", "--hclk=160MHz", "/fw/u585/S5-crc32.elf"])

    def test_coremark(self):
        self.assertEqual(bench.validate("S1-coremark", COREMARK_OK, 0, "x"), (True, ""))
        crc_error = COREMARK_OK.replace(bench.COREMARK_KNOWN[1], "[0]ERROR! list crc 0x1234 - should be 0xe714")
        ok, detail = bench.validate("S1-coremark", crc_error, 0, "x")
        self.assertFalse(ok)
        self.assertIn("0xe714", detail)
        wrong_final = COREMARK_OK.replace("[0]crcfinal      : 0x4983", "[0]crcfinal      : 0x055c")
        ok, detail = bench.validate("S1-coremark", wrong_final, 0, "x")
        self.assertFalse(ok, "a wrong result over all iterations (the 1a-γ layout bug)")
        self.assertIn("crcfinal", detail)


class Commands(unittest.TestCase):
    def test_sim_commands(self):
        with tempfile.TemporaryDirectory() as d:
            work = pathlib.Path(d)
            argv, out, info = bench.sim_command("qemu", "S1-coremark", "/f.elf", work)
            self.assertEqual((argv[-2:], out, info), (["-kernel", "/f.elf"], None, None))
            self.assertNotIn("-icount", argv)
            self.assertIn("-icount", bench.sim_command("qemu", "S3-timer", "/f.elf", work)[0])
            for sc in ("S1-coremark", "S2-const", "S2-ptr", "S4-startup"):
                argv = bench.sim_command("qemu-icount", sc, "/f.elf", work)[0]
                self.assertEqual(argv, bench.QEMU_BASE + bench.QEMU_ICOUNT + ["-kernel", "/f.elf"], sc)
                self.assertNotIn("-icount", bench.sim_command("qemu", sc, "/f.elf", work)[0], sc)
            for sc in ("S3-timer", "S3-dma"):  # N/A as a cell, but the command is the same as plain qemu's
                self.assertEqual(bench.sim_command("qemu-icount", sc, "/f.elf", work),
                                 bench.sim_command("qemu", sc, "/f.elf", work))
            argv, out, info = bench.sim_command("renode", "S2-const", "/f.elf", work)
            self.assertEqual(argv[:4], ["renode", "--disable-gui", "-P", "-1"])
            script = (work / "run.resc").read_text()
            self.assertIn("sysbus LoadELF @/f.elf", script)
            self.assertIn(f"CreateFileBackend @{out}", script)
            self.assertIn(str(info), script)
            self.assertIn("monitor.Parse('quit')", script)
            self.assertEqual(bench.sim_command("unicorn", "S2-const", "/f.elf", work)[0],
                             [str(bench.UNICORN_BIN), "/f.elf"])
            self.assertEqual(bench.sim_command("ours", "S1-coremark", "/f.elf", work),
                             ([str(bench.OURS_CPU_ONLY_BIN), "--hclk=160MHz", "/f.elf"], None, None))  # timed: no exact block counters
            self.assertEqual(bench.sim_command("ours", "S1-coremark", "/f.elf", work, stats=True),
                             ([str(bench.OURS_CPU_ONLY_BIN), "--hclk=160MHz", "--stats", "/f.elf"], None, None))  # untimed stats run
            self.assertEqual(bench.sim_command("ours", "S5-edn", "/f.elf", work),
                             ([str(bench.OURS_CPU_ONLY_BIN), "--hclk=160MHz", "/f.elf"], None, None))  # S5 = CPU only like S1
            for sc in ("S2-const", "S2-ptr"):  # the machine with the peripherals S2 touches
                self.assertEqual(bench.sim_command("ours", sc, "/f.elf", work, stats=True),
                                 ([str(bench.OURS_BENCH_BIN), "--stats", "/f.elf"], None, None))
            self.assertEqual(bench.sim_command("unicorn", "S2-const", "/f.elf", work, stats=True)[0],
                             [str(bench.UNICORN_BIN), "/f.elf"])
            with self.assertRaises(ValueError):
                bench.sim_command("gem5", "S2-const", "/f.elf", work)

    def test_recorded_qemu_args_equal_commands_run(self):
        rec = bench.qemu_args_record(["qemu", "qemu-icount", "renode", "ours"], list(matrix.SCENARIOS))
        self.assertEqual(set(rec), {"qemu", "qemu-icount"})
        with tempfile.TemporaryDirectory() as d:
            for sim, groups in rec.items():
                for group, sc in (("S1/S2/S4", "S1-coremark"), ("S3", "S3-timer")):
                    if isinstance(groups[group], str):
                        self.assertTrue(groups[group].startswith("not run"), (sim, group))
                        self.assertIsNotNone(matrix.na_reason(sim, sc))
                    else:
                        argv = bench.sim_command(sim, sc, "/f.elf", pathlib.Path(d))[0]
                        self.assertEqual(argv[1:-2], groups[group], (sim, group))
        self.assertIn("-icount", rec["qemu-icount"]["S1/S2/S4"])
        self.assertNotIn("-icount", rec["qemu"]["S1/S2/S4"])

    def test_sim_stats(self):
        out = "BENCH-END ok\nSIM-STATS sim_ps=250000 cpu_cycles=1 blocks=7\n"
        self.assertEqual(bench.sim_stats(out), {"sim_ps": 250000, "cpu_cycles": 1, "blocks": 7})
        self.assertEqual(bench.sim_stats("BENCH-END ok\n"), {})

    def test_timed_runs_never_pass_stats_and_sim_stats_come_from_validation(self):
        calls = []

        def run_cell(sc, s, stats=False):
            calls.append((sc, s, stats))
            acc = bench.s2_acc(matrix.S2_ITERS, bench.S2_UART_STATUS[matrix.SIMULATORS[s]])
            out = f"BENCH scenario=S2-const target=x acc=0x{acc:08x}\nBENCH-END ok\n"
            return {"output": out + ("SIM-STATS sim_ps=5 blocks=7\n" if stats else ""), "returncode": 0,
                    "wall_s": 1.0, "foreign_stall": 0.0}

        runnable = [("S2-const", "ours"), ("S2-const", "qemu")]
        cells = {"S2-const": {s: {"runs": [], "discarded": 0} for _, s in runnable}}
        a = type("Args", (), {"reps": 3, "retries": 0, "psi_max": 10, "stall_max": 0.05})
        failed = bench.run_matrix(runnable, run_cell, cells, {}, a, wait_quiet=lambda psi_max: 0.0)
        self.assertEqual(failed, {})
        self.assertEqual(calls[:2], [("S2-const", "ours", True), ("S2-const", "qemu", True)])  # untimed
        self.assertEqual(len(calls), 2 + 3 * 2)
        self.assertTrue(all(not stats for _, _, stats in calls[2:]), "a timed run passed stats=True")
        self.assertEqual(cells["S2-const"]["ours"]["sim_stats"], {"sim_ps": 5, "blocks": 7})
        self.assertEqual(len(cells["S2-const"]["ours"]["runs"]), 3)


class Summary(unittest.TestCase):
    def test_table(self):
        st = lambda m, cv=0.01: {"median": m, "mad": 0, "cv": cv, "n": 3, "unreliable": cv > 0.03}  # noqa: E731
        result = {"method": {"primary": "cycles"}, "simulators": ["qemu", "renode", "ours"],
                  "scenarios": ["S1-coremark", "S3-dma"],
                  "cells": {"S1-coremark": {"qemu": {"primary": st(2e9)}, "renode": {"primary": st(5e9, 0.05)},
                                            "ours": {"na": "not yet"}},
                            "S3-dma": {"qemu": {"failed": "x"}, "renode": {"na": "no mem2mem"},
                                       "ours": {"na": "not yet"}}}}
        text = bench.summary(result)
        self.assertNotIn("ours /", text, "no ratio line while ours is N/A")
        self.assertIn("1.00x 2.00 Gc 1.0%", text)
        self.assertIn("2.50x 5.00 Gc 5.0%!", text)
        self.assertIn("FAILED", text)
        self.assertIn("S3-dma / renode: no mem2mem", text)
        result["method"]["primary"] = "cpu_time"
        result["cells"]["S1-coremark"]["qemu"]["primary"] = st(0.0)
        self.assertIn("- 5000000000.00 s 5.0%!", bench.summary(result))
        self.assertEqual(bench.fmt_metric(None, "cycles"), "-")

    def test_two_tables_one_per_metric_with_ratios_per_metric(self):
        st = lambda m: {"median": m, "mad": 0, "cv": 0.01, "n": 3, "unreliable": False}  # noqa: E731
        both = lambda main, allt: {"primary": st(main), "secondary": st(allt)}  # noqa: E731
        result = {"method": {"primary": "cycles"}, "simulators": ["qemu", "ours"], "scenarios": ["S4-startup"],
                  "cells": {"S4-startup": {"qemu": both(1e9, 2e9), "ours": both(3e9, 3e9)}}}
        text = bench.summary(result)
        primary, _, secondary = text.partition("\n\nsecondary metric, all threads")
        self.assertIn("primary metric, SoC threads", primary)
        self.assertIn("3.00x 3.00 Gc", primary)  # ours relative to qemu on the SoC threads
        self.assertIn("ours / qemu 3.00x", primary)
        self.assertIn("1.50x 3.00 Gc", secondary)  # on all threads
        self.assertIn("ours / qemu 1.50x", secondary)

    def test_real_time_column_from_ours_sim_time_over_wall_time(self):
        st = lambda m: {"median": m, "mad": 0, "cv": 0.01, "n": 3, "unreliable": False}  # noqa: E731
        ours_stats = {"sim_stats": {"sim_ps": 2_000_000_000_000}}  # 2 s simulated
        self.assertEqual(bench.realtime_factor({"ours": ours_stats}, 4.0), 0.5)
        self.assertIsNone(bench.realtime_factor({"ours": {"na": "not yet"}}, 4.0), "ours has no sim time")
        self.assertIsNone(bench.realtime_factor({"qemu": {}}, 4.0))
        result = {"method": {"primary": "cycles"}, "simulators": ["qemu", "ours"], "scenarios": ["S4-startup"],
                  "cells": {"S4-startup": {"qemu": {"primary": st(1e9), "secondary": st(1e9), "realtime_factor": 0.5},
                                           "ours": {"primary": st(2e9), "secondary": st(2e9)}}}}
        text = bench.summary(result)
        self.assertEqual(text.count("rt 0.5"), 2, "the real-time column is in both tables")
        self.assertIn("simulated time from ours' SIM-STATS sim_ps", text.splitlines()[0])
        ours_row = next(ln for ln in text.splitlines() if ln.startswith("S4-startup") and "2.00x" in ln)
        self.assertNotIn(" rt ", ours_row.split("2.00x")[1], "no real-time value for a cell without one")

    def test_ours_versus_competitors(self):
        st = lambda m: {"median": m, "mad": 0, "cv": 0.01, "n": 3, "unreliable": False}  # noqa: E731
        result = {"method": {"primary": "cycles"}, "simulators": ["qemu", "renode", "unicorn", "ours"],
                  "scenarios": ["S1-coremark"],
                  "cells": {"S1-coremark": {"qemu": {"primary": st(2e9)}, "renode": {"primary": st(8e9)},
                                            "unicorn": {"failed": "x"}, "ours": {"primary": st(4e9)}}}}
        text = bench.summary(result)
        self.assertIn("2.00x 4.00 Gc", text, "ours relative to qemu in the table")
        self.assertIn("S1-coremark   ours / qemu 2.00x, renode 0.50x", text)


def fake_proc(root, processes):
    """A /proc below `root`: {pid: (children, VmHWM kB or None)}; the children are listed in the file of thread `pid`."""
    for pid, (children, hwm) in processes.items():
        task = root / str(pid) / "task" / str(pid)
        task.mkdir(parents=True)
        (task / "children").write_text(" ".join(map(str, children)) + (" " if children else ""))
        (root / str(pid) / "status").write_text("Name:\tx\n" + (f"VmHWM:\t{hwm} kB\n" if hwm else "") + "Threads:\t1\n")


class PeakMemory(unittest.TestCase):
    def test_vm_hwm_is_read_from_the_status_text(self):
        self.assertEqual(bench.vm_hwm_kb("Name:\tqemu\nVmPeak:\t9 kB\nVmHWM:\t  1234 kB\nVmRSS:\t5 kB\n"), 1234)
        self.assertIsNone(bench.vm_hwm_kb("Name:\tkthreadd\n"), "a kernel thread has no VmHWM")

    def test_process_tree_lists_descendants_root_first_and_skips_the_gone(self):
        with tempfile.TemporaryDirectory() as d:
            proc = pathlib.Path(d)
            fake_proc(proc, {10: ([11, 12], 1), 11: ([13], 1), 12: ([], 1), 13: ([], 1)})
            (proc / "12" / "task" / "12" / "children").unlink()  # a thread that exited during the walk
            self.assertEqual(bench.process_tree(proc, 10), [10, 11, 12, 13])
            self.assertEqual(bench.process_tree(proc, 99), [99], "a process that is gone has no children")

    def test_peak_is_the_largest_high_water_mark_of_the_simulator_processes(self):
        with tempfile.TemporaryDirectory() as d:
            proc = pathlib.Path(d)
            fake_proc(proc, {10: ([11], 900), 11: ([12], 300), 12: ([], 500)})
            rss = bench.PeakRss(10, wrapper=False, proc=proc)
            self.assertIsNone(rss.peak_kb, "nothing sampled yet")
            rss.sample()
            self.assertEqual(rss.peak_kb, 900)
            wrapped = bench.PeakRss(10, wrapper=True, proc=proc)
            wrapped.sample()
            self.assertEqual(wrapped.peak_kb, 500, "the wrapper (perf record) is not the simulator")

    def test_a_process_that_execs_replaces_its_earlier_value(self):
        """perf's workload is forked from perf (a copy of its mm: perf's VmHWM) and then execs: the exec'd
        program's own, lower, mark replaces the earlier value."""
        with tempfile.TemporaryDirectory() as d:
            proc = pathlib.Path(d)
            fake_proc(proc, {10: ([11], 40_000), 11: ([], 40_000)})
            rss = bench.PeakRss(10, wrapper=True, proc=proc)
            rss.sample()
            (proc / "11" / "status").write_text("VmHWM:\t2000 kB\n")
            rss.sample()
            self.assertEqual(rss.peak_kb, 2000)
            (proc / "11" / "status").unlink()  # exited: its last value stays
            rss.sample()
            self.assertEqual(rss.peak_kb, 2000)

    def test_a_process_without_vm_hwm_counts_nothing(self):
        with tempfile.TemporaryDirectory() as d:
            proc = pathlib.Path(d)
            fake_proc(proc, {10: ([], None)})
            rss = bench.PeakRss(10, wrapper=False, proc=proc)
            rss.sample()
            self.assertIsNone(rss.peak_kb)

    def run_peak(self, code):
        """The peak the sampler reports for `python3 -c code`, started from this process."""
        p = subprocess.Popen([sys.executable, "-I", "-c", code])
        rss = bench.PeakRss(p.pid, wrapper=False)
        rss.start()
        p.wait()
        rss.stop.set()
        rss.join()
        return rss.peak_kb

    def test_live_peak_sees_the_child_not_the_parents_memory(self):
        ballast = bytearray(300_000_000)  # the parent's RSS, inherited by a child's ru_maxrss
        self.assertEqual(len(ballast), 300_000_000)
        small = self.run_peak("import time; time.sleep(0.3)")
        big = self.run_peak("import time; a = bytearray(120_000_000); time.sleep(0.3)")
        self.assertLess(small, 60_000, "the child's own memory, not the 300 MB of this process")
        self.assertGreaterEqual(big, 120_000)
        self.assertLess(big, 200_000)

    def test_poller_runs_until_stopped(self):
        rss = bench.PeakRss(os.getpid(), wrapper=False)
        rss.start()
        time.sleep(0.05)
        rss.stop.set()
        rss.join()
        self.assertGreater(rss.peak_kb, 0, "this process has a VmHWM")

    def test_memory_table_with_ratios_to_qemu_and_ours_over_competitor(self):
        st = lambda m, cv=0.01: {"median": m, "mad": 0, "cv": cv, "n": 3, "unreliable": cv > 0.03}  # noqa: E731
        result = {"method": {"primary": "cycles"}, "simulators": ["qemu", "renode", "unicorn", "ours"],
                  "scenarios": ["S1-coremark", "S3-dma"],
                  "cells": {"S1-coremark": {"qemu": {"peak_rss_kb": st(100 * 1024)},
                                            "renode": {"peak_rss_kb": st(400 * 1024, 0.05)},
                                            "unicorn": {"failed": "x"}, "ours": {"peak_rss_kb": st(50 * 1024)}},
                            "S3-dma": {"qemu": {"peak_rss_kb": st(100 * 1024)}, "renode": {"na": "no mem2mem"},
                                       "unicorn": {"na": "no timers"}, "ours": {"peak_rss_kb": st(75 * 1024)}}}}
        text = bench.summary(result)
        self.assertIn("peak RSS: VmHWM of the simulator's processes", text)
        self.assertIn("1.00x 100.0 MB 1.0%", text)
        self.assertIn("4.00x 400.0 MB 5.0%!", text)
        self.assertIn("0.50x 50.0 MB", text)
        self.assertIn("N/A", text)
        self.assertIn("S1-coremark   ours / qemu 0.50x, renode 0.12x", text)
        self.assertIn("(peak RSS; below 1: ours uses less)", text)

    def test_no_memory_table_without_peak_memory(self):
        st = {"median": 1e9, "mad": 0, "cv": 0.01, "n": 3, "unreliable": False}
        result = {"method": {"primary": "cycles"}, "simulators": ["qemu"], "scenarios": ["S1-coremark"],
                  "cells": {"S1-coremark": {"qemu": {"primary": st}}}}
        self.assertNotIn("peak RSS", bench.summary(result))

    def test_cell_statistics_carry_the_peak_memory(self):
        runs = [{"soc_cpu_s": 1.0, "cpu_s": 2.0, "wall_s": 3.0, "instructions": None, "peak_rss_kb": kb}
                for kb in (100, 300, 200)]
        cell = {"runs": runs}
        bench.finish_cell(cell, {"ours": cell}, use_perf=False)
        self.assertEqual(cell["peak_rss_kb"]["median"], 200)


class QemuIcountSummary(unittest.TestCase):
    def test_ratios_include_both_variants(self):
        st = lambda m: {"median": m, "mad": 0, "cv": 0.01, "n": 3, "unreliable": False}  # noqa: E731
        result = {"method": {"primary": "cycles"}, "simulators": ["qemu", "qemu-icount", "ours"],
                  "scenarios": ["S1-coremark", "S3-timer"],
                  "cells": {"S1-coremark": {"qemu": {"primary": st(2e9)}, "qemu-icount": {"primary": st(4e9)},
                                            "ours": {"primary": st(8e9)}},
                            "S3-timer": {"qemu": {"primary": st(2e9)}, "qemu-icount": {"na": "identical to qemu"},
                                         "ours": {"na": "not yet"}}}}
        text = bench.summary(result)
        self.assertIn("2.00x 4.00 Gc", text, "qemu-icount relative to qemu")
        self.assertIn("S1-coremark   ours / qemu 4.00x, qemu-icount 2.00x", text)
        self.assertIn("S3-timer / qemu-icount: identical to qemu", text)


class Matrix(unittest.TestCase):
    def test_qemu_icount_variant(self):
        self.assertEqual(matrix.COMPETITORS[:2], ["qemu", "qemu-icount"])
        self.assertEqual(matrix.SIMULATORS["qemu-icount"], matrix.SIMULATORS["qemu"])
        for sc in matrix.SCENARIOS:
            reason = matrix.na_reason("qemu-icount", sc)
            self.assertEqual(reason is not None, sc.startswith("S3"), sc)
            if reason:
                self.assertIn("identical to qemu", reason)

    def test_na(self):
        for sc in matrix.SCENARIOS:  # u585-bench has every model the u585 firmware touches (S3: TIM2..4, GPDMA1)
            self.assertIsNone(matrix.na_reason("ours", sc), sc)
        self.assertIsNone(matrix.na_reason("qemu", "S1-coremark"))
        self.assertIn("CPU-only", matrix.na_reason("unicorn", "S3-timer"))

    def test_embench_rows(self):
        self.assertEqual(len(matrix.EMBENCH_KERNELS), 19)
        self.assertEqual(matrix.GROUPS["S5-embench"], [f"S5-{k}" for k in matrix.EMBENCH_KERNELS])
        for sc in matrix.GROUPS["S5-embench"]:
            self.assertIn(sc, matrix.SCENARIOS)
            self.assertEqual(matrix.NEEDS[sc], set(), "CPU only: every simulator can run it")
            self.assertTrue(all(matrix.na_reason(s, sc) is None for s in ("qemu", "qemu-icount", "renode", "unicorn", "ours")), sc)
        self.assertEqual(bench.expand_scenarios(["S1-coremark", "S5-embench", "S5-crc32"]),
                         ["S1-coremark", *matrix.GROUPS["S5-embench"]], "groups expand in place, no repeats")
        self.assertEqual(matrix.S5_GATE_KERNELS, ["S5-crc32", "S5-matmult-int", "S5-huffbench", "S5-nbody"])
        self.assertEqual({sc for sc in matrix.DEFAULT_SCENARIOS if sc.startswith("S5-")}, set(matrix.S5_GATE_KERNELS))
        self.assertEqual(len(matrix.DEFAULT_SCENARIOS), len(matrix.SCENARIOS) - 15)
        self.assertEqual(len(bench.expand_scenarios(["S5-embench"])), 19)
        self.assertEqual(bench.scenario_width(["S1-coremark"]), 14)
        self.assertEqual(bench.scenario_width(matrix.GROUPS["S5-embench"]), len("S5-sglib-combined") + 1)

    def test_gate_kernels_are_kernels_with_workloads(self):
        """The speed check's S5 subset (gen_perf.py) are S5 kernels, each with an endless image and a runner workload."""
        # whole paths, so that a search for a file finds this test, which reads it
        firmware = ROOT / "legacy/crates/sim-board-stm32u585/tests/firmware"
        kernels = ast.literal_eval(re.search(r"^S5_GATE_KERNELS = (\[.*\])$", (firmware / "gen_perf.py").read_text(),
                                             re.M).group(1))
        runner = (ROOT / "legacy/crates/sim-board-stm32u585/examples/machine_perf_runner.rs").read_text()
        self.assertGreaterEqual(len(kernels), 3)
        for k in kernels:
            self.assertIn(k, matrix.EMBENCH_KERNELS)
            self.assertTrue((firmware / f"s5-{k}-endless.elf").is_file(), k)
            self.assertIn(f'name: "s5_{k.replace("-", "_")}"', runner)
            self.assertIn(f"s5-{k}-endless.elf", runner)
        names = re.findall(r'name: "(s5_\w+?)(?:_steady)?",', runner)  # a `_steady` row (A-perf-steady-rows) reuses the image
        self.assertEqual(sorted(set(names)), sorted(f's5_{k.replace("-", "_")}' for k in kernels),
                         "no workload without a generated image")

    def test_embench_sources_exist(self):
        """Every kernel of the matrix is a directory of the pinned suite; the port and its pin are in the repo."""
        src = tomllib.loads((ROOT / "sources/manifest.toml").read_text())["source"]
        pin = next(s for s in src if s["id"] == "embench-iot-git")
        self.assertEqual(pin["revision"].split()[0], "0466a18e4f6b47e19598d7c6ba72916d54b68f65")
        self.assertIn("GPL-3.0", pin["terms"])
        self.assertTrue((ROOT / "legacy/bench/firmware/embench-port/port.c").is_file())

    def test_every_runnable_cell_has_firmware(self):
        cells = set(matrix.firmware_cells())
        for sim, target in matrix.SIMULATORS.items():
            for sc in matrix.SCENARIOS:
                if not matrix.na_reason(sim, sc):
                    self.assertIn((target, sc), cells)
        self.assertEqual({sc for t, sc in cells if t == "u585"}, set(matrix.SCENARIOS))

    def test_caps_match_platform_headers(self):
        for target, caps in matrix.TARGET_CAPS.items():
            text = (ROOT / "legacy/bench/firmware/targets" / target / "plat.h").read_text()
            flags = dict(re.findall(r"#define PLAT_HAS_(\w+) (\d)", text))
            have = {k.lower() for k, v in flags.items() if v == "1"}
            self.assertEqual(have, caps, target)


def full_result(**over):
    """A saved full result, reduced to what reuse looks at."""
    st = {"median": 2e9, "mad": 0, "cv": 0.01, "n": 3, "unreliable": False}
    r = {"schema": 3, "harness_version": bench.HARNESS_VERSION, "mode": "full", "created": "2026-10-25T18:12:06+00:00",
         "method": {"primary": "cycles"}, "firmware": {"cache_key": "fw1"},
         "host": {"cpu_model": "cpu", "kernel": "7.0", "logical_cpus": 16, "pinned_cpus": [6, 7], "governor": "perf",
                  "boost": "0", "amd_pstate": "active", "memory_limit_bytes": 8 << 30, "loadavg_start": "1 2 3",
                  "versions": {"qemu": "QEMU 11.1.2", "renode": "Renode 1.17.0", "unicorn_engine_crate": "2.1.5"}},
         "simulators": ["qemu", "renode", "ours"], "scenarios": ["S1-coremark"],
         "cells": {"S1-coremark": {"qemu": {"primary": st}, "renode": {"primary": dict(st, median=4e9)},
                                   "ours": {"primary": dict(st, median=1e9)}}}}
    r.update(over)
    return r


class OursOnly(unittest.TestCase):
    SIMS = ["qemu", "renode"]

    def refusal(self, **changes):
        base, now = full_result(), full_result()
        for path, value in changes.items():
            d = now
            *keys, last = path.split("__")
            for k in keys:
                d = d[k]
            d[last] = value
        return bench.reuse_refusal("run1", base, now, ["S1-coremark"], self.SIMS)

    def test_reused_when_all_four_keys_match(self):
        self.assertIsNone(self.refusal())
        # outside the keys: load at start, and the version of a tool whose cells are not reused
        self.assertIsNone(self.refusal(host__loadavg_start="9 9 9", host__versions__unicorn_engine_crate="3.0"))

    def test_refused_per_mismatching_key_naming_the_field(self):
        cases = [("host__versions__qemu", "QEMU 11.2.0", "competitor_version differs in qemu"),
                 ("host__versions__renode", "Renode 1.18", "competitor_version differs in renode"),
                 ("firmware__cache_key", "fw2", "firmware_hash differs"),
                 ("harness_version", bench.HARNESS_VERSION + 1, "harness_version differs"),
                 ("method__primary", "cpu_time", "harness_version differs"),
                 ("host__kernel", "7.1", "host_fingerprint differs in kernel"),
                 ("host__pinned_cpus", [4, 5], "host_fingerprint differs in pinned_cpus"),
                 ("host__cpu_model", "other", "host_fingerprint differs in cpu_model")]
        for path, value, text in cases:
            got = self.refusal(**{path: value})
            self.assertIn(text, got or "", path)
            self.assertIn("run1", got)

    def test_old_result_without_harness_version_is_refused(self):
        old = full_result()
        del old["harness_version"]
        self.assertIn("harness_version differs", bench.reuse_refusal("old", old, full_result(), ["S1-coremark"], self.SIMS))

    def test_refused_for_missing_cells_and_ours_only_baselines(self):
        got = bench.reuse_refusal("run1", full_result(), full_result(), ["S2-const"], self.SIMS)
        self.assertIn("qemu/S2-const", got)
        self.assertIn("ours-only", bench.reuse_refusal("r", full_result(mode="ours-only"), full_result(),
                                                       ["S1-coremark"], self.SIMS))

    def test_find_baseline_takes_the_newest_full_result_covering_the_cells(self):
        with tempfile.TemporaryDirectory() as d:
            d = pathlib.Path(d)
            (d / "a.json").write_text(json.dumps(full_result(created="a")))
            (d / "b.json").write_text(json.dumps(full_result(mode="ours-only")))
            (d / "c.json").write_text(json.dumps(full_result(simulators=["qemu", "ours"])))
            (d / "c.txt").write_text("not json")
            self.assertEqual(bench.find_baseline(d, ["S1-coremark"], ["qemu", "renode"])[0], "a")
            self.assertEqual(bench.find_baseline(d, ["S1-coremark"], ["qemu"])[0], "c")
            self.assertIsNone(bench.find_baseline(d, ["S2-const"], ["qemu"]))

    def test_reused_cells_are_marked_and_the_summary_names_their_run(self):
        base = full_result()
        reused = bench.reused_cells(base, ["S1-coremark"], self.SIMS)
        self.assertTrue(all(c["reused"] for c in reused["S1-coremark"].values()))
        self.assertNotIn("reused", base["cells"]["S1-coremark"]["qemu"], "the baseline is not modified")
        result = full_result(mode="ours-only", competitors_from={"run": "20261025T181206Z-a66889952490",
                                                                 "date": "2026-10-25"})
        result["cells"]["S1-coremark"].update(reused["S1-coremark"])
        self.assertEqual(bench.summary(result).splitlines()[0],
                         "NOT PUBLISHABLE (ours-only run): competitors from run 20261025T181206Z-a66889952490, "
                         "2026-10-25 (not a same-session ratio)")
        self.assertNotIn("NOT PUBLISHABLE", bench.summary(full_result()), "a full run carries no mark")

    def run_main(self, results, *args, now_host=None):
        """main() on a fake machine (firmware, host, runs replaced); `results` is the results directory."""
        fw = {"cache_key": "fw1", "gcc": "g", "cflags": [], "coremark": {}, "embench": {},
              "cells": [{"target": t, "scenario": "S1-coremark", "elf": "e", "sha256": "x"}
                        for t in ("u585", "qemu-an505", "renode-l552")]}
        patches = {"RESULTS": results, "build": lambda: (pathlib.Path("/fw"), fw), "topology": lambda: {6: "6", 7: "7"},
                   "perf_available": lambda: (True, ""), "host_info": lambda cpus, mem: now_host or full_result()["host"],
                   "git_commit": lambda: ("c" * 40, False), "run_matrix": lambda runnable, *rest: {}}
        saved = {k: getattr(bench, k) for k in patches}
        try:
            for k, v in patches.items():
                setattr(bench, k, v)
            return bench.main(["--scenarios", "S1-coremark", "--sims", "qemu,renode", *args])
        finally:
            for k, v in saved.items():
                setattr(bench, k, v)

    def test_ours_only_result_is_never_publishable(self):
        with tempfile.TemporaryDirectory() as d:
            res = pathlib.Path(d)
            (res / "base.json").write_text(json.dumps(full_result()))
            self.assertEqual(self.run_main(res, "--ours-only"), 0)
            (path,) = res.glob("*-ours-only.json")
            out = json.loads(path.read_text())
            self.assertEqual((out["mode"], out["publishable"]), ("ours-only", False))
            self.assertEqual(out["competitors_from"], {"run": "base", "date": "2026-10-25"})
            self.assertTrue(out["cells"]["S1-coremark"]["qemu"]["reused"])
            self.assertFalse(out["cells"]["S1-coremark"]["ours"].get("reused"))
            self.assertTrue(path.with_suffix(".txt").read_text().startswith("NOT PUBLISHABLE"))
            self.assertEqual(json.loads((res / "base.json").read_text()), full_result(), "the baseline is not touched")

    def test_full_run_is_marked_publishable(self):
        with tempfile.TemporaryDirectory() as d:
            self.run_main(pathlib.Path(d))
            (path,) = pathlib.Path(d).glob("*.json")
            out = json.loads(path.read_text())
            self.assertEqual((out["mode"], out["publishable"], out["harness_version"]), ("full", True, bench.HARNESS_VERSION))

    def test_ours_only_refuses_before_running_and_names_the_field(self):
        with tempfile.TemporaryDirectory() as d:
            res = pathlib.Path(d)
            (res / "base.json").write_text(json.dumps(full_result()))
            host = full_result()["host"]
            host["kernel"] = "7.9"
            with self.assertRaisesRegex(SystemExit, "ours-only refused.*host_fingerprint differs in kernel"):
                self.run_main(res, "--ours-only", now_host=host)
            self.assertEqual([p.name for p in res.glob("*")], ["base.json"], "nothing written")
            with self.assertRaisesRegex(SystemExit, "ours-only refused: no full result"):
                self.run_main(res / "empty", "--ours-only")




class MetricFallbacks(unittest.TestCase):
    def test_lost_samples_fail_the_run(self):
        with self.assertRaisesRegex(RuntimeError, "lost samples"):
            bench.perf_metrics("ours", "  u585-bench  7/7  1000000 cycles:u:\nLOST 3 events\n")

    def test_perf_metrics_split_soc_and_all_threads(self):
        script = ("  u585-bench  7/7  3000000 cycles:u:\n  u585-bench  7/7  1000000 instructions:u:\n"
                  "  jit-compile  7/9  2000000 cycles:u:\n")
        m = bench.perf_metrics("ours", script)
        self.assertEqual((m["cycles"], m["cycles_all"], m["instructions"]), (3_000_000, 5_000_000, 1_000_000))
        self.assertEqual(m["threads"], {"7/7 u585-bench": 3_000_000, "7/9 jit-compile": 2_000_000})

    def test_schedstat_fallback_counts_only_soc_threads(self):
        polled = {(7, 7): {"comms": ["u585-bench"], "ns": 1_500_000_000},
                  (7, 9): {"comms": ["jit-compile"], "ns": 9_000_000_000}}
        self.assertEqual(bench.schedstat_metrics("ours", polled), {"soc_cpu_s": 1.5})

    def test_schedstat_poll_reads_the_threads_of_a_live_process(self):
        poll = bench.Schedstat(os.getpid())
        poll.start()
        end = time.monotonic() + 0.1
        while time.monotonic() < end:
            pass  # on CPU, so schedstat has something to report
        poll.stop.set()
        poll.join()
        self.assertIn((os.getpid(), os.getpid()), poll.threads)
        self.assertGreater(poll.threads[(os.getpid(), os.getpid())]["ns"], 0)

    def test_cell_statistics_use_rusage_cpu_time_without_perf(self):
        runs = [{"soc_cpu_s": 1.0, "cpu_s": 2.0, "cycles": None, "cycles_all": None, "wall_s": 3.0,
                 "instructions": None, "peak_rss_kb": 10},
                {"soc_cpu_s": 3.0, "cpu_s": 4.0, "cycles": None, "cycles_all": None, "wall_s": 5.0,
                 "instructions": None, "peak_rss_kb": 10}]
        cell = {"runs": runs}
        bench.finish_cell(cell, {"ours": cell}, use_perf=False)
        self.assertEqual((cell["primary"]["median"], cell["secondary"]["median"]), (2.0, 3.0))
        self.assertIsNone(cell["instructions"])
        with_perf = {"runs": [dict(runs[0], cycles=5, cycles_all=7, instructions=9)]}
        bench.finish_cell(with_perf, {"ours": with_perf}, use_perf=True)
        self.assertEqual((with_perf["primary"]["median"], with_perf["secondary"]["median"]), (5, 7))
        failed = {"runs": runs, "failed": "x"}
        bench.finish_cell(failed, {}, use_perf=True)
        self.assertNotIn("primary", failed)


class MeasurePaths(unittest.TestCase):
    """measure() end to end with the process, perf and schedstat inputs mocked."""

    def run_measure(self, use_perf, script="", polled=None):
        from unittest import mock
        ru = mock.Mock(ru_utime=1.0, ru_stime=0.5, ru_maxrss=10)
        poll = mock.Mock(threads=polled or {})
        self.peak = mock.Mock(peak_kb=4242)
        psi = {"avg10": 0.0}
        with tempfile.TemporaryDirectory() as d, \
                mock.patch.object(bench.subprocess, "Popen", return_value=mock.Mock(pid=1)), \
                mock.patch.object(bench.os, "wait4", return_value=(1, 0, ru)), \
                mock.patch.object(bench, "Schedstat", return_value=poll), \
                mock.patch.object(bench, "PeakRss", return_value=self.peak) as peak_rss, \
                mock.patch.object(bench, "psi_host", return_value=psi), \
                mock.patch.object(bench, "psi_own", return_value=psi), \
                mock.patch.object(bench, "foreign_stall", return_value=0.0), \
                mock.patch.object(bench.subprocess, "run", return_value=mock.Mock(stdout=script)):
            result = bench.measure("ours", ["x"], [0], use_perf, 5, pathlib.Path(d), None)
        peak_rss.assert_called_once_with(1, wrapper=use_perf)
        return result

    def test_the_run_carries_the_peak_memory_of_the_sampler_not_of_rusage(self):
        r = self.run_measure(False)
        self.assertEqual(r["peak_rss_kb"], 4242)
        self.peak.start.assert_called_once()
        self.peak.stop.set.assert_called_once()
        self.peak.join.assert_called_once()

    def test_under_perf_the_sampler_skips_the_wrapper(self):
        self.run_measure(True, script="  u585-bench  7/7  1000000 cycles:u:\n")

    def test_lost_samples_abort_the_measurement(self):
        with self.assertRaisesRegex(RuntimeError, "lost samples"):
            self.run_measure(True, script="  u585-bench  7/7  1000000 cycles:u:\nLOST 3 events\n")

    def test_without_perf_soc_time_comes_from_schedstat_and_all_from_rusage(self):
        r = self.run_measure(False, polled={(7, 7): {"comms": ["u585-bench"], "ns": 2_000_000_000}})
        self.assertEqual((r["soc_cpu_s"], r["cpu_s"], r["cycles"]), (2.0, 1.5, None))

    def test_without_perf_and_without_schedstat_the_soc_figure_is_missing(self):
        r = self.run_measure(False)
        self.assertEqual((r["soc_cpu_s"], r["cpu_s"]), (None, 1.5))


class Build(unittest.TestCase):
    def test_generated_s4_image(self):
        with tempfile.TemporaryDirectory() as d:
            a, b = pathlib.Path(d) / "a.c", pathlib.Path(d) / "b.c"
            build.gen_s4(a, 5)
            build.gen_s4(b, 5)
            self.assertEqual(a.read_text(), b.read_text())
            self.assertEqual(a.read_text().count("__attribute__((noinline)) static uint32_t f"), 5)
            self.assertIn("uint32_t s4_run(uint32_t seed)", a.read_text())

    def test_cache_key_and_pin(self):
        url, commit = build.coremark_pin()
        self.assertEqual(url, "https://github.com/eembc/coremark")
        self.assertRegex(commit, r"^[0-9a-f]{40}$")
        e_url, e_commit = build.embench_pin()
        self.assertEqual(e_url, "https://github.com/embench/embench-iot")
        self.assertRegex(e_commit, r"^[0-9a-f]{40}$")
        self.assertNotEqual(build.cache_key("img:a", commit, e_commit), build.cache_key("img:b", commit, e_commit))
        self.assertNotEqual(build.cache_key("img:a", commit, e_commit), build.cache_key("img:a", commit, "0" * 40),
                            "the Embench commit is part of the firmware key")


class FetchGit(unittest.TestCase):
    """The source of a commit is fetched aside and moved in; a gate never deletes what another reads."""

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.cache = pathlib.Path(tmp.name)
        patcher = mock.patch.object(build, "CACHE", self.cache)
        patcher.start()
        self.addCleanup(patcher.stop)
        self.upstream = self.cache / "upstream"
        self.upstream.mkdir()
        self.git("init", "-q", "-b", "main")
        self.git("config", "uploadpack.allowAnySHA1InWant", "true")
        (self.upstream / "a.txt").write_text("source\n")
        self.git("add", "-A")
        self.git("commit", "-q", "-m", "start")
        self.commit = self.git("rev-parse", "HEAD")

    def git(self, *args):
        return subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@x", "-c", "commit.gpgsign=false", *args], cwd=self.upstream,
                              stdin=subprocess.DEVNULL, check=True, capture_output=True, text=True, timeout=60).stdout.strip()

    def test_an_entry_that_is_there_stays(self):
        dest = build.fetch_git("s", str(self.upstream), self.commit)
        self.assertEqual((dest / "a.txt").read_text(), "source\n")
        (dest / "in-use-by-another-gate").write_text("")
        (dest / ".git/HEAD").write_text("broken\n")  # the old check would read this as a leftover and delete it
        self.assertEqual(build.fetch_git("s", str(self.upstream), self.commit), dest)
        self.assertTrue((dest / "in-use-by-another-gate").exists())

    def test_what_an_older_tree_filled_in_place_is_neither_used_nor_deleted(self):
        older = self.cache / "src" / f"s-{self.commit}"
        older.mkdir(parents=True)
        (older / "partial").write_text("")
        dest = build.fetch_git("s", str(self.upstream), self.commit)
        self.assertNotEqual(dest, older)
        self.assertTrue((dest / "a.txt").exists())
        self.assertTrue((older / "partial").exists())

    def test_a_failed_fetch_leaves_nothing(self):
        with self.assertRaises(RuntimeError):
            build.fetch_git("s", str(self.cache / "nowhere"), "0" * 40)
        self.assertEqual(list((self.cache / "src-aside").iterdir()), [])

    def test_a_hung_command_fails(self):
        with mock.patch.object(build, "COMMAND_TIMEOUT", 0.2), self.assertRaises(subprocess.TimeoutExpired):
            build.run(["sleep", "30"])

    def test_a_failed_firmware_build_removes_its_stage(self):
        with mock.patch.object(build, "fetch_git", return_value=self.cache), mock.patch.object(sys, "argv", ["build.py"]), \
                mock.patch.object(build.matrix, "firmware_cells", return_value=[("t", "s")]), \
                mock.patch.object(build, "build_cell", side_effect=RuntimeError("gcc failed")), \
                mock.patch.dict(os.environ, {"SIM_ENV_IMAGE": "i"}), self.assertRaisesRegex(RuntimeError, "gcc failed"):
            build.main()
        self.assertEqual(list((self.cache / "bench").iterdir()), [])


class OursConfig(unittest.TestCase):
    """`--ours-config NAME=ARGS`: a cell ours[NAME] of the same binary, interleaved with ours (tools/bench/README.md
    "Runs that are not published")."""

    def test_parse_splits_leading_variables_from_runner_arguments(self):
        c = bench.parse_ours_configs(["arena=SIM_A=1 SIM_B='x y' --guest-arena on", "jit=--tier jit"])
        self.assertEqual(list(c), ["ours[arena]", "ours[jit]"], "order kept")
        self.assertEqual(c["ours[arena]"], {"env": {"SIM_A": "1", "SIM_B": "x y"}, "args": ["--guest-arena", "on"]})
        self.assertEqual(c["ours[jit]"], {"env": {}, "args": ["--tier", "jit"]})
        self.assertEqual(bench.parse_ours_configs(["b=--x A=1"])["ours[b]"], {"env": {}, "args": ["--x", "A=1"]},
                         "only leading words are variables")
        self.assertEqual(bench.parse_ours_configs([]), {})

    def test_parse_refuses_malformed_repeated_and_empty(self):
        for bad, msg in (("noequals", "NAME=ARGS"), ("a b=--x", "NAME=ARGS"), ("=--x", "NAME=ARGS"),
                         ("a=", "no arguments"), ("a=  ", "no arguments")):
            with self.assertRaisesRegex(ValueError, msg, msg=bad):
                bench.parse_ours_configs([bad])
        with self.assertRaisesRegex(ValueError, "given twice"):
            bench.parse_ours_configs(["a=--x", "a=--y"])

    def test_cell_names(self):
        self.assertEqual(bench.config_cell("arena"), "ours[arena]")
        self.assertEqual([bench.sim_of(s) for s in ("ours[arena]", "ours", "qemu")], ["ours", "ours", "qemu"])
        self.assertFalse(bench.is_config("ours"))

    def test_command_adds_variables_through_env_and_arguments_before_the_elf(self):
        work = pathlib.Path("/w")
        cfg = bench.parse_ours_configs(["a=SIM_A=1 --x"])["ours[a]"]
        self.assertEqual(bench.sim_command("ours", "S1-coremark", "/f.elf", work, config=cfg)[0],
                         ["env", "SIM_A=1", str(bench.OURS_CPU_ONLY_BIN), "--hclk=160MHz", "--x", "/f.elf"])
        self.assertEqual(bench.sim_command("ours", "S2-const", "/f.elf", work, stats=True, config=cfg)[0],
                         ["env", "SIM_A=1", str(bench.OURS_BENCH_BIN), "--x", "--stats", "/f.elf"])
        args_only = bench.parse_ours_configs(["b=--y"])["ours[b]"]
        self.assertEqual(bench.sim_command("ours", "S5-crc32", "/f.elf", work, config=args_only)[0],
                         [str(bench.OURS_CPU_ONLY_BIN), "--hclk=160MHz", "--y", "/f.elf"], "no env without variables")
        with self.assertRaisesRegex(ValueError, "run ours"):
            bench.sim_command("qemu", "S1-coremark", "/f.elf", work, config=cfg)

    def test_median_interval_is_the_binomial_order_statistic_interval(self):
        xs = list(range(20, 0, -1))
        self.assertEqual(bench.median_interval(xs), (6, 15), "n=20: x(6), x(15)")
        self.assertEqual(bench.median_interval(list(range(1, 7))), (1, 6), "n=6: the extremes (coverage 0.969)")
        self.assertIsNone(bench.median_interval(list(range(1, 6))), "n=5: no 95 % interval exists")
        self.assertIsNone(bench.median_interval([]))

    def test_paired_ratio_pairs_by_round(self):
        ours = [{"rep": r, "cycles": 100} for r in range(6)]
        cfg = [{"rep": r, "cycles": 90 + r} for r in range(6)] + [{"rep": 9, "cycles": 1}]  # rep 9: no partner
        r = bench.paired_ratio(cfg, ours, "cycles")
        self.assertEqual((r["n"], r["interval"]), (6, (0.90, 0.95)))
        self.assertAlmostEqual(r["median"], 0.925)
        self.assertIsNone(bench.paired_ratio(cfg, [], "cycles"))
        self.assertIsNone(bench.paired_ratio(cfg, [{"rep": 0, "cycles": 0}], "cycles"), "no division by zero")

    def test_perf_metrics_count_the_soc_threads_instructions(self):
        script = ("  u585-bench  7/7  3000000 cycles:u:\n  u585-bench  7/7  1000000 instructions:u:\n"
                  "  jit-compile  7/9  4000000 instructions:u:\n")
        m = bench.perf_metrics("ours", script)
        self.assertEqual((m["soc_instructions"], m["instructions"]), (1_000_000, 5_000_000))

    def test_rounds_interleave_the_config_cell_next_to_ours_in_alternating_order(self):
        calls = []

        def run_cell(sc, s, stats=False):
            calls.append((s, stats))
            acc = bench.s2_acc(matrix.S2_ITERS, bench.S2_UART_STATUS["u585"])
            return {"output": f"BENCH scenario=S2-const target=x acc=0x{acc:08x}\nBENCH-END ok\n" + ("SIM-STATS sim_ps=5\n" if stats else ""), "returncode": 0,
                    "wall_s": 1.0, "foreign_stall": 0.0}

        runnable = [("S2-const", "ours"), ("S2-const", "ours[a]")]
        cells = {"S2-const": {s: {"runs": [], "discarded": 0} for _, s in runnable}}
        a = type("Args", (), {"reps": 3, "retries": 0, "psi_max": 10, "stall_max": 0.05})
        bench.run_matrix(runnable, run_cell, cells, {}, a, wait_quiet=lambda psi_max: 0.0)
        self.assertEqual(calls, [("ours", True), ("ours[a]", True)]
                         + [("ours", False), ("ours[a]", False), ("ours[a]", False), ("ours", False),
                            ("ours", False), ("ours[a]", False)])
        self.assertEqual(cells["S2-const"]["ours[a]"]["sim_stats"], {"sim_ps": 5}, "validated like ours")

    def test_round_order_alternates_the_ours_cells_and_keeps_the_others_in_place(self):
        todo = [("S1", "qemu"), ("S1", "ours"), ("S1", "ours[a]"), ("S1", "ours[b]"), ("S5", "ours"), ("S5", "ours[a]")]
        self.assertEqual(bench.round_order(todo, 0), todo)
        self.assertEqual(bench.round_order(todo, 2), todo)
        self.assertEqual(bench.round_order(todo, 1), [("S1", "qemu"), ("S1", "ours[b]"), ("S1", "ours[a]"), ("S1", "ours"),
                                                      ("S5", "ours[a]"), ("S5", "ours")])
        self.assertEqual(bench.round_order([("S1", "qemu"), ("S1", "ours")], 1), [("S1", "qemu"), ("S1", "ours")])

    def run_main(self, results, *args):
        """main() on a fake machine whose rounds give ours 100 cycles and the config cells 90 + rep."""
        fw = {"cache_key": "fw1", "gcc": "g", "cflags": [], "coremark": {}, "embench": {},
              "cells": [{"target": t, "scenario": sc, "elf": "e", "sha256": "x"}
                        for t in ("u585", "qemu-an505") for sc in ("S1-coremark", "S5-crc32")]}
        seen = {}

        def run_matrix(runnable, run_cell, cells, elf, a):
            seen["runnable"] = list(runnable)
            for rep in range(a.reps):
                for sc, s in runnable:
                    n = 100 if s == "ours" else 90 + rep
                    cells[sc][s]["runs"].append({"rep": rep, "cycles": n, "cycles_all": n, "soc_instructions": 50,
                                                 "wall_s": 1.0, "cpu_s": 1.0})
            return {}

        patches = {"RESULTS": results, "build": lambda: (pathlib.Path("/fw"), fw), "topology": lambda: {6: "6", 7: "7"},
                   "perf_available": lambda: (True, ""), "host_info": lambda cpus, mem: full_result()["host"],
                   "git_commit": lambda: ("c" * 40, False), "run_matrix": run_matrix}
        saved = {k: getattr(bench, k) for k in patches}
        try:
            for k, v in patches.items():
                setattr(bench, k, v)
            return bench.main(["--scenarios", "S1-coremark,S5-crc32", "--sims", "qemu", "--reps", "6", *args]), seen
        finally:
            for k, v in saved.items():
                setattr(bench, k, v)

    def test_main_runs_config_cells_after_ours_and_reports_the_paired_ratio(self):
        with tempfile.TemporaryDirectory() as d:
            res = pathlib.Path(d)
            rc, seen = self.run_main(res, "--ours-config", "a=SIM_A=1")
            self.assertEqual(rc, 0)
            self.assertEqual(seen["runnable"], [("S1-coremark", "qemu"), ("S1-coremark", "ours"),
                                                ("S1-coremark", "ours[a]"), ("S5-crc32", "qemu"),
                                                ("S5-crc32", "ours"), ("S5-crc32", "ours[a]")])
            (path,) = res.glob("*.json")
            out = json.loads(path.read_text())
            self.assertEqual(out["simulators"], ["qemu", "ours", "ours[a]"])
            self.assertFalse(out["publishable"], "an A/B run is never a release figure")
            self.assertEqual(out["ours_configs"], {"ours[a]": {"env": {"SIM_A": "1"}, "args": []}})
            cell = out["cells"]["S5-crc32"]["ours[a]"]
            self.assertEqual(cell["target"], "u585")
            self.assertAlmostEqual(cell["vs_ours"]["primary"]["median"], 0.925)
            self.assertEqual(cell["vs_ours"]["primary"]["interval"], [0.90, 0.95])
            self.assertEqual(cell["vs_ours"]["soc_instructions"]["median"], 1.0)
            text = path.with_suffix(".txt").read_text()
            self.assertIn("NOT PUBLISHABLE (configuration cells ours[a])", text)
            self.assertIn("ours[a]         cycles 0.9250 [0.9000, 0.9500] n=6", text)
            self.assertNotIn("ours[a] 0.", text, "config cells are not competitors in the ours / competitor lines")

    def test_main_without_configs_is_unchanged_and_refuses_a_bad_spec(self):
        with tempfile.TemporaryDirectory() as d:
            rc, seen = self.run_main(pathlib.Path(d))
            self.assertEqual([s for _, s in seen["runnable"]], ["qemu", "ours"] * 2)
            (path,) = pathlib.Path(d).glob("*.json")
            out = json.loads(path.read_text())
            self.assertTrue(out["publishable"])
            self.assertNotIn("vs_ours", out["cells"]["S5-crc32"]["ours"])
            with self.assertRaisesRegex(SystemExit, "NAME=ARGS"):
                self.run_main(pathlib.Path(d), "--ours-config", "bad")

    def test_summary_without_interval_says_so(self):
        result = {"method": {"primary": "cycles"}, "simulators": ["ours", "ours[a]"], "scenarios": ["S5-crc32"],
                  "cells": {"S5-crc32": {"ours": {}, "ours[a]": {"vs_ours": {
                      "primary": {"median": 0.9, "interval": None, "n": 3}, "soc_instructions": None}}}}}
        text = bench.summary(result)
        self.assertIn("cycles 0.9000 n=3 (no interval)  instructions -", text)


if __name__ == "__main__":
    unittest.main()
