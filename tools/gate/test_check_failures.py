"""Unit tests of the speed, firmware, and generated-files checks beyond their oracle tests (test_speed_firmware.py,
test_generated.py): the failures the oracle tests leave out, on the same fixture repositories and stand-ins."""
import contextlib, os, pathlib, signal, subprocess, time
from unittest import mock

import test_generated as tg
import test_speed_firmware as tsf


def fake_runner(path, workloads, code=0):
    """A stand-in runner at PATH: `--list` names WORKLOADS, a run exits with CODE."""
    lines = "".join(f"{w}\\t1\\n" for w in workloads)
    path.write_text(f'#!/bin/sh\n[ "$1" = --list ] && printf "{lines}" && exit 0\nexit {code}\n')
    path.chmod(0o755)
    return path



def kill_group(pgid):
    """Kill the process group PGID, a generator's that a test started; gone already is no error."""
    with contextlib.suppress(ProcessLookupError):
        os.killpg(pgid, signal.SIGKILL)


class SpeedFailureTest(tsf.SpeedCase):
    def test_a_baseline_runner_no_workspace_names_fails_as_stale(self):
        self.write_baseline({**tsf.FIGURES, "gone-bench": {"gone/w": 1.0}})
        ok, detail = self.run_check("speed", "task", ["crates/sp-app/src/lib.rs"])
        self.assertFalse(ok)
        self.assertEqual(detail, "stale baseline runner: gone-bench (./x perf-baseline drops it)")
        self.assertEqual(self.calls("cargo"), [])

    def test_no_baseline_file_fails_naming_the_command_that_writes_it(self):
        ok, detail = self.run_check("speed", "task", ["crates/sp-app/src/lib.rs"])
        self.assertFalse(ok)
        self.assertEqual(detail, "tools/gate/perf-baseline.json missing (./x perf-baseline)")
        self.assertEqual(self.calls("cargo"), [])

    def test_a_runner_that_does_not_build_fails_the_targets_naming_it(self):
        self.configure(broken=["fw-a"])
        (self.root / "specs/milestone.md").write_text("Targets:\n\nTargets: `specs/targets.json`\n")
        (self.root / "specs/targets.json").write_text('{"figures": {}}')
        ok, detail = self.run_check("speed", "milestone", ["README.md"], ["specs/milestone.md"])
        self.assertFalse(ok)
        self.assertIn("fw_runner", detail)

    def test_cache_misses_fail_on_a_runner_that_does_not_build(self):
        self.configure(broken=["sp-app"])
        ok, detail = self.run_check("cache-misses", "feature", ["crates/sp-app/src/lib.rs"])
        self.assertFalse(ok)
        self.assertIn("app_runner", detail)

    def test_cache_misses_fail_on_a_run_that_fails(self):
        runner = fake_runner(self.tmp / "runner", ["w"], code=3)
        with mock.patch.object(tsf.cgprofile, "build_runners", return_value={"r": runner}):
            ok, detail = self.run_check("cache-misses", "feature", ["crates/sp-app/src/lib.rs"])
        self.assertFalse(ok)
        self.assertTrue(detail.startswith("cachegrind w: exit 3"), detail)

    def test_wall_clock_lists_a_workload_of_one_side_only_and_fails_on_a_failing_run(self):
        base, head = fake_runner(self.tmp / "base", ["a", "old"]), fake_runner(self.tmp / "head", ["a", "new"])
        with mock.patch.object(self.module, "workloads", side_effect=[{"a": base, "old": base}, {"a": head, "new": head}]):
            ok, detail = self.run_check("wall-clock", "milestone", ["README.md"], ["specs/milestone.md"])
        self.assertTrue(ok, detail)
        text = self.log.read_text()
        self.assertIn("old\tonly in the base", text)
        self.assertIn("new\tonly in HEAD", text)
        failing = fake_runner(self.tmp / "failing", ["a"], code=4)
        with mock.patch.object(self.module, "workloads", side_effect=[{"a": base}, {"a": failing}]):
            ok, detail = self.run_check("wall-clock", "milestone", ["README.md"], ["specs/milestone.md"])
        self.assertFalse(ok)
        self.assertTrue(detail.startswith("a: exit 4"), detail)
        listed = [line for line in tsf.git(self.root, "worktree", "list", "--porcelain").splitlines()
                  if line.startswith("worktree ")]
        self.assertEqual(len(listed), 1, listed)

    def worktrees(self):
        return [line for line in tsf.git(self.root, "worktree", "list", "--porcelain").splitlines()
                if line.startswith("worktree ")]

    def test_a_base_that_doesnt_check_out_fails_the_wall_clock_in_one_line_and_leaves_nothing(self):
        made = []
        real = self.module.tempfile.mkdtemp

        def mkdtemp(**kw):
            made.append(pathlib.Path(real(**kw)))
            return str(made[-1])

        self.base = "0" * 40
        with mock.patch.object(self.module.tempfile, "mkdtemp", mkdtemp):
            ok, detail = self.run_check("wall-clock", "milestone", ["README.md"], ["specs/milestone.md"])
        self.assertEqual((ok, detail), (False, "git worktree failed: exit 128"))
        self.assertEqual(self.calls("cargo"), [])
        self.assertFalse(made[0].exists())
        self.assertEqual(len(self.worktrees()), 1)

    def test_a_failing_removal_comes_after_the_runs_own_failure(self):
        with mock.patch.object(self.module, "workloads", side_effect=RuntimeError("runner app_runner does not build")), \
                mock.patch.object(self.module.shutil, "rmtree", side_effect=PermissionError(13, "Permission denied")):
            ok, detail = self.run_check("wall-clock", "milestone", ["README.md"], ["specs/milestone.md"])
        self.assertFalse(ok)
        self.assertEqual(detail, "runner app_runner does not build (+1 more)")
        self.assertIn("is left: Permission denied", self.log.read_text())

    def test_a_failing_prune_fails_the_wall_clock_after_a_good_run(self):
        base = fake_runner(self.tmp / "base", ["a"])
        real = self.module.change.checked_git

        def checked_git(root, *args, **kw):
            if args[:2] == ("worktree", "prune"):
                raise self.module.change.GitError("git worktree failed: exit 128")
            return real(root, *args, **kw)

        with mock.patch.object(self.module, "workloads", side_effect=[{"a": base}, {"a": base}]), \
                mock.patch.object(self.module.change, "checked_git", checked_git):
            ok, detail = self.run_check("wall-clock", "milestone", ["README.md"], ["specs/milestone.md"])
        self.assertEqual((ok, detail), (False, "git worktree failed: exit 128"))
        self.assertIn("a\t", self.log.read_text(), "the A/B lines are still in the log")


