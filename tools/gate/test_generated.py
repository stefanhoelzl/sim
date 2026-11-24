"""Oracle tests of the generated-files check (feature 3, task 6; specs/planned/process-tooling/gate-tiers.md, "The
checks by tier", row "generated files"; the Mechanisms row "generators").

The interface these tests fix, built against by the implementer:

`tools/gate/checks/generated.py`, a registry module (test_frame.py, test_speed_firmware.py): it exports `CHECKS` with
one check object, `generated`, of gate statement 6, whose `covers(tier, change)` returns `change.Skip(reason)` (a
non-empty reason) or a run callable `run(log) -> (ok, detail)`. Its global `ROOT` is the repository root (default: the
repository it lies in); `covers` and `run` read it and the workspace data under it (`workspace.discover(ROOT)`,
`workspace.load(ROOT, dir)`) when they're called, so tests patch it. It reads `change.paths` only.
- A generator is an entry of a workspace's `generators`: `command` (an argv; a first word with a slash is a path
  relative to ROOT), `inputs` and `outputs` (globs relative to ROOT, `**` across directories, as `crates_of` matches
  `inputs`).
- task: the generators of every workspace with a path of `change.paths` that matches one of their `inputs` or
  `outputs`; none: `Skip`. feature and milestone: every generator of every workspace.
- `run` runs each selected generator's `command` with cwd ROOT, in workspace and data order. A generator drifts when
  its outputs differ after its command from what the working tree held before it (the set of files its `outputs`
  match, and their bytes): a file changed, added, or removed. A drift fails, the detail naming the first such file; a
  command that exits other than 0 fails, the detail naming the generator. Every selected generator runs, also after
  one fails; the log names each generator and each drifting file.
- A gate never changes the tree it checks: after its comparison, `run` restores every file each generator's
  `outputs` matched before it (its bytes) and removes every file they match that wasn't there before, also when the
  command fails or runs past `GENERATOR_TIMEOUT` (a module global, seconds; tests patch it), which fails naming the
  generator and leaves no process of it running. Files outside the outputs are not touched by the check.

Tests run on temporary git repositories holding a copy of testdata/speed-firmware/, whose root workspace has two
generators: `regs` (`tools/gen-regs`: specs/regs/*.toml into crates/sp-core/src/regs.rs) and `pages`
(`tools/gen-pages`: each specs/pages/<n>.txt into docs/pages/<n>.md). The tests write both as shell scripts that
record their call outside the repository.
"""
import importlib.util, pathlib, shutil, subprocess, tempfile, types, unittest
from unittest import mock

HERE = pathlib.Path(__file__).resolve().parent
FIXTURE = HERE / "testdata/speed-firmware"
MODULE = HERE / "checks/generated.py"
GENERATORS = {
    "tools/gen-regs": 'echo regs >> "{calls}"\ncat specs/regs/*.toml > crates/sp-core/src/regs.rs\n',
    "tools/gen-pages": 'echo pages >> "{calls}"\n'
                       'for f in specs/pages/*.txt; do cp "$f" "docs/pages/$(basename "$f" .txt).md"; done\n',
}


def git(cwd, *args):
    return subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@x", "-c", "commit.gpgsign=false", *args],
                          cwd=cwd, check=True, capture_output=True, text=True, timeout=60).stdout.strip()


def load_module():
    spec = importlib.util.spec_from_file_location("gate_checks_generated", MODULE)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def a_change(paths=(), base="0" * 40):
    paths = tuple(sorted(paths))
    return types.SimpleNamespace(paths=paths, docs=tuple(p for p in paths if p.endswith(".md")), plans=(), base=base)


