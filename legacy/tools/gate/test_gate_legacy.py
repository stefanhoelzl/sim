"""Tests of the legacy parts of the gate's statements (gate_legacy.py, moved out of tools/gate/test_gate.py): the Embench
and L4 runs of statement 3, the generators of statement 6, the seams check and the model trait's ban of statement 7,
and the legacy docs checks of statement 9. They run on the temporary repositories of test_gate.RepoCase."""
import pathlib, subprocess, sys, unittest
from unittest import mock

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[3] / "tools/gate"))
import gate_legacy  # noqa: E402
import gate  # noqa: E402 (tools/gate/gate.py, on the path through gate_legacy)
import test_gate as generic  # noqa: E402 (the temporary repositories)

git = generic.git


class LegacyCase(generic.RepoCase):
    def setUp(self):
        super().setUp()
        patcher = mock.patch.object(gate_legacy, "ROOT", self.root)
        patcher.start()
        self.addCleanup(patcher.stop)

    def completed(self, code=0, out="", err=""):
        return subprocess.CompletedProcess([], code, out, err)


class FirmwareRunsTest(LegacyCase):
    def test_corpus_dirs_reads_the_keys(self):
        keys = subprocess.CompletedProcess([], 0, "a\t/x\nb\t/y\n", "")
        with mock.patch.object(subprocess, "run", return_value=keys) as run:
            self.assertEqual(gate_legacy.corpus_dirs(), {"a": "/x", "b": "/y"})
        self.assertEqual(run.call_args.args[0][-2:], [gate_legacy.REPO / "corpus/build.py", "--keys"])

    def test_embench_passes_and_fails_by_verify_benchmark(self):
        built = self.completed(out="note\n/cache/bench/k\n")
        with mock.patch.object(subprocess, "run", return_value=built), mock.patch.object(gate, "run", return_value=0), \
                mock.patch.dict(gate_legacy.matrix.GROUPS, {"S5-embench": ["crc"]}):
            with mock.patch.object(gate_legacy.bench, "verify_ours", return_value={}) as verify:
                self.assertEqual(gate_legacy.embench_verify(self.log), (True, "", "1 Embench kernels pass"))
            self.assertEqual(verify.call_args.args[0], "/cache/bench/k")
            with mock.patch.object(gate_legacy.bench, "verify_ours", return_value={"crc": "wrong result"}):
                self.assertEqual(gate_legacy.embench_verify(self.log)[:2], (False, "crc: wrong result"))

    def test_embench_fails_when_its_firmware_or_its_board_does_not_build(self):
        with mock.patch.object(subprocess, "run", return_value=self.completed(1, err="error: fetch failed\n")):
            self.assertEqual(gate_legacy.embench_verify(self.log)[:2], (False, "error: fetch failed"))
        with mock.patch.object(subprocess, "run", return_value=self.completed(out="/k\n")), mock.patch.object(gate, "run", return_value=1):
            self.assertFalse(gate_legacy.embench_verify(self.log)[0])

    def test_l4_runs_every_case(self):
        with mock.patch.object(gate, "run", return_value=0), mock.patch.object(gate_legacy, "corpus_dirs", return_value={"s": "/s"}), \
                mock.patch.object(gate_legacy.l4, "run_cases", return_value=(["c: no end"], ["d: 5 cycles"])) as cases:
            self.assertEqual(gate_legacy.l4_run(self.log), (False, "c: no end", "c: no end\nd: 5 cycles"))
        self.assertIs(cases.call_args.args[2], gate_legacy.l4_legacy.CASES)
        with mock.patch.object(gate, "run", return_value=1):
            self.assertFalse(gate_legacy.l4_run(self.log)[0])

    def test_the_legacy_runs_are_the_embench_kernels_and_the_l4_cases(self):
        with mock.patch.object(gate_legacy, "embench_verify", return_value=(False, "crc: wrong result", "")), \
                mock.patch.object(gate_legacy, "l4_run", return_value=(True, "", "")) as l4_run:
            self.assertEqual(gate_legacy.firmware_runs(self.log), (False, "crc: wrong result"))
        l4_run.assert_called_once_with(self.log)