class FirmwareFailureTest(tsf.FirmwareCase):
    def case_data(self, old, new):
        manifest = self.root / "Cargo.toml"
        manifest.write_text(manifest.read_text().replace(old, new))

    def test_a_board_that_does_not_build_fails_each_of_its_cases(self):
        self.write_corpora()
        self.configure(broken=["sp-board"])
        ok, detail = self.run_check("firmware", "feature", ["crates/sp-lone/src/lib.rs"])
        self.assertFalse(ok)
        self.assertTrue(detail.startswith("hello: the board binary board of sp-board does not build"), detail)
        self.assertIn("(+1 more)", detail)
        self.assertEqual(self.board_runs(), [])

    def test_a_verify_test_that_is_not_in_the_manifest_fails_naming_it(self):
        self.write_corpora()
        self.case_data('tests = ["sum"]', 'tests = ["gone", "sum"]')
        ok, detail = self.run_check("firmware", "feature", ["crates/sp-lone/src/lib.rs"])
        self.assertFalse(ok)
        self.assertEqual(detail, "gone: not in the corpus manifest of alpha")
        self.assertEqual(self.board_runs(), ["hello.elf", "sum.elf"])

    def test_a_load_case_without_an_elf_fails(self):
        self.write_corpora()
        self.case_data('bin = "load-elf"\n', 'bin = "load-elf"\nsuites = []\n')
        ok, detail = self.run_check("firmware", "feature", ["crates/sp-core/src/lib.rs"])
        self.assertFalse(ok)
        self.assertEqual(detail, "load-all: no ELF to load")
        self.assertEqual(self.loads(), [])

    def test_a_load_run_that_crashes_fails_with_its_error_line(self):
        self.write_corpora()
        real = subprocess.run

        def run(argv, **kwargs):
            if str(argv[0]).endswith("/load-elf"):
                return subprocess.CompletedProcess(argv, 101, "", "note\nerror: the loader crashed\n")
            return real(argv, **kwargs)

        with mock.patch.object(subprocess, "run", run):
            ok, detail = self.run_check("firmware", "feature", ["crates/sp-core/src/lib.rs"])
        self.assertFalse(ok)
        self.assertEqual(detail, "load-all: error: the loader crashed")


