"""The docs and tool checks of the gate (feature 3, task 5; specs/planned/process-tooling/gate-tiers.md, "The checks by
tier": tool tests, oracle tests unchanged, doc examples and links, Vale; "Native tools").

The interface these tests fix, built against by the implementer:

`tools/gate/checks/docs.py`, a module of the registry (test_frame.py): it exports `CHECKS` with six check objects, each
with `name`, `statement`, and `covers(tier, change)`, which returns `change.Skip(reason)` (a non-empty reason) or a run
callable `run(log) -> (ok, detail)`; `run` writes its findings, one per line, to the file `log` (a `pathlib.Path`), and
a failing `detail` is one line naming the first finding.
- `ROOT`: a module global, the repository root (a `pathlib.Path`, by default the repository the module lies in);
  `covers` and `run` read it when they're called, so tests patch it with a temporary repository.
- `change` is the run's `Change`; the checks read only its attributes `paths`, `docs`, `plans`, and `base`.

| name | statement | covers |
|---|---|---|
| `links` | 9 | every tier, the whole worktree (HEAD, uncommitted and untracked files): every link of every Markdown file in the link check's scope (every Markdown file `docs.LINK_GLOBS` matches, docs file or not, and every switched-on docs file), since a changed heading breaks links in files the change doesn't touch |
| `readme` | 9 | every tier, the whole worktree: the README index of every switched-on docs directory (`docs.readme_findings`) |
| `diagrams` | 9 | every tier, the whole worktree: the characters of every `text` block (`docs.diagram_findings`) |
| `vale` | 12 | task and feature: the switched-on docs files (`docs.vale_files(ROOT)`) among `change.docs`, or all of them when `change.paths` holds `.vale.ini` or a path under `styles/`; milestone: all of them. No file to check: `Skip` |
| `tool-tests` | 2 | task: when `change.paths` holds a tool input (`x`, `corpus/build.py`, `.vale.ini`, `clippy.toml`, `deny.toml`, `.cargo/config.toml`, `rust-toolchain.toml`, or a path under `tools/`, `.config/`, `styles/`, `env/`, or `legacy/`), else `Skip`; feature and milestone: always |
| `oracle-tests` | 2 | every tier: always, `oracle.check(ROOT, change.plans, change.base, tier)`, with `change.plans` the feature plan at the task and feature tiers and the milestone's files at the milestone tier (`--plan`, required at every tier, R58); without one the run fails with the detail `no --plan`, so no gate passes without its oracle check |

- `vale` runs `docs.vale_check(ROOT, files, home, binary)` with the native installation: `binary` is
  `~/.cache/sim-dev/bin/vale` and `home` is `~/.cache/sim-dev/vale` (its `styles/Google/` and
  `dictionaries/en_US.{dic,aff}`, from the pinned archives of env/versions.toml), both from `pathlib.Path.home()` at
  the time `run` runs. A missing Vale is a failure whose detail is one line that names `./x tools`. `x`'s
  `NATIVE_TOOLS` names `vale`, so `./x tools` installs it.
- `tool-tests` runs every argv of `x`'s `tool_test_argvs(ROOT, ())`, the discovery `./x test-tools` uses, with the
  working directory ROOT, each to its end; it passes when every one exits 0, and a failing detail names the test
  directory that failed.
- `oracle-tests` passes when `oracle.check` returns no failure, with a detail that names how many `Oracle tests:`
  lines it checked, as `<N> line` or `<N> lines` (at the milestone tier, the lines of the plans the milestone's files
  list); a failing detail is the first failure (test_oracle.py), such as `no oracle tests in <plan>`.
- `x`'s `native_tools(versions)` selects `vale` from the versions.toml at `versions`; the test reads the fixture
  testdata/native/versions.toml, never the live env/versions.toml.

Tests run on temporary git repositories with fixture Markdown, a fake `vale` (a shell script that records its arguments
and prints the alerts a test gives it; no real Vale runs) under a temporary `HOME`, and temporary tool test modules.
"""
import importlib.machinery, importlib.util, os, pathlib, stat, subprocess, tempfile, types, unittest
from unittest import mock

import change as change_module