class GeneratedTest(LegacyCase):
    def regs(self, script):
        (self.root / "gen.rs").write_text("generated\n")
        git(self.root, "add", "-A")
        git(self.root, "commit", "-q", "-m", "generated")
        with mock.patch.object(gate_legacy.regsgen, "regen_script", return_value=(script, ["gen.rs"])):
            return gate_legacy.regs_drift(self.log)

    def test_the_generator_writes_what_is_committed(self):
        self.assertEqual(self.regs("printf 'generated\\n' > gen.rs"), (True, ""))

    def test_a_difference_fails_and_names_the_file(self):
        ok, detail = self.regs("echo other > gen.rs")
        self.assertFalse(ok)
        self.assertEqual(detail, "1 generated files differ (./x regs): M gen.rs")

    def test_a_generator_that_fails_fails(self):
        self.assertEqual(self.regs("echo 'error: no svd'; exit 2"), (False, "error: no svd"))

    def firmware(self, body):
        """firmware_drift with the generator gen/firmware.py, whose body is BODY, on the directories a and b. Its
        arguments are logged to gen/calls."""
        (self.root / "gen").mkdir()
        (self.root / "gen/firmware.py").write_text(
            "import pathlib, sys\nHERE = pathlib.Path(__file__).parent\n"
            "with open(HERE / 'calls', 'a') as f:\n    print(*sys.argv[1:], file=f)\n"
            f"{body}\n")
        with mock.patch.object(gate_legacy, "FIRMWARE_GENERATOR", "gen/firmware.py"), \
                mock.patch.object(gate_legacy, "FIRMWARE_DIRS", ["a", "b"]):
            return gate_legacy.firmware_drift(self.log)

    def test_the_firmware_generator_checks_each_directory(self):
        self.assertEqual(self.firmware("pass"), (True, ""))
        calls = (self.root / "gen/calls").read_text().splitlines()
        self.assertEqual(calls, [f"--check {self.root / 'a'}", f"--check {self.root / 'b'}"])

    def test_a_firmware_difference_fails_with_the_generators_line(self):
        body = ("if sys.argv[2].endswith('b'):\n"
                "    print('firmware.py: b/firmware.rs differs', file=sys.stderr); sys.exit(1)")
        self.assertEqual(self.firmware(body), (False, "firmware.py: b/firmware.rs differs"))

    def test_a_firmware_generator_that_fails_fails(self):
        self.assertEqual(self.firmware("print('error: no assembler'); sys.exit(1)"), (False, "error: no assembler"))

    def test_generated_runs_the_registers_the_firmware_and_the_docs_generators(self):
        with mock.patch.object(gate_legacy, "regs_drift", return_value=(True, "")) as regs, \
                mock.patch.object(gate_legacy, "firmware_drift", return_value=(False, "1 generated files differ")) as fw, \
                mock.patch.object(gate_legacy, "commands", return_value=(True, "")) as docs_gen:
            self.assertEqual(gate_legacy.generated(self.log, []), (False, "1 generated files differ"))
        regs.assert_called_once_with(self.log)
        fw.assert_called_once_with(self.log)
        self.assertIn("tools/docs/gen.py", " ".join(str(a) for a in docs_gen.call_args.args[1]))

    def test_the_stubs_take_their_list_and_write_the_models_and_the_board_file(self):
        regs = self.root / gate_legacy.regsgen.REGS / "regs"
        regs.mkdir(parents=True)
        (regs / "tim.overrides.toml").write_text("")
        script, outs = gate_legacy.regsgen.regen_script(self.root)
        models, board = f"{gate_legacy.regsgen.REGS}/src/u585_stubs.rs", "crates/sim-board-stm32u585/src/stubs_generated.rs"
        self.assertEqual(outs, [f"{gate_legacy.regsgen.REGS}/src/regs/tim.rs", f"{gate_legacy.regsgen.REGS}/src/u585.rs", models,
                                board])
        self.assertIn(f"target/debug/svd2regs --stubs {gate_legacy.regsgen.SVD} {gate_legacy.regsgen.REGS}/regs/stubs.toml "
                      f"{models} {board}", script.splitlines())
        self.assertIn(f"target/debug/svd2regs {gate_legacy.regsgen.SVD} {gate_legacy.regsgen.REGS}/regs/tim.overrides.toml "
                      f"{gate_legacy.regsgen.REGS}/src/regs/tim.rs", script.splitlines())
        self.assertEqual(script.splitlines()[-1], "rustfmt --edition 2024 " + " ".join(outs))


class LintsAndDocsTest(LegacyCase):
    def test_lints_run_the_seams_check_and_the_model_ban(self):
        with mock.patch.object(gate_legacy.invariants_legacy, "check", return_value=(True, "0 findings", "")) as ban, \
                mock.patch.object(gate_legacy.seams, "check", return_value=(False, "1 hidden-seam findings: x", "x")) as check:
            self.assertEqual(gate_legacy.lints(self.log), (False, "1 hidden-seam findings: x"))
        check.assert_called_once_with(self.root)
        ban.assert_called_once_with(self.root)

    def test_doc_checks_build_the_docs_and_run_the_legacy_docs_check(self):
        with mock.patch.object(gate_legacy.docs_legacy, "doc_build_check", return_value=(True, "", "built")), \
                mock.patch.object(gate_legacy.docs_legacy, "docs_check", return_value=(True, "", "")) as check:
            self.assertEqual(gate_legacy.doc_checks(self.log), (True, ""))
        check.assert_called_once_with(str(self.root), gate_legacy.MAIN)


if __name__ == "__main__":
    unittest.main()