class GeneratedRestoreTest(tg.GeneratedCase):
    def generator_group(self, body):
        """A generator that writes its process group's id (its shell is the group leader) to a file outside the tree,
        then runs BODY; a function giving that id once written. The test's cleanup kills that group only."""
        pid_file = self.tmp / "generator.pid"
        self.generator(f'echo $$ > "{pid_file}"\n{body}')

        def group():
            pgid = int(pid_file.read_text())
            self.addCleanup(kill_group, pgid)
            return pgid
        return group

    def assertGroupGone(self, pgid):
        """No member of the process group PGID is left (within 5 s, for the reaping of killed orphans)."""
        deadline = time.monotonic() + 5
        while time.monotonic() < deadline:
            try:
                os.killpg(pgid, 0)
            except ProcessLookupError:
                return
            time.sleep(0.01)
        self.fail(f"a member of the generator's process group {pgid} is still running")

    def test_a_wait_that_ends_otherwise_stops_the_generator_and_its_children_before_the_restore(self):
        group = self.generator_group('echo half > crates/sp-core/src/regs.rs\nsleep 30 &\nwait\n')
        before = self.tree()
        real = subprocess.Popen.wait

        def wait(proc, timeout=None):
            if timeout == self.module.GENERATOR_TIMEOUT:  # the generator's wait: interrupted once it has written
                deadline = time.monotonic() + 10
                while (self.root / "crates/sp-core/src/regs.rs").read_text() != "half\n" and time.monotonic() < deadline:
                    time.sleep(0.01)
                raise KeyboardInterrupt
            return real(proc, timeout=timeout)

        with mock.patch.object(subprocess.Popen, "wait", wait), self.assertRaises(KeyboardInterrupt):
            self.run_check("task", ["specs/regs/a.toml"])
        self.assertEqual(self.tree(), before)
        self.assertGroupGone(group())

    def test_a_signal_during_the_stop_of_the_leader_still_kills_the_group(self):
        group = self.generator_group('echo half > crates/sp-core/src/regs.rs\nsleep 30 &\nwait\n')
        before = self.tree()
        with mock.patch.object(self.module, "GENERATOR_TIMEOUT", 0.5), \
                mock.patch.object(self.module.mutants, "terminate", side_effect=KeyboardInterrupt), \
                self.assertRaises(KeyboardInterrupt):
            self.run_check("task", ["specs/regs/a.toml"])
        self.assertGroupGone(group())
        self.assertEqual(self.tree(), before)

    def test_a_child_the_generator_leaves_behind_is_stopped(self):
        group = self.generator_group("cat specs/regs/*.toml > crates/sp-core/src/regs.rs\nsleep 30 &\nexit 0\n")
        ok, detail = self.run_check("task", ["specs/regs/a.toml"])
        self.assertTrue(ok, detail)
        self.assertGroupGone(group())

    def generator(self, body):
        (self.root / "tools/gen-regs").write_text(f"#!/bin/sh\nset -e\n{body}")

    def test_a_clean_file_outside_the_outputs_is_put_back_as_head_holds_it(self):
        self.generator("cat specs/regs/*.toml > crates/sp-core/src/regs.rs\necho changed > README.md\n")
        before = self.tree()
        ok, detail = self.run_check("task", ["specs/regs/a.toml"])
        self.assertTrue(ok, detail)
        self.assertEqual(self.tree(), before)

    def test_a_clean_file_is_put_back_with_the_exact_bytes_head_holds(self):
        """Through the gate's one git runner in its bytes mode: CR and CRLF line ends and bytes that aren't UTF-8
        stay."""
        (self.root / "data.bin").write_bytes(b"one\r\ntwo\rthree\xff\xfe\n")
        tg.git(self.root, "-c", "core.autocrlf=false", "add", "data.bin")
        tg.git(self.root, "commit", "-q", "-m", "bytes")
        self.generator("cat specs/regs/*.toml > crates/sp-core/src/regs.rs\necho changed > data.bin\n")
        before = self.tree()
        ok, detail = self.run_check("task", ["specs/regs/a.toml"])
        self.assertTrue(ok, detail)
        self.assertEqual(self.tree(), before)
        self.assertEqual((self.root / "data.bin").read_bytes(), b"one\r\ntwo\rthree\xff\xfe\n")

    def test_an_edit_outside_the_outputs_that_the_generator_undoes_is_kept(self):
        self.write("README.md", "an edit\n")
        self.generator("cat specs/regs/*.toml > crates/sp-core/src/regs.rs\ngit show HEAD:README.md > README.md\n")
        before = self.tree()
        self.assertTrue(self.run_check("task", ["specs/regs/a.toml"])[0])
        self.assertEqual(self.tree(), before)

    def test_an_output_that_turns_executable_drifts_and_is_put_back(self):
        self.generator("cat specs/regs/*.toml > crates/sp-core/src/regs.rs\nchmod +x crates/sp-core/src/regs.rs\n")
        ok, detail = self.run_check("task", ["specs/regs/a.toml"])
        self.assertFalse(ok)
        self.assertEqual(detail, "crates/sp-core/src/regs.rs: drifts from its generator regs")
        self.assertFalse((self.root / "crates/sp-core/src/regs.rs").stat().st_mode & 0o111)

    def test_a_generator_named_without_a_slash_runs_from_path(self):
        manifest = self.root / "Cargo.toml"
        manifest.write_text(manifest.read_text().replace('command = ["tools/gen-regs"]', 'command = ["true"]'))
        ok, detail = self.run_check("task", ["specs/regs/a.toml"])
        self.assertTrue(ok, detail)
        self.assertEqual(detail, "1 generator")


if __name__ == "__main__":
    import unittest
    unittest.main()