ROOT = pathlib.Path(__file__).resolve().parents[2]
MODULE = ROOT / "tools/gate/checks/docs.py"
VERSIONS = pathlib.Path(__file__).resolve().parent / "testdata/native/versions.toml"  # a copy of env/versions.toml
loader = importlib.machinery.SourceFileLoader("x_script", str(ROOT / "x"))
spec = importlib.util.spec_from_loader("x_script", loader)
x = importlib.util.module_from_spec(spec)
loader.exec_module(x)

TIERS = ("task", "feature", "milestone")
VALE_INI = "[docs/**/*.md]\nBasedOnStyles = Google\n\n[specs/**/*.md]\nBasedOnStyles =\n"
FILES = {
    ".gitignore": "target/\n",
    ".vale.ini": VALE_INI,
    "docs/README.md": "# Docs\n\nThe pages:\n- [a](a.md): the first page\n- [b](b.md): the second page\n",
    "docs/a.md": "# A\n\nSee [the other part](b.md#other).\n",
    "docs/b.md": "# B\n\n## Other\n\n```text\n a ──► b\n```\n",
    "specs/p.md": "# P\n\nSee [a](../docs/a.md).\n",
    "src.rs": "fn a() {}\n",
}
SWITCHED_ON = ["docs/README.md", "docs/a.md", "docs/b.md"]
ALERT = "docs/a.md:3:1:Google.Latin:Use 'for example' instead of 'e.g.'."
FAKE_VALE = """#!/bin/sh
printf '%s\\n' "$@" > "{args}"
if [ -f "{alerts}" ]; then cat "{alerts}"; exit 1; fi
exit 0
"""


def git(cwd, *args):
    return subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@x", "-c", "commit.gpgsign=false", *args],
                          cwd=cwd, check=True, capture_output=True, text=True, timeout=60).stdout.strip()


def load_module():
    """tools/gate/checks/docs.py, imported from its path as the registry does."""
    spec = importlib.util.spec_from_file_location("gate_checks_docs", MODULE)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def a_change(paths=(), plans=(), base="0" * 40):
    paths = tuple(sorted(paths))
    return types.SimpleNamespace(paths=paths, docs=tuple(p for p in paths if p.endswith(".md")), plans=tuple(plans),
                                 base=base)


class Checks(unittest.TestCase):
    """A temporary repository with FILES committed, ROOT of the module patched to it, and a temporary HOME."""

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.tmp = pathlib.Path(tmp.name)
        self.root = self.tmp / "repo"
        self.root.mkdir()
        git(self.root, "init", "-q", "-b", "main")
        for path, text in FILES.items():
            self.write(path, text)
        git(self.root, "add", "-A")
        git(self.root, "commit", "-q", "-m", "start")
        self.home = self.tmp / "home"
        self.home.mkdir()
        env = mock.patch.dict(os.environ, {"HOME": str(self.home)})
        env.start()
        self.addCleanup(env.stop)
        self.module = load_module()
        patch = mock.patch.object(self.module, "ROOT", self.root)
        patch.start()
        self.addCleanup(patch.stop)

    def write(self, path, text):
        (self.root / path).parent.mkdir(parents=True, exist_ok=True)
        (self.root / path).write_text(text)

    def check(self, name):
        found = [c for c in self.module.CHECKS if c.name == name]
        self.assertEqual(len(found), 1, name)
        return found[0]

    def covers(self, name, tier, change=None):
        return self.check(name).covers(tier, change or a_change())

    def assert_runs(self, name, tier, change=None):
        spec = self.covers(name, tier, change)
        self.assertNotIsInstance(spec, change_module.Skip, f"{name} at {tier}: {getattr(spec, 'reason', '')}")
        self.assertTrue(callable(spec))
        return spec

    def assert_skips(self, name, tier, change=None):
        spec = self.covers(name, tier, change)
        self.assertIsInstance(spec, change_module.Skip, f"{name} at {tier}")
        self.assertTrue(spec.reason.strip())

    def run_check(self, name, tier="task", change=None):
        """(ok, detail, log text) of the check NAME at TIER."""
        log = self.tmp / f"{name}.log"
        ok, detail = self.assert_runs(name, tier, change)(log)
        return ok, detail, log.read_text() if log.exists() else ""

    def assert_fails_with(self, name, needle, tier="task", change=None):
        ok, detail, log = self.run_check(name, tier, change)
        self.assertFalse(ok, detail)
        self.assertEqual(len(detail.splitlines()), 1, detail)
        self.assertIn(needle, detail)
        self.assertIn(needle, log)