class GeneratedCase(unittest.TestCase):
    """A temporary repository with the fixture and its two generators, committed once; ROOT patched to it."""

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.tmp = pathlib.Path(tmp.name)
        self.root = self.tmp / "repo"
        shutil.copytree(FIXTURE, self.root)
        self.calls = self.tmp / "calls.txt"
        for path, body in GENERATORS.items():
            self.write(path, "#!/bin/sh\nset -e\n" + body.format(calls=self.calls))
            (self.root / path).chmod(0o755)
        git(self.root, "init", "-q", "-b", "main")
        git(self.root, "add", "-A")
        git(self.root, "commit", "-q", "-m", "start")
        self.log = self.tmp / "generated.log"
        self.module = load_module()
        patch = mock.patch.object(self.module, "ROOT", self.root)
        patch.start()
        self.addCleanup(patch.stop)

    def write(self, path, text):
        (self.root / path).parent.mkdir(parents=True, exist_ok=True)
        (self.root / path).write_text(text)

    def check(self):
        self.assertEqual([(c.name, c.statement) for c in self.module.CHECKS], [("generated", 6)])
        return self.module.CHECKS[0]

    def run_check(self, tier, paths):
        run = self.check().covers(tier, a_change(paths))
        self.assertTrue(callable(run), f"{tier} on {paths}: {run}")
        return run(self.log)

    def tree(self):
        """Every file of the worktree outside .git with its bytes, and git's view of it."""
        files = {str(p.relative_to(self.root)): p.read_bytes() for p in self.root.rglob("*")
                 if p.is_file() and ".git" not in p.relative_to(self.root).parts}
        return files, git(self.root, "status", "--porcelain", "--untracked-files=all")

    def ran(self):
        return self.calls.read_text().split() if self.calls.exists() else []


class GeneratedTest(GeneratedCase):
    def test_the_module_exports_generated_of_statement_6(self):
        self.check()

    def test_task_runs_the_generator_whose_input_changed_and_passes_without_drift(self):
        ok, detail = self.run_check("task", ["specs/regs/a.toml"])
        self.assertTrue(ok, detail)
        self.assertEqual(self.ran(), ["regs"])

    def test_task_an_input_below_a_double_star_glob_counts(self):
        self.write("specs/regs/deep/b.toml", "depth = 2\n")
        ok, detail = self.run_check("task", ["specs/regs/deep/b.toml"])
        self.assertTrue(ok, detail)
        self.assertEqual(self.ran(), ["regs"])

    def test_task_an_input_changed_without_regenerating_is_a_drift_naming_the_output(self):
        self.write("specs/regs/a.toml", "width = 64\n")
        ok, detail = self.run_check("task", ["specs/regs/a.toml"])
        self.assertFalse(ok)
        self.assertIn("crates/sp-core/src/regs.rs", detail)
        self.assertNotIn("\n", detail)
        self.assertIn("crates/sp-core/src/regs.rs", self.log.read_text())

    def test_task_an_output_edited_by_hand_runs_its_generator_and_drifts(self):
        self.write("crates/sp-core/src/regs.rs", "width = 16\n")
        ok, detail = self.run_check("task", ["crates/sp-core/src/regs.rs"])
        self.assertFalse(ok)
        self.assertIn("crates/sp-core/src/regs.rs", detail)
        self.assertEqual(self.ran(), ["regs"])

    def test_task_without_a_generator_input_or_output_is_skipped(self):
        for paths in (["README.md"], ["crates/sp-core/src/lib.rs"], ["specs/other.md"], []):
            with self.subTest(paths=paths):
                result = self.check().covers("task", a_change(paths))
                self.assertFalse(callable(result), result)
                self.assertTrue(result.reason)
        self.assertEqual(self.ran(), [])

    def test_feature_and_milestone_run_every_generator(self):
        for tier in ("feature", "milestone"):
            with self.subTest(tier=tier):
                self.calls.unlink(missing_ok=True)
                ok, detail = self.run_check(tier, ["README.md"])
                self.assertTrue(ok, detail)
                self.assertEqual(sorted(self.ran()), ["pages", "regs"])

    def test_an_output_the_generator_adds_is_a_drift_naming_it(self):
        self.write("specs/pages/two.txt", "Two\n")
        ok, detail = self.run_check("task", ["specs/pages/two.txt"])
        self.assertFalse(ok)
        self.assertIn("docs/pages/two.md", detail)
        self.assertEqual(self.ran(), ["pages"])

    def test_an_output_the_generator_would_not_write_is_a_drift_naming_it(self):
        self.write("docs/pages/stale.md", "Stale\n")
        (self.root / "tools/gen-pages").write_text(
            "#!/bin/sh\nset -e\n" + GENERATORS["tools/gen-pages"].format(calls=self.calls)
            .replace("for f", "rm -f docs/pages/*.md\nfor f"))
        ok, detail = self.run_check("task", ["docs/pages/stale.md"])
        self.assertFalse(ok)
        self.assertIn("docs/pages/stale.md", detail)

    def test_a_failing_command_fails_naming_its_generator_and_the_others_still_run(self):
        (self.root / "tools/gen-regs").write_text(f'#!/bin/sh\necho regs >> "{self.calls}"\nexit 3\n')
        ok, detail = self.run_check("feature", ["README.md"])
        self.assertFalse(ok)
        self.assertIn("regs", detail)
        self.assertEqual(sorted(self.ran()), ["pages", "regs"])



