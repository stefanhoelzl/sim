"""The reference's entries and `./x bench` (bench-routine.md), against fake files, keys, and runs: each test guards a
stale entry reused, sim compared with a competitor measured elsewhere, a real-time factor shown for a run that failed a
check, or a key that misses measurement code (tooling-guidelines.md)."""
import ast, types, unittest

from test_bench import Work  # noqa: E402  (test_bench puts tools/bench on the path)
from test_measurement import fake_machine, run_of  # noqa: E402
import bench  # noqa: E402
import core  # noqa: E402
import reference  # noqa: E402


class EntryTest(Work):
    def keys(self, benchmarks=("crc32", "edn"), **changed):
        """This machine's fake entry keys: its core, the adapters, their binaries, and the ELFs, each a file of
        self.dir/files with CHANGED {name: text} written over it."""
        files = self.dir / "files"
        files.mkdir(exist_ok=True)
        for name in ("core.py", "qemu.py", "renode.py", "qemu-bin", "renode-bin", *(f"{b}.elf" for b in benchmarks)):
            (files / name).write_text(changed.get(name, name))
        machine = fake_machine(self.dir / "root")
        core_part = core.core_key(source=(files / "core.py").read_text())
        return {(s, b): reference.entry_key(machine, core_part, "perf 6.8.12", types.SimpleNamespace(
            __file__=files / f"{s}.py"), {"files": {"bin": core.sha256(files / f"{s}-bin")}}, files / f"{b}.elf")
                for b in benchmarks for s in ("qemu", "renode")}

    def test_a_changed_entry_is_never_reused_and_a_new_one_changes_no_other(self):
        """Guards: a stale entry reused after a change of the core, its adapter, its binary, or its ELF."""
        keys = self.keys()
        ref = {"entries": [{"simulator": s, "benchmark": b, "key": k, "runs": []} for (s, b), k in keys.items()]}
        self.assertEqual(reference.stale(ref, keys), [])
        cases = {"core.py": list(keys), "qemu.py": [("qemu", "crc32"), ("qemu", "edn")],
                 "renode-bin": [("renode", "crc32"), ("renode", "edn")],
                 "edn.elf": [("qemu", "edn"), ("renode", "edn")]}
        for name, stale in cases.items():
            with self.subTest(name):
                self.assertEqual(sorted(reference.stale(ref, self.keys(**{name: name + "!"}))), sorted(stale))
        more = self.keys(benchmarks=("crc32", "edn", "st"))
        self.assertEqual(sorted(reference.stale(ref, more)), [("qemu", "st"), ("renode", "st")])

    def test_bench_uses_an_entry_only_where_instructions_match(self):
        """Guards: sim compared with a competitor measured under another key, or its AC-power speed shown on battery."""
        keys = self.keys()
        ref = {"entries": [{"simulator": s, "benchmark": b, "key": k, "runs": []} for (s, b), k in keys.items()]}
        power = {"sys/devices/system/cpu/cpufreq/boost": "0\n", "sys/class/power_supply/ACAD/online": "0\n",
                 "sys/firmware/acpi/platform_profile": "low-power\n"}
        on_battery = {e: {**k, "machine": fake_machine(self.dir / "r2", **power)} for e, k in keys.items()}
        found = bench.matching(ref, on_battery)
        self.assertTrue(all(isinstance(e, dict) for e in found.values()))  # their instructions show
        self.assertIn("ac_online", found["qemu", "crc32"]["untimed"])  # but no AC-power speed beside a battery run
        self.assertFalse(bench.matching(ref, keys)["qemu", "crc32"]["untimed"])
        for name, text in {"CPU": "model name\t: Fake CPU 8\nmicrocode\t: 0xa70410a\n",
                           "microcode": "model name\t: Fake CPU 7\nmicrocode\t: 0xa70410b\n"}.items():
            other = {e: {**k, "machine": fake_machine(self.dir / "r3", **{"proc/cpuinfo": text})}
                     for e, k in keys.items()}
            with self.subTest(name):
                self.assertTrue(all(isinstance(e, str) for e in bench.matching(ref, other).values()))
        changed = bench.matching(ref, self.keys(**{"qemu-bin": "!"}))
        self.assertIsInstance(changed["qemu", "crc32"], str)
        self.assertIsInstance(changed["renode", "crc32"], dict)

    def test_a_run_that_failed_a_check_shows_no_real_time_factor(self):
        """Guards: a real-time factor shown for a run that failed a check, was unchecked, or had no idle clock."""
        seen = []

        def run_one(label, simulator, b, checks):
            seen.append(checks)
            problem = "not quiet: other 410.0 % of a CPU (limit 250.0)" if b == "crc32" else None
            return {**run_of(wall_s=1.05), "quiet": None if b == "st" else {"other": 1.0}, "problem": problem,
                    "stdout": "cycles 1600000000\n"}
        runs = bench.bench_runs(run_one, ["crc32", "edn", "st"], 4.0e9, 250.0, 12.0)
        self.assertEqual(seen[0], {"others_max": 250.0, "idle_clock_hz": 4.0e9, "clock_drop": 12.0})
        self.assertNotIn("rt", runs["crc32"])
        self.assertNotIn("rt", runs["st"])  # the quiet checks didn't judge it
        self.assertAlmostEqual(runs["edn"]["rt_nominal"], 10 / (8e9 / 4.0e9))  # 1.6e9 cycles are 10 s
        self.assertEqual(runs["crc32"]["instructions"], 10 ** 9)  # the counts stand
        rows = {line.split()[0]: line for line in bench.table(runs, {e: "no reference entry" for e in [
            (s, b) for b in runs for s in reference.COMPETITORS]}, "2026-11-26").splitlines()}
        self.assertIn("-      -      -  not quiet: other 410.0 %", rows["crc32"])
        self.assertEqual(rows["edn"].split()[-3:], ["9.52", "n/a", "5.00"])
        self.assertNotIn("rt", bench.bench_runs(run_one, ["edn"], None, 250.0, 12.0)["edn"])

    def test_the_measurement_imports_nothing_but_the_core_and_build(self):
        """Guards: a key that misses code producing the reference's numbers (only core.py and sims/ are hashed)."""
        for module in (core, *reference.COMPETITORS.values()):
            tree = ast.parse(open(module.__file__).read())
            names = {a.name for n in ast.walk(tree) if isinstance(n, ast.Import) for a in n.names}
            names |= {n.module for n in ast.walk(tree) if isinstance(n, ast.ImportFrom)}
            with self.subTest(module.__name__):
                self.assertFalse(names & {"bench", "reference", "importlib", "sims"}, names)


if __name__ == "__main__":
    unittest.main()