class RegistryTest(Checks):
    def test_the_six_checks_with_their_statements(self):
        self.assertEqual(sorted((c.name, c.statement) for c in self.module.CHECKS),
                         [("diagrams", 9), ("links", 9), ("oracle-tests", 2), ("readme", 9), ("tool-tests", 2),
                          ("vale", 12)])


class LinksTest(Checks):
    def test_every_tier_runs_whatever_the_change(self):
        for tier in TIERS:
            for change in (a_change(), a_change(["src.rs"]), a_change(["docs/a.md"])):
                with self.subTest(tier=tier, paths=change.paths):
                    self.assert_runs("links", tier, change)

    def test_the_fixture_passes(self):
        ok, detail, _ = self.run_check("links")
        self.assertTrue(ok, detail)

    def test_a_link_into_a_changed_heading_fails_in_an_untouched_file(self):
        self.write("docs/b.md", FILES["docs/b.md"].replace("## Other", "## Renamed"))
        self.assert_fails_with("links", "docs/a.md", change=a_change(["docs/b.md"]))

    def test_a_broken_link_fails_when_no_doc_changed(self):
        self.write("specs/p.md", "# P\n\nSee [gone](../docs/gone.md).\n")
        git(self.root, "commit", "-q", "-am", "p")
        self.assert_fails_with("links", "specs/p.md", change=a_change(["src.rs"]))


class ReadmeTest(Checks):
    def test_every_tier_runs_whatever_the_change(self):
        for tier in TIERS:
            with self.subTest(tier=tier):
                self.assert_runs("readme", tier, a_change(["src.rs"]))

    def test_the_fixture_passes(self):
        ok, detail, _ = self.run_check("readme")
        self.assertTrue(ok, detail)

    def test_an_unlisted_file_fails(self):
        self.write("docs/c.md", "# C\n")
        self.assert_fails_with("readme", "c.md not listed", change=a_change(["docs/c.md"]))


class DiagramsTest(Checks):
    def test_every_tier_runs_whatever_the_change(self):
        for tier in TIERS:
            with self.subTest(tier=tier):
                self.assert_runs("diagrams", tier, a_change(["src.rs"]))

    def test_the_fixture_passes(self):
        ok, detail, _ = self.run_check("diagrams")
        self.assertTrue(ok, detail)

    def test_a_character_outside_the_set_fails(self):
        self.write("docs/b.md", FILES["docs/b.md"].replace("──►", "→"))
        self.assert_fails_with("diagrams", "docs/b.md", change=a_change(["src.rs"]))


class ValeTest(Checks):
    def setUp(self):
        super().setUp()
        self.args = self.tmp / "vale-args"
        self.alerts = self.tmp / "vale-alerts"
        self.install()

    def install(self):
        """The native Vale under HOME: the fake binary, the Google package, and the en_US dictionary."""
        cache = self.home / ".cache/sim-dev"
        binary = cache / "bin/vale"
        binary.parent.mkdir(parents=True)
        binary.write_text(FAKE_VALE.format(args=self.args, alerts=self.alerts))
        binary.chmod(binary.stat().st_mode | stat.S_IXUSR)
        google = cache / "vale/styles/Google"
        google.mkdir(parents=True)
        (google / "Latin.yml").write_text("extends: existence\nmessage: x\ntokens:\n  - e\\.g\\.\n")
        (cache / "vale/dictionaries").mkdir(parents=True)
        for ext in ("dic", "aff"):
            (cache / f"vale/dictionaries/en_US.{ext}").write_text("1\nword\n" if ext == "dic" else "SET UTF-8\n")

    def files_checked(self, tier, change):
        """The files the fake Vale got, after a run of the check that passes."""
        ok, detail, _ = self.run_check("vale", tier, change)
        self.assertTrue(ok, detail)
        return sorted(a for a in self.args.read_text().splitlines() if not a.startswith("-"))

    def test_the_task_tier_checks_the_touched_switched_on_docs(self):
        (self.root / "docs/README.md").unlink()
        change = a_change(["docs/a.md", "docs/README.md", "specs/p.md", "src.rs"])
        self.assertEqual(self.files_checked("task", change), ["docs/a.md"])

    def test_a_changed_vale_ini_checks_all_switched_on_docs(self):
        self.assertEqual(self.files_checked("task", a_change([".vale.ini"])), SWITCHED_ON)

    def test_a_changed_style_checks_all_switched_on_docs(self):
        self.assertEqual(self.files_checked("task", a_change(["styles/Sim/Rule.yml", "docs/a.md"])), SWITCHED_ON)

    def test_the_feature_tier_is_as_the_task_tier(self):
        self.assertEqual(self.files_checked("feature", a_change(["docs/b.md"])), ["docs/b.md"])
        self.assertEqual(self.files_checked("feature", a_change(["styles/Sim/Rule.yml"])), SWITCHED_ON)
        self.assert_skips("vale", "feature", a_change(["src.rs"]))

    def test_the_milestone_tier_checks_all_switched_on_docs(self):
        self.assertEqual(self.files_checked("milestone", a_change()), SWITCHED_ON)

    def test_no_touched_doc_skips(self):
        self.assert_skips("vale", "task", a_change(["src.rs"]))

    def test_only_switched_off_docs_touched_skips(self):
        self.assert_skips("vale", "task", a_change(["specs/p.md"]))

    def test_an_alert_fails(self):
        self.alerts.write_text(ALERT + "\n")
        self.assert_fails_with("vale", "Google.Latin", change=a_change(["docs/a.md"]))

    def test_a_missing_vale_is_one_line_naming_x_tools(self):
        (self.home / ".cache/sim-dev/bin/vale").unlink()
        self.assert_fails_with("vale", "./x tools", change=a_change(["docs/a.md"]))
        self.assertFalse(self.args.exists())