class RestoreTest(GeneratedCase):
    """The check leaves the tree as it found it."""

    def test_a_drifting_output_is_restored(self):
        self.write("specs/regs/a.toml", "width = 64\n")
        before = self.tree()
        ok, _ = self.run_check("task", ["specs/regs/a.toml"])
        self.assertFalse(ok)
        self.assertEqual(self.tree(), before)

    def test_an_output_edited_by_hand_keeps_its_edit(self):
        self.write("crates/sp-core/src/regs.rs", "width = 16\n")
        before = self.tree()
        self.assertFalse(self.run_check("task", ["crates/sp-core/src/regs.rs"])[0])
        self.assertEqual(self.tree(), before)

    def test_an_output_the_generator_adds_is_removed(self):
        self.write("specs/pages/two.txt", "Two\n")
        before = self.tree()
        self.assertFalse(self.run_check("task", ["specs/pages/two.txt"])[0])
        self.assertFalse((self.root / "docs/pages/two.md").exists())
        self.assertEqual(self.tree(), before)

    def test_an_output_the_generator_removes_is_put_back(self):
        self.write("docs/pages/stale.md", "Stale\n")
        (self.root / "tools/gen-pages").write_text(
            "#!/bin/sh\nset -e\n" + GENERATORS["tools/gen-pages"].format(calls=self.calls)
            .replace("for f", "rm -f docs/pages/*.md\nfor f"))
        before = self.tree()
        self.assertFalse(self.run_check("task", ["docs/pages/stale.md"])[0])
        self.assertEqual(self.tree(), before)

    def test_a_passing_run_leaves_the_tree_as_it_was(self):
        before = self.tree()
        ok, detail = self.run_check("feature", ["README.md"])
        self.assertTrue(ok, detail)
        self.assertEqual(self.tree(), before)

    def test_outputs_are_restored_when_the_command_fails(self):
        (self.root / "tools/gen-regs").write_text(
            f'#!/bin/sh\necho regs >> "{self.calls}"\necho broken > crates/sp-core/src/regs.rs\n'
            "echo new > crates/sp-core/src/extra.rs\nexit 3\n")
        before = self.tree()
        ok, detail = self.run_check("task", ["specs/regs/a.toml"])
        self.assertFalse(ok)
        self.assertIn("regs", detail)
        self.assertEqual(self.tree(), before)

    def test_outputs_are_restored_when_the_command_times_out(self):
        self.write("docs/pages/old.md", "Old\n")
        (self.root / "tools/gen-pages").write_text(
            f'#!/bin/sh\necho pages >> "{self.calls}"\necho half > docs/pages/one.md\nrm docs/pages/old.md\n'
            "echo new > docs/pages/new.md\nexec sleep 30\n")
        before = self.tree()
        with mock.patch.object(self.module, "GENERATOR_TIMEOUT", 0.5):
            ok, detail = self.run_check("task", ["specs/pages/one.txt"])
        self.assertFalse(ok)
        self.assertIn("pages", detail)
        self.assertEqual(self.tree(), before)
        alive = subprocess.run(["pgrep", "-f", "sleep 30"], capture_output=True, text=True).stdout.split()
        self.assertEqual([pid for pid in alive if pathlib.Path(f"/proc/{pid}/cwd").exists()
                          and pathlib.Path(f"/proc/{pid}/cwd").resolve() == self.root.resolve()], [])


if __name__ == "__main__":
    unittest.main()
