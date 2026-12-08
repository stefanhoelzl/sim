"""The verdict of `./x mutants`: a missed mutant is reported as missed and fails the run. Its job count and its test
timeout: a count too high slows every job past the test timeout, and a timeout too short makes a mutant that should be
missed count as a timeout."""
import os, pathlib, sys, unittest

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import mutants  # noqa: E402

OUTCOMES = {"outcomes": [{"scenario": "Baseline", "summary": "Success"},
                         {"scenario": {"Mutant": {}}, "summary": "CaughtMutant"},
                         {"scenario": {"Mutant": {}}, "summary": "MissedMutant"}]}
GIB_KB = 1 << 20  # kB of a GiB, /proc/meminfo's unit


def meminfo(total_gib, available_gib):
    """/proc/meminfo's text of a machine with TOTAL_GIB of RAM, AVAILABLE_GIB of it available."""
    return (f"MemTotal:       {int(total_gib * GIB_KB)} kB\nMemFree:         1024 kB\n"
            f"MemAvailable:   {int(available_gib * GIB_KB)} kB\nBuffers:          512 kB\n")


class VerdictTest(unittest.TestCase):
    def test_a_missed_mutant_is_reported_and_fails(self):
        ok, line = mutants.verdict("g", 2, OUTCOMES, "m.txt")
        self.assertFalse(ok)
        self.assertEqual(line, "g: 1 caught, 1 missed, 0 timeout, 0 unviable; missed: m.txt")

    def test_all_caught_passes(self):
        self.assertTrue(mutants.verdict("g", 0, {"outcomes": OUTCOMES["outcomes"][:2]}, "m.txt")[0])


class JobsTest(unittest.TestCase):
    """jobs(cores, meminfo_text) -> (jobs, test threads of each job, the run's first line)."""

    def test_cores_limit(self):
        # 64 GiB keeping 16: 44 GiB over the host's share, 14 jobs of memory; 4 cores, 2 jobs.
        jobs, threads, line = mutants.jobs(4, meminfo(64, 60))
        self.assertEqual((jobs, threads), (2, 2))
        self.assertEqual(line, "mutants: 2 jobs, 2 test threads each, of 4 cores, 60 GiB available, "
                               "the host keeping 16 GiB")

    def test_memory_limit(self):
        # The note's machine: 16 cores, 31 GiB keeping 7.75; 7 jobs idle, 3 with 17 GiB available.
        self.assertEqual(mutants.jobs(16, meminfo(31, 30))[:2], (7, 2))
        self.assertEqual(mutants.jobs(16, meminfo(31, 17))[:2], (3, 5))

    def test_memory_below_the_hosts_share_runs_one_job(self):
        self.assertEqual(mutants.jobs(16, meminfo(31, 5))[:2], (1, 16))

    def test_no_cpu_count_is_one_core(self):
        self.assertEqual(mutants.jobs(None, meminfo(64, 60))[:2], (1, 1))

    def test_no_memavailable_fails_with_one_line(self):
        text = "".join(line + "\n" for line in meminfo(31, 17).splitlines() if not line.startswith("MemAvailable:"))
        with self.assertRaises(SystemExit) as cm:
            mutants.jobs(16, text)
        msg = cm.exception.code
        self.assertIsInstance(msg, str)  # sys.exit(str): the line on stderr, exit code 1
        self.assertTrue(msg.startswith("mutants: "), msg)
        self.assertNotIn("\n", msg)


class TestTimeoutTest(unittest.TestCase):
    """test_timeout(seconds of one run of the group's test packages) -> cargo-mutants' --timeout: too short, every
    mutant the tests survive counts as a timeout instead of missed."""

    def test_five_times_the_run_rounded_up(self):
        self.assertEqual(mutants.test_timeout(15.1), 76)

    def test_at_least_twenty_seconds(self):
        self.assertEqual(mutants.test_timeout(0.08), 20)




class CopyTest(unittest.TestCase):
    """A workspace below the root is copied at its depth, and its path dependencies outside it resolve to the source
    tree's: hardware/fw's ../../crates (the fw groups' copies found no crates/sim-test-support)."""

    def test_the_fw_workspace_reads_its_paths_outside_it(self):
        fw = mutants.workspace.load(mutants.ROOT, "hardware/fw")
        self.assertEqual(fw.outside, ["crates/sim-test-support", "crates/sim-vectors-format"])
        self.assertEqual(mutants.workspace.load(mutants.ROOT, "").outside, [])

    def test_a_workspace_below_the_root_is_copied_at_its_depth(self):
        tmp = pathlib.Path("/t")
        fw = mutants.workspace.load(mutants.ROOT, "hardware/fw")
        self.assertEqual(mutants.copy_dir(tmp, fw), tmp / "hardware")
        self.assertEqual(mutants.links(fw), ["crates"])
        root = mutants.workspace.load(mutants.ROOT, "")
        self.assertEqual((mutants.copy_dir(tmp, root), mutants.links(root)), (tmp, []))
        # The copy's ../../crates is TMP/crates.
        copy = mutants.copy_dir(tmp, fw) / "cargo-mutants-fw-x.tmp"
        self.assertEqual(os.path.normpath(copy / "../../crates"), "/t/crates")


    def test_each_copy_builds_in_its_own_target(self):
        # A relative target directory, which cargo takes from each copy's own directory, over the root's config,
        # whose target-dir is the source tree's.
        env = mutants.copy_env({"PATH": "/bin"})
        self.assertEqual(env, {"PATH": "/bin", "CARGO_BUILD_TARGET_DIR": "target/native"})
        self.assertFalse(os.path.isabs(env["CARGO_BUILD_TARGET_DIR"]))



class ArgsTest(unittest.TestCase):
    """`--base REF` and any number of `--group NAME`, in any order; without `--group` every group runs; a group no
    workspace has is an error."""

    def test_the_base_and_the_groups(self):
        self.assertEqual(mutants.parse_args(["--base", "abc"]), ("abc", []))
        self.assertEqual(mutants.parse_args(["--group", "a", "--base", "abc", "--group", "b"]), ("abc", ["a", "b"]))

    def test_anything_else_is_the_usage(self):
        for argv in ([], ["--base"], ["--base", "-x"], ["--group", "a"], ["--base", "a", "--base", "b"],
                     ["--base", "a", "--group"], ["--base", "a", "--group", "--base"], ["--base", "a", "x", "y"]):
            self.assertIsNone(mutants.parse_args(argv), argv)

    def test_a_group_no_workspace_has_is_unknown(self):
        wss = [mutants.workspace.load(mutants.ROOT, d) for d in ("", "hardware/fw")]
        self.assertEqual(mutants.unknown_groups(wss, ["vectors-protocol", "vectors-oracle", "sim"]), [])
        self.assertEqual(mutants.unknown_groups(wss, ["sim", "nope"]), ["nope"])

if __name__ == "__main__":
    unittest.main()