class NativeValeTest(unittest.TestCase):
    def test_x_tools_installs_vale(self):
        self.assertIn("vale", x.NATIVE_TOOLS)
        self.assertIn("vale", [d["name"] for d in x.native_tools(VERSIONS)])


TOOL_INPUTS = ["x", "corpus/build.py", ".vale.ini", "clippy.toml", "deny.toml", "tools/gate/gate.py",
               "tools/a/b/test_c.py", ".config/nextest.toml", "styles/Sim/Rule.yml", ".cargo/config.toml",
               "rust-toolchain.toml", "env/python-requirements.lock", "env/versions.toml",
               "legacy/bench/build.py", "legacy/crates/a/Cargo.toml"]
# read by the tool tests outside tools/: test_native_unicorn.py, test_invariants.py, x's test_packages, and the tests
# of env/versions.toml, env/Containerfile, and env/seccomp-perf.json; test_legacy_out.py reads legacy/
READ_BY_TOOL_TESTS = [".cargo/config.toml", "rust-toolchain.toml", "env/python-requirements.lock", "env/versions.toml",
                      "env/Containerfile", "env/seccomp-perf.json", "legacy/crates/a/Cargo.toml", "legacy/tools/a.py",
                      "legacy/bench/build.py", "legacy/.config/nextest.toml"]
NOT_TOOL_INPUTS = ["src.rs", "docs/a.md", "corpus/suites.toml", "corpus/other.py",
                   "crates/a/src/lib.rs", "xtask.rs"]
PASSING = "import unittest\n\n\nclass T(unittest.TestCase):\n    def test_ok(self):\n        pass\n"
FAILING = "import unittest\n\n\nclass T(unittest.TestCase):\n    def test_wrong(self):\n        self.fail('wrong')\n"


class ToolTestsTest(Checks):
    def test_the_task_tier_runs_when_a_tool_input_changed(self):
        for path in TOOL_INPUTS:
            with self.subTest(path=path):
                self.assert_runs("tool-tests", "task", a_change(["src.rs", path]))

    def test_the_task_tier_runs_when_a_file_the_tool_tests_read_changed(self):
        for path in READ_BY_TOOL_TESTS:
            with self.subTest(path=path):
                self.assert_runs("tool-tests", "task", a_change([path]))

    def test_the_task_tier_skips_without_a_tool_input(self):
        for path in NOT_TOOL_INPUTS:
            with self.subTest(path=path):
                self.assert_skips("tool-tests", "task", a_change([path]))

    def test_feature_and_milestone_always_run(self):
        for tier in ("feature", "milestone"):
            with self.subTest(tier=tier):
                self.assert_runs("tool-tests", tier, a_change())

    def test_passing_tool_tests_pass(self):
        self.write("tools/ok/test_ok.py", PASSING)
        self.write("tools/also/test_also.py", PASSING)
        ok, detail, _ = self.run_check("tool-tests", "feature")
        self.assertTrue(ok, detail)

    def test_a_failing_tool_test_fails_naming_its_directory(self):
        self.write("tools/ok/test_ok.py", PASSING)
        self.write("tools/bad/test_bad.py", FAILING)
        ok, detail, log = self.run_check("tool-tests", "feature")
        self.assertFalse(ok, detail)
        self.assertEqual(len(detail.splitlines()), 1, detail)
        self.assertIn("tools/bad", detail)
        self.assertNotIn("tools/ok", detail)
        self.assertIn("test_wrong", log)

    def test_the_tests_are_those_of_the_shared_discovery(self):
        self.write("tools/ok/test_ok.py", PASSING)
        self.write("tools/testdata/bad/test_fixture.py", FAILING)
        self.write("tools/other/check_not_a_test.py", FAILING)
        ok, detail, _ = self.run_check("tool-tests", "milestone")
        self.assertTrue(ok, detail)


class OracleTestsTest(Checks):
    def setUp(self):
        super().setUp()
        self.write("tools/t/test_a.py", "a\n")
        git(self.root, "add", "-A")
        git(self.root, "commit", "-q", "-m", "tests")
        self.tests = git(self.root, "rev-parse", "HEAD")
        self.write("plan.md", f"# Plan\n\nOracle tests: {self.tests} tools/t/test_a.py\n")
        self.write("milestone.md", "# Milestone\n\nPlan: plan.md\n")
        git(self.root, "add", "-A")
        git(self.root, "commit", "-q", "-m", "plan")
        self.base = git(self.root, "rev-parse", "HEAD")

    def test_every_tier_always_runs(self):
        for tier, plan in (("task", "plan.md"), ("feature", "plan.md"), ("milestone", "milestone.md")):
            with self.subTest(tier=tier):
                self.assert_runs("oracle-tests", tier, a_change(plans=[plan], base=self.base))

    def test_every_tier_without_a_plan_fails(self):
        for tier in TIERS:
            with self.subTest(tier=tier):
                self.assert_fails_with("oracle-tests", "no --plan", tier=tier, change=a_change(base=self.base))

    def test_unchanged_oracle_tests_pass_naming_how_many_lines_were_checked(self):
        ok, detail, _ = self.run_check("oracle-tests", "task", a_change(["src.rs"], ["plan.md"], self.base))
        self.assertTrue(ok, detail)
        self.assertRegex(detail, r"(^|\D)1 line\b")

    def test_the_detail_counts_every_line_checked(self):
        self.write("plan.md", f"# Plan\n\nOracle tests: {self.tests} tools/t/test_a.py\n"
                              f"Oracle tests: {self.tests} src.rs\n")
        git(self.root, "commit", "-q", "-am", "a second line")
        for tier, plan in (("feature", "plan.md"), ("milestone", "milestone.md")):
            with self.subTest(tier=tier):
                ok, detail, _ = self.run_check("oracle-tests", tier, a_change(["plan.md"], [plan], self.base))
                self.assertTrue(ok, detail)
                self.assertRegex(detail, r"(^|\D)2 lines\b")

    def test_a_milestone_file_without_plan_lines_fails(self):
        self.assert_fails_with("oracle-tests", "no plans in plan.md", tier="milestone",
                               change=a_change(["src.rs"], ["plan.md"], self.base))

    def test_a_plan_without_an_oracle_tests_line_fails(self):
        self.write("plan.md", "# Plan\n\nNo tests yet.\n")
        for tier, plan in (("task", "plan.md"), ("feature", "plan.md"), ("milestone", "milestone.md")):
            with self.subTest(tier=tier):
                self.assert_fails_with("oracle-tests", "no oracle tests in plan.md", tier=tier,
                                       change=a_change(["plan.md"], [plan], self.base))

    def test_a_changed_oracle_test_fails(self):
        self.write("tools/t/test_a.py", "weakened\n")
        self.assert_fails_with("oracle-tests", "tools/t/test_a.py",
                               change=a_change(["tools/t/test_a.py"], ["plan.md"], self.base))

    def test_the_milestone_tier_reads_the_plans_of_the_milestone_file(self):
        self.write("tools/t/test_a.py", "weakened\n")
        self.assert_fails_with("oracle-tests", "tools/t/test_a.py", tier="milestone",
                               change=a_change(["tools/t/test_a.py"], ["milestone.md"], self.base))


if __name__ == "__main__":
    unittest.main()
