"""Tests of `./x mutants` (mutants.py), one per rule G118-G131c of the old
spec-A-ws-gate-rules-testplan.md (commit 922dd838), named after the rule. They run on temporary git repositories built from the RUSTFX fixture
(testdata/rustfx/). `RealRunTest` runs the real cargo-mutants once on it (rule G131a, a class with a longer time
limit); the other tests use a stand-in for cargo-mutants that replays the `--list --json` and `outcomes.json` recorded
from that real run (testdata/mutants/, provenance.txt)."""
import contextlib, io, json, os, pathlib, re, shutil, signal, subprocess, sys
import tempfile, time, tomllib, unittest
from unittest import mock

import crate_groups, mutants

HERE = pathlib.Path(__file__).resolve().parent
REPO = HERE.parents[1]
RUSTFX = HERE / "testdata/rustfx"
RECORDED = HERE / "testdata/mutants"

# The start commit of the fixture item: fx-periph has only `untouched`; the item adds the other functions.
BASE_LIB = """//! RUSTFX peripheral crate before the item.

/// Unchanged since the start commit: never mutated (rule G118).
pub fn untouched(x: u32) -> u32 {
    x + 7
}

#[cfg(test)]
mod tests {
    #[test]
    fn untouched_adds_seven() {
        assert_eq!(super::untouched(1), 8);
    }
}
"""
KEY = re.compile(r"^[\w./-]+\.rs:[0-9a-f]{12}$")

# The stand-in for cargo-mutants: records each call, replays the recorded list and outcomes of the packages it is
# given (honoring --re), writes a tree copy under TMPDIR like the tool, then sleeps and exits as configured.
FAKE = r'''#!/usr/bin/env python3
import json, os, pathlib, re, sys, time
cfg = json.loads(pathlib.Path(os.environ["FAKE_MUTANTS"]).read_text())
argv = sys.argv[1:]
diff = argv[argv.index("--in-diff") + 1]
with open(cfg["calls"], "a") as f:
    f.write(json.dumps({"argv": argv, "env": {k: os.environ.get(k) for k in ("CARGO_TARGET_DIR", "TMPDIR")},
                        "diff": pathlib.Path(diff).read_text(), "cwd": os.getcwd()}) + "\n")
pkgs = [argv[i + 1] for i, a in enumerate(argv) if a == "--package"]
names = re.compile(argv[argv.index("--re") + 1]) if "--re" in argv else None
def wanted(m):
    return m["package"] in pkgs and (names is None or names.fullmatch(m["name"]))
if "--list" in argv:
    print(json.dumps([m for m in cfg["list"] if wanted(m)]))
    sys.exit(cfg.get("list_code", 0))
copy = pathlib.Path(os.environ["TMPDIR"]) / f"cargo-mutants-fx-{os.getpid()}.tmp"
copy.mkdir()
(copy / "Cargo.toml").write_text("[workspace]\n")
out = pathlib.Path(argv[argv.index("--output") + 1]) / "mutants.out"
out.mkdir(parents=True)
listed = {m["name"] for m in cfg["list"]}
outcomes = [o for o in cfg["outcomes"]["outcomes"] if o["scenario"] == "Baseline"
            or (wanted(o["scenario"]["Mutant"]) and o["scenario"]["Mutant"]["name"] in listed)]
slow = cfg.get("sleep", 0) and names is None
# a slow run is seen in the middle: the baseline and three mutants are done (outcomes.json grows as the tool goes)
(out / "outcomes.json").write_text(json.dumps({"outcomes": outcomes[:cfg.get("partial", 4)] if slow else outcomes}))
pathlib.Path(cfg["calls"] + ".pid").write_text(str(os.getpid()))
if slow:
    time.sleep(cfg["sleep"])
    (out / "outcomes.json").write_text(json.dumps({"outcomes": outcomes}))
sys.exit(cfg.get("code", 0))
'''


def git(cwd, *args):
    return subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@x", "-c", "commit.gpgsign=false", *args],
                          cwd=cwd, check=True, capture_output=True, text=True).stdout


def commit_all(repo, message):
    git(repo, "add", "-A")
    git(repo, "commit", "-q", "--allow-empty", "-m", message)
    return git(repo, "rev-parse", "HEAD").strip()


def make_item(tmp):
    """A git repository with the fixture: the start commit (tagged `start`) has BASE_LIB, the item commit the full
    fixture, a change in the out-of-scope crate fx-engine, a Python file and a Markdown file."""
    repo = tmp / "repo"
    shutil.copytree(RUSTFX, repo)
    full_lib = (repo / "fx-periph/src/lib.rs").read_text()
    engine = (repo / "fx-engine/src/lib.rs").read_text()
    (repo / "fx-periph/src/lib.rs").write_text(BASE_LIB)
    git(repo, "init", "-q", "-b", "main")
    commit_all(repo, "start")
    git(repo, "tag", "start")
    (repo / "fx-periph/src/lib.rs").write_text(full_lib)
    (repo / "fx-engine/src/lib.rs").write_text(engine.replace("x * 2", "x + x"))
    (repo / "tools").mkdir(exist_ok=True)
    (repo / "tools/helper.py").write_text("print('helper')\n")
    (repo / "NOTES.md").write_text("notes\n")
    commit_all(repo, "item: fx-periph functions")
    return repo


def tree_state(repo):
    """Every tracked and untracked file outside target/ with its bytes, and git's view of the worktree."""
    files = {str(p.relative_to(repo)): p.read_bytes() for p in repo.rglob("*")
             if p.is_file() and ".git" not in p.relative_to(repo).parts and p.relative_to(repo).parts[0] != "target"}
    return files, git(repo, "status", "--porcelain", "--untracked-files=all")


def scratch_dirs(repo):
    out = repo / mutants.OUT
    return sorted(p.name for p in out.glob(mutants.RUN_PREFIX + "*")) if out.is_dir() else []


def run_main(repo, *argv):
    out, err = io.StringIO(), io.StringIO()
    code = mutants.main(list(argv), root=repo, out=out, err=err)
    return code, out.getvalue().splitlines(), err.getvalue().splitlines()


class FakeToolTest(unittest.TestCase):
    """Runs on the fixture item with the stand-in tool replaying the recorded real run."""

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.tmp = pathlib.Path(tmp.name)
        self.repo = make_item(self.tmp)
        bin_dir = self.tmp / "bin"
        bin_dir.mkdir()
        (bin_dir / mutants.TOOL).write_text(FAKE)
        (bin_dir / mutants.TOOL).chmod(0o755)
        self.calls = self.tmp / "calls.jsonl"
        self.cfg = {"calls": str(self.calls), "list": json.loads((RECORDED / "rustfx-list.json").read_text()),
                    "outcomes": json.loads((RECORDED / "rustfx-outcomes.json").read_text())}
        self.configure()
        env = {"PATH": f"{bin_dir}{os.pathsep}{os.environ['PATH']}", "FAKE_MUTANTS": str(self.tmp / "fake.json")}
        patcher = mock.patch.dict(os.environ, env)
        patcher.start()
        self.addCleanup(patcher.stop)

    def configure(self, **changes):
        self.cfg.update(changes)
        (self.tmp / "fake.json").write_text(json.dumps(self.cfg))

    def tool_calls(self):
        return [json.loads(l) for l in self.calls.read_text().splitlines()] if self.calls.exists() else []

    def runs(self):
        return [c for c in self.tool_calls() if "--list" not in c["argv"]]

    def result(self):
        tree = git(self.repo, "rev-parse", "HEAD^{tree}").strip()
        return json.loads((self.repo / mutants.OUT / f"{tree}.json").read_text())


    def keys_of(self, function):
        return [m["key"] for m in self.listed() if m["function"] == function]

    def listed(self):
        return mutants.keyed(self.cfg["list"], lambda p: (self.repo / p).read_text())

    def test_DOCS_21_mutants_reads_new_name(self):
        code, _, err = run_main(self.repo, "--base", "start")
        self.assertEqual(code, 0, err)
        runs = self.runs()
        self.assertEqual([c["argv"][c["argv"].index("--package") + 1] for c in runs], ["fx-periph"])
        self.calls.unlink()
        old = self.repo / ("tools/gate/" + "mutants" + "-groups.toml")  # the name before A-ws-docs-check
        (self.repo / mutants.GROUPS_FILE).rename(old)
        commit_all(self.repo, "only the old groups file")
        code, out, err = run_main(self.repo, "--base", "start")
        self.assertEqual((code, out), (1, []))
        self.assertEqual(err, ["mutants: tools/gate/crate-groups.toml: missing"])
        self.assertEqual(self.tool_calls(), [])

    # G118 (the diff part; the real run checks what is covered)
    def test_G118_the_item_diff_goes_to_in_diff(self):
        code, out, err = run_main(self.repo, "--base", "start")
        self.assertEqual(code, 0, err)
        expected = git(self.repo, "diff", "--no-color", "--no-ext-diff", "start...HEAD")
        for call in self.tool_calls():
            self.assertIn("--in-diff", call["argv"])
            self.assertEqual(call["diff"], expected)

    def test_G118a_one_run_per_group_in_scope(self):
        groups = self.repo / mutants.GROUPS_FILE
        groups.write_text(groups.read_text().replace(
            '[groups.boards]\ncrates = ["fx-board"]', '[groups.boards]\ncrates = ["fx-board"]\ntest-packages = ["fx-board"]'))
        (self.repo / "fx-board/src/lib.rs").write_text("//! changed\n\n/// One.\npub fn one() -> u32 {\n    1\n}\n")
        commit_all(self.repo, "a change in a second group")
        board = {"package": "fx-board", "file": "fx-board/src/lib.rs", "name": "fx-board/src/lib.rs:5:5: replace one -> u32 with 0",
                 "function": {"function_name": "one", "return_type": "-> u32",
                              "span": {"start": {"line": 4, "column": 1}, "end": {"line": 6, "column": 2}}},
                 "span": {"start": {"line": 5, "column": 5}, "end": {"line": 5, "column": 6}},
                 "replacement": "0", "genre": "FnValue"}
        self.configure(list=self.cfg["list"] + [board])
        code, out, err = run_main(self.repo, "--base", "start")
        self.assertEqual(code, 0, err)
        runs = self.runs()
        self.assertEqual(len(runs), 2)

        def values(argv, flag):
            return [argv[i + 1] for i, a in enumerate(argv) if a == flag]

        self.assertEqual([values(r["argv"], "--package") for r in runs], [["fx-periph"], ["fx-board"]])
        self.assertEqual([values(r["argv"], "--test-package") for r in runs], [["fx-periph", "fx-board"], ["fx-board"]])
        outputs = [values(r["argv"], "--output")[0] for r in runs]
        self.assertEqual(len(set(outputs)), 2)  # each run its own output, so its own baseline
        for call in self.tool_calls():
            self.assertNotIn("fx-engine", values(call["argv"], "--package"))
            self.assertNotIn("fx-engine", values(call["argv"], "--test-package"))

    def test_G118b_copy_mode_and_scratch_target(self):
        (self.repo / "target/debug").mkdir(parents=True)
        (self.repo / "target/debug/artifact").write_text("built")
        seed = self.tmp / "warm-deps"
        seed.mkdir()
        (seed / "dep").write_text("seed")
        with mock.patch.dict(os.environ, {"CARGO_TARGET_DIR": str(self.repo / "target")}):
            code, out, err = run_main(self.repo, "--base", "start")
        self.assertEqual(code, 0, err)
        for call in self.tool_calls():
            self.assertNotIn("--in-place", call["argv"])
            target = pathlib.Path(call["env"]["CARGO_TARGET_DIR"])
            self.assertTrue(target.is_relative_to(self.repo / mutants.OUT), target)
            copies = pathlib.Path(call["env"]["TMPDIR"])
            self.assertFalse(copies.is_relative_to(self.repo))
            self.assertFalse(copies.exists())  # the tree copies are gone with the run
        self.assertEqual(sorted(p.name for p in (self.repo / "target").iterdir()), ["debug", "mutants"])
        self.assertEqual((self.repo / "target/debug/artifact").read_text(), "built")
        self.assertEqual([(p.name, p.read_text()) for p in seed.iterdir()], [("dep", "seed")])

    def test_G118c_nextest_unit_tests_and_timeout_multiplier(self):
        code, out, err = run_main(self.repo, "--base", "start")
        self.assertEqual(code, 0, err)
        (run,) = self.runs()
        argv = run["argv"]
        self.assertEqual(argv[argv.index("--test-tool") + 1], "nextest")
        self.assertEqual(argv[argv.index("--timeout-multiplier") + 1], "3")
        self.assertNotIn("--timeout", argv)
        self.assertNotIn("--minimum-test-timeout", argv)  # the tool's 20 s minimum applies
        test_args = [a.split("=", 1)[1] for a in argv if a.startswith("--cargo-test-arg=")]
        self.assertEqual(test_args[test_args.index("-E") + 1], "not (test(/::props_/)) and not (test(/::compile_/))")

    def test_a_group_of_another_workspace_runs_in_its_directory_with_the_diff_relative_to_it(self):
        """A group whose `workspace` names a second Cargo workspace (hardware/fw/ in the repository)."""
        hw = self.repo / "hw"
        (hw / "hx-core/src").mkdir(parents=True)
        (hw / ".config").mkdir()
        (hw / "Cargo.toml").write_text('[workspace]\nmembers = ["hx-core"]\n')
        (hw / "hx-core/Cargo.toml").write_text('[package]\nname = "hx-core"\n')
        (hw / "hx-core/src/lib.rs").write_text("//! hx.\n\n/// One.\npub fn one() -> u32 {\n    1\n}\n")
        (hw / ".config/nextest.toml").write_text('[profile.props]\ndefault-filter = "binary(props)"\n'
                                                 '[profile.compile]\ndefault-filter = "binary(compile)"\n')
        groups = self.repo / mutants.GROUPS_FILE
        groups.write_text(groups.read_text() + '\n[groups.hx]\nworkspace = "hw"\ncrates = ["hx-core"]\n'
                                               'test-packages = ["hx-core"]\n')
        commit_all(self.repo, "a second workspace")
        hx = {"package": "hx-core", "file": "hx-core/src/lib.rs", "name": "hx-core/src/lib.rs:5:5: replace one -> u32 with 0",
              "function": {"function_name": "one", "return_type": "-> u32",
                           "span": {"start": {"line": 4, "column": 1}, "end": {"line": 6, "column": 2}}},
              "span": {"start": {"line": 5, "column": 5}, "end": {"line": 5, "column": 6}},
              "replacement": "0", "genre": "FnValue"}
        outcomes = {"outcomes": [*self.cfg["outcomes"]["outcomes"],
                                 {"scenario": {"Mutant": hx}, "summary": "CaughtMutant", "phase_results": []}]}
        self.configure(list=self.cfg["list"] + [hx], outcomes=outcomes)
        code, out, err = run_main(self.repo, "--base", "start")
        self.assertEqual(code, 0, err)
        by_package = {c["argv"][c["argv"].index("--package") + 1]: c for c in self.runs()}
        self.assertEqual(sorted(by_package), ["fx-periph", "hx-core"])
        root_run, hx_run = by_package["fx-periph"], by_package["hx-core"]
        self.assertEqual(pathlib.Path(hx_run["cwd"]), hw)
        self.assertEqual(pathlib.Path(root_run["cwd"]), self.repo)
        self.assertEqual(hx_run["diff"], git(self.repo, "diff", "--no-color", "--no-ext-diff", "--relative=hw/", "start...HEAD"))
        self.assertIn("+++ b/hx-core/src/lib.rs", hx_run["diff"])
        self.assertNotIn("fx-periph", hx_run["diff"])
        self.assertIn("+++ b/fx-periph/src/lib.rs", root_run["diff"])
        self.assertEqual(pathlib.Path(hx_run["env"]["CARGO_TARGET_DIR"]), self.repo / mutants.OUT / "cargo-target-hw")
        self.assertEqual(pathlib.Path(root_run["env"]["CARGO_TARGET_DIR"]), self.repo / mutants.OUT / "cargo-target")
        test_args = [a.split("=", 1)[1] for a in hx_run["argv"] if a.startswith("--cargo-test-arg=")]
        self.assertEqual(test_args[test_args.index("-E") + 1], "not (binary(props)) and not (binary(compile))")
        (entry,) = [m for m in self.result()["mutants"] if m["function"] == "one"]
        self.assertTrue(entry["key"].startswith("hw/hx-core/src/lib.rs:"), entry["key"])
        self.assertEqual((entry["file"], entry["original"], entry["outcome"]), ("hw/hx-core/src/lib.rs", "1", "caught"))

    def test_G121a_key_shape_and_readable_name(self):
        recorded = json.loads((RECORDED / "sim-list.json").read_text())
        src = RECORDED / "sim-source"
        keyed = mutants.keyed(recorded, lambda p: (src / p).read_text())
        names = {m["function"] for m in keyed}
        self.assertTrue(any(" " in n and "::" in n for n in names), names)
        for m in keyed:
            self.assertRegex(m["key"], KEY)
            self.assertTrue(m["key"].startswith(m["file"] + ":"))
        self.assertEqual(len({m["key"] for m in keyed}), len(keyed))
        by_fn = {}
        for m in keyed:
            by_fn.setdefault((m["file"], m["function"]), []).append(m)
        same = next(ms for ms in by_fn.values() if len({(m["genre"], m["original"], m["replacement"]) for m in ms}) < len(ms))
        self.assertGreater(len({m["key"] for m in same}), 1)  # identical mutations of one function differ by index
        line = mutants.summarize(keyed, {keyed[0]["key"]: "survived"}, "t", False, 1.0, [])[1][0]
        self.assertIn(keyed[0]["key"], line)
        self.assertIn(keyed[0]["function"], line)

    def test_G122_framework_crate_and_python_are_out_of_scope(self):
        code, out, err = run_main(self.repo, "--base", "start")
        self.assertEqual(code, 0, err)
        self.assertIn("out of scope: fx-engine/src/lib.rs", out)
        self.assertIn("out of scope: tools/helper.py", out)
        self.assertNotIn("out of scope: NOTES.md", out)
        for call in self.tool_calls():
            self.assertNotIn("fx-engine", call["argv"])
        self.assertEqual(self.result()["out_of_scope"], ["fx-engine/src/lib.rs", "tools/helper.py"])
        self.assertFalse(any(m["file"].startswith("fx-engine") for m in self.result()["mutants"]))

    def test_G123a_exit_codes(self):
        code, out, err = run_main(self.repo, "--base", "start")  # the recorded run: survivors and a timeout, exit 2
        self.assertEqual((code, err), (0, []))
        self.assertGreater(self.result()["counts"]["survived"], 0)
        for tool_code in (2, 3):
            self.configure(code=tool_code)
            self.assertEqual(run_main(self.repo, "--base", "start")[0], 0)
        for tool_code in (1, 4, 5, 6, 70):
            self.configure(code=tool_code)
            code, out, err = run_main(self.repo, "--base", "start")
            self.assertEqual(code, 1, tool_code)
            self.assertEqual(len(err), 1)
            self.assertRegex(err[0], rf"^mutants: cargo-mutants failed for group peripherals \(exit {tool_code}: .+\); log ")

    def test_G123b_result_file_per_head_tree(self):
        code, out, err = run_main(self.repo, "--base", "start")
        self.assertEqual(code, 0, err)
        tree = git(self.repo, "rev-parse", "HEAD^{tree}").strip()
        path = self.repo / mutants.OUT / f"{tree}.json"
        self.assertEqual(json.loads(path.read_text())["tree"], tree)
        self.assertIn(f"-> {mutants.OUT}/{tree}.json", out[-1])
        (self.repo / "NOTES.md").write_text("other notes\n")
        commit_all(self.repo, "another tree")
        other = git(self.repo, "rev-parse", "HEAD^{tree}").strip()
        self.assertEqual(run_main(self.repo, "--base", "start")[0], 0)
        self.assertNotEqual(other, tree)
        self.assertTrue((self.repo / mutants.OUT / f"{other}.json").exists())
        self.assertTrue(path.exists())

    def test_G123b_result_records_the_base(self):
        start = git(self.repo, "rev-parse", "start").strip()
        self.assertEqual(run_main(self.repo, "--base", "start")[0], 0)
        self.assertEqual(self.result()["base"], {"ref": "start", "sha": start})
        git(self.repo, "tag", "later", "HEAD")
        (self.repo / "NOTES.md").write_text("docs only\n")
        commit_all(self.repo, "docs only")
        later = git(self.repo, "rev-parse", "later").strip()
        self.assertEqual(run_main(self.repo, "--base", "later")[1][0], "no Rust change in scope")
        self.assertEqual(self.result()["base"], {"ref": "later", "sha": later})

    def test_G124_reads_git_through_plumbing(self):
        """Tooling guideline: git is read through plumbing commands only, also for the commit messages."""
        used, real = [], mutants.git

        def recording(root, *args, check=True):
            used.append(args[0])
            return real(root, *args, check=check)

        with mock.patch.object(mutants, "git", recording):
            self.assertEqual(run_main(self.repo, "--base", "start")[0], 0)
        self.assertLessEqual(set(used), {"rev-parse", "update-index", "diff-index", "ls-files", "merge-base", "diff-tree"})

    def test_G127_no_rust_change(self):
        git(self.repo, "tag", "-f", "start", "HEAD")
        (self.repo / "tools/helper.py").write_text("print('changed')\n")
        (self.repo / "NOTES.md").write_text("changed\n")
        commit_all(self.repo, "python and markdown only")
        code, out, err = run_main(self.repo, "--base", "start")
        self.assertEqual((code, out, err), (0, ["no Rust change in scope (out of scope: tools/helper.py)"], []))
        self.assertEqual(self.tool_calls(), [])

    def test_G128_dirty_tree_and_missing_tool(self):
        (self.repo / "fx-periph/src/lib.rs").write_text("// uncommitted\n")
        before = tree_state(self.repo)
        code, out, err = run_main(self.repo, "--base", "start")
        self.assertEqual((code, out), (1, []))
        self.assertEqual(err, ["mutants: uncommitted changes or untracked files; commit or remove them first"])
        self.assertEqual(tree_state(self.repo), before)
        self.assertFalse((self.repo / "target").exists())
        git(self.repo, "checkout", "-q", "--", ".")
        (self.repo / "untracked.rs").write_text("")
        self.assertEqual(run_main(self.repo, "--base", "start")[0], 1)
        (self.repo / "untracked.rs").unlink()
        before = tree_state(self.repo)
        with mock.patch.dict(os.environ, {"PATH": "/nonexistent"}):
            code, out, err = run_main(self.repo, "--base", "start")
        self.assertEqual((code, out), (1, []))
        self.assertEqual(err, ["mutants: cargo-mutants not found (run it in the dev container: ./x mutants)"])
        self.assertEqual(tree_state(self.repo), before)
        self.assertFalse((self.repo / "target").exists())
        self.assertEqual(self.tool_calls(), [])

    def test_a_group_whose_workspace_does_not_read_refuses_in_one_line(self):
        """A missing workspace directory, a workspace manifest that is no TOML, then a member manifest without its
        package name, then one whose package is no table: exit 1 with the manifest and the cause, nothing run, nothing
        written."""
        groups = self.repo / mutants.GROUPS_FILE
        groups.write_text(groups.read_text() + '\n[groups.hx]\nworkspace = "hw"\ncrates = ["hx-core"]\n'
                                               'test-packages = ["hx-core"]\n')
        commit_all(self.repo, "a group of a missing workspace")
        for files, cause in (({}, r"hw/Cargo\.toml: No such file or directory"),
                             ({"hw/Cargo.toml": "[workspace\n"}, r"hw/Cargo\.toml: .*line 1"),
                             ({"hw/Cargo.toml": '[workspace]\nmembers = ["hx-core"]\n', "hw/hx-core/Cargo.toml": "[lib]\n"},
                              r"hw/hx-core/Cargo\.toml: no \[package\] name"),
                             ({"hw/hx-core/Cargo.toml": 'package = "x"\n'},
                              r"hw/hx-core/Cargo\.toml: no \[package\] name")):
            for path, text in files.items():
                (self.repo / path).parent.mkdir(parents=True, exist_ok=True)
                (self.repo / path).write_text(text)
            if files:
                commit_all(self.repo, f"the manifests {', '.join(files)}")
            code, out, err = run_main(self.repo, "--base", "start")
            self.assertEqual((code, out, len(err)), (1, [], 1), err)
            self.assertRegex(err[0], rf"^mutants: a workspace of {re.escape(mutants.GROUPS_FILE)} does not read: {cause}")
            self.assertFalse((self.repo / "target").exists())
        self.assertEqual(self.tool_calls(), [])

    def test_a_nextest_config_without_a_class_refuses_in_one_line_before_writing(self):
        """The unit-test filters are read with the groups: a config without [profile.compile] is one line, exit 1, no tool
        run, and nothing written."""
        (self.repo / ".config/nextest.toml").write_text('[profile.props]\ndefault-filter = "binary(props)"\n')
        commit_all(self.repo, "a nextest config without the class compile")
        before = tree_state(self.repo)
        code, out, err = run_main(self.repo, "--base", "start")
        self.assertEqual((code, out, err), (1, [], ["mutants: .config/nextest.toml: [profile.compile] has no default-filter"]))
        self.assertEqual(tree_state(self.repo), before)
        self.assertFalse((self.repo / "target").exists())
        self.assertEqual(self.tool_calls(), [])

    def test_with_two_configs_without_a_class_the_refusal_names_the_first_workspace_in_order(self):
        """The workspaces are read in sorted order, so the refusal does not depend on the string hash of the run (two
        workspaces besides the root, whose name "" hashes to 0 in every run)."""
        groups = self.repo / mutants.GROUPS_FILE
        for workspace in ("hw", "hv"):
            ws = self.repo / workspace
            (ws / f"{workspace}-core/src").mkdir(parents=True)
            (ws / ".config").mkdir()
            (ws / "Cargo.toml").write_text(f'[workspace]\nmembers = ["{workspace}-core"]\n')
            (ws / f"{workspace}-core/Cargo.toml").write_text(f'[package]\nname = "{workspace}-core"\n')
            (ws / f"{workspace}-core/src/lib.rs").write_text("//! A crate.\n")
            (ws / ".config/nextest.toml").write_text('[profile.props]\ndefault-filter = "binary(props)"\n')
            groups.write_text(groups.read_text() + f'\n[groups.{workspace}]\nworkspace = "{workspace}"\n'
                                                   f'crates = ["{workspace}-core"]\ntest-packages = ["{workspace}-core"]\n')
        commit_all(self.repo, "two workspaces whose nextest configs lack the class compile")
        code, out, err = run_main(self.repo, "--base", "start")
        self.assertEqual((code, out), (1, []))
        self.assertEqual(err, ["mutants: hv/.config/nextest.toml: [profile.compile] has no default-filter"])

    def test_G128_unknown_base_and_usage(self):
        code, out, err = run_main(self.repo, "--base", "no-such-ref")
        self.assertEqual((code, err), (1, ["mutants: --base no-such-ref names no commit"]))
        code, out, err = run_main(self.repo)
        self.assertEqual((code, err), (1, ["mutants: usage: ./x mutants --base REF"]))
        self.assertFalse((self.repo / "target").exists())

    def test_G131_interrupted_run_leaves_nothing(self):
        self.configure(sleep=60)
        before = tree_state(self.repo)
        script = ("import sys; sys.path.insert(0, sys.argv[1]); import mutants, pathlib; "
                  "sys.exit(mutants.main(['--base', 'start'], root=pathlib.Path(sys.argv[2])))")
        proc = subprocess.Popen([sys.executable, "-c", script, str(HERE), str(self.repo)], stdout=subprocess.PIPE,
                                stderr=subprocess.PIPE, text=True)
        pid_file = pathlib.Path(str(self.calls) + ".pid")
        deadline = time.monotonic() + 30
        while not pid_file.exists() and time.monotonic() < deadline:
            time.sleep(0.05)
        self.assertTrue(pid_file.exists())
        self.assertEqual(len(scratch_dirs(self.repo)), 1)
        proc.send_signal(signal.SIGINT)
        out, err = proc.communicate(timeout=60)
        self.assertEqual(proc.returncode, 130, err)
        self.assertEqual(err.strip(), "mutants: interrupted")
        self.assertEqual(scratch_dirs(self.repo), [])
        self.assertEqual(tree_state(self.repo), before)
        tool = int(pid_file.read_text())
        with self.assertRaises(ProcessLookupError):
            os.kill(tool, 0)
        (call,) = [c for c in self.tool_calls() if "--list" not in c["argv"]]
        self.assertFalse(pathlib.Path(call["env"]["TMPDIR"]).exists())  # the tree copies are gone too

    def test_G131_two_runs_in_one_worktree_keep_their_scratch(self):
        """Every container runs Python as the same PID, so the scratch name must not come from the PID: a second run
        (here in the same process) and its sweep leave the first run's directory alone."""
        out_dir = self.repo / mutants.OUT
        with mutants.run_dir(out_dir) as (first, _):
            (first / "item.diff").write_text("first")
            with mutants.run_dir(out_dir) as (second, _):
                self.assertNotEqual(first, second)
                self.assertEqual((first / "item.diff").read_text(), "first")
                self.assertEqual(sorted(scratch_dirs(self.repo)), sorted([first.name, second.name]))
            self.assertEqual((first / "item.diff").read_text(), "first")
            self.assertEqual(scratch_dirs(self.repo), [first.name])
        self.assertEqual(scratch_dirs(self.repo), [])

    def test_G131_half_made_scratch_is_swept_after_a_grace_time(self):
        out_dir = self.repo / mutants.OUT
        half = out_dir / f"{mutants.NEW_PREFIX}abc"
        half.mkdir(parents=True)
        mutants.sweep(out_dir)
        self.assertTrue(half.exists())  # may be a run between mkdtemp and its lock
        mutants.sweep(out_dir, now=lambda: time.time() + mutants.NEW_GRACE + 1)
        self.assertFalse(half.exists())

    def test_G131_leftover_scratch_is_swept(self):
        """A run killed without a chance to clean up (the container removed) leaves its directory; `./x` and the next
        run remove it."""
        stale = self.repo / mutants.OUT / f"{mutants.RUN_PREFIX}99999999"
        (stale / "tmp/cargo-mutants-copy").mkdir(parents=True)
        (stale / mutants.LOCK).write_text("")
        mutants.sweep(self.repo / mutants.OUT)
        self.assertEqual(scratch_dirs(self.repo), [])
        (stale / "tmp").mkdir(parents=True)
        self.assertEqual(run_main(self.repo, "--base", "start")[0], 0)
        self.assertEqual(scratch_dirs(self.repo), [])

    def test_G131b_sampled_past_the_cap(self):
        """The recorded outcomes with every mutant at 10 minutes: the estimate is above 30 minutes after the first
        mutant, so the tool is stopped and a fixed sample runs."""
        slow = json.loads(json.dumps(self.cfg["outcomes"]))
        for o in slow["outcomes"]:
            if o["scenario"] != "Baseline":
                for p in o["phase_results"]:
                    p["duration"] = 300.0
        self.configure(outcomes=slow, sleep=30)
        with mock.patch.object(mutants, "POLL_SECONDS", 0.05):
            code, out, err = run_main(self.repo, "--base", "start")
            self.assertEqual(code, 0, err)
            first = self.result()
            self.assertTrue(first["sampled"])
            self.assertIn(f"sampled {first['tested']} of {first['listed']}", out[-1])
            self.assertLess(first["tested"], first["listed"])
            self.assertGreater(first["tested"], 0)
            self.assertIn("seconds", first)
            runs = self.runs()
            self.assertEqual(["--re" in r["argv"] for r in runs], [False, True])
            again = run_main(self.repo, "--base", "start")
            self.assertEqual(again[0], 0)
            self.assertEqual([m["key"] for m in self.result()["mutants"]], [m["key"] for m in first["mutants"]])
            (self.repo / "NOTES.md").write_text("another tree\n")
            commit_all(self.repo, "another tree")
            self.assertEqual(run_main(self.repo, "--base", "start")[0], 0)
            other = self.result()
            self.assertTrue(other["sampled"])
            self.assertNotEqual({m["key"] for m in other["mutants"]}, {m["key"] for m in first["mutants"]})

    def timed(self, baseline, mutant_seconds):
        """The recorded outcomes with the baseline's (build, test) seconds and the i-th mutant's from MUTANT_SECONDS."""
        out = json.loads(json.dumps(self.cfg["outcomes"]))
        for i, o in enumerate(out["outcomes"]):
            build, test = baseline if o["scenario"] == "Baseline" else mutant_seconds(i - 1)
            for p in o["phase_results"]:
                p["duration"] = build if p["phase"] == "Build" else test
        return out

    def test_G131b_sample_is_fixed_for_a_tree_however_fast_the_machine(self):
        """A busy machine: the baseline of the real peripheral run (51 s build, 2 s test) and mutants that take 98-118 s
        (that run's took about 36 s each on a quiet machine): 21 mutants need about 37 min, so the first run of the tree
        samples. A rerun of the same tree on an idle machine (the fixture's recorded 1-2 s per mutant) runs the same
        sample, with no new estimate."""
        busy = self.timed((51.0, 2.0), lambda i: (95.0 + (i * 7) % 21, 3.0))
        idle = self.cfg["outcomes"]
        self.configure(outcomes=busy, sleep=30)
        with mock.patch.object(mutants, "POLL_SECONDS", 0.05):
            self.assertEqual(run_main(self.repo, "--base", "start")[0], 0)
            first = self.result()
            self.assertTrue(first["sampled"])
            self.assertEqual(first["sample"]["chosen_by"], "measured")
            self.assertIn("above 30 min", first["sample"]["how"])
            self.calls.unlink()
            self.configure(outcomes=idle, sleep=30)
            code, out, err = run_main(self.repo, "--base", "start")
        self.assertEqual(code, 0, err)
        again = self.result()
        self.assertEqual([m["key"] for m in again["mutants"]], [m["key"] for m in first["mutants"]])
        self.assertEqual((again["sample"]["chosen_by"], again["sample"]["k"]), ("recorded", first["sample"]["k"]))
        self.assertIn(first["sample"]["how"], again["sample"]["how"])
        self.assertEqual(["--re" in r["argv"] for r in self.runs()], [True])  # straight to the sample, no estimate

    def test_G131b_a_tree_that_ran_whole_runs_whole_on_a_busy_machine(self):
        self.configure(sleep=2)  # the fixture's recorded 1-2 s per mutant: within the cap
        with mock.patch.object(mutants, "POLL_SECONDS", 0.05):
            self.assertEqual(run_main(self.repo, "--base", "start")[0], 0)
            self.assertFalse(self.result()["sampled"])
            self.calls.unlink()
            self.configure(outcomes=self.timed((51.0, 2.0), lambda i: (90.0, 3.0)), sleep=2)
            self.assertEqual(run_main(self.repo, "--base", "start")[0], 0)
        result = self.result()
        self.assertFalse(result["sampled"])
        self.assertEqual(result["tested"], result["listed"])
        self.assertEqual(result["sample"]["chosen_by"], "recorded")
        self.assertEqual(["--re" in r["argv"] for r in self.runs()], [False])

    def test_G131b_another_mutant_list_is_estimated_anew(self):
        self.configure(outcomes=self.timed((51.0, 2.0), lambda i: (110.0, 3.0)), sleep=30)
        with mock.patch.object(mutants, "POLL_SECONDS", 0.05):
            self.assertEqual(run_main(self.repo, "--base", "start")[0], 0)
            self.assertEqual(self.result()["sample"]["chosen_by"], "measured")
            self.assertTrue(self.result()["sampled"])
            self.configure(list=self.cfg["list"][1:])  # e.g. another --base on the same tree
            self.assertEqual(run_main(self.repo, "--base", "start")[0], 0)
        self.assertEqual(self.result()["sample"]["chosen_by"], "measured")

    def test_G131b_estimate_waits_for_three_mutants(self):
        """Two slow mutants are not yet an estimate: the run is not stopped (here it ends on its own after 2 s)."""
        slow = json.loads(json.dumps(self.cfg["outcomes"]))
        for o in slow["outcomes"][1:]:
            for p in o["phase_results"]:
                p["duration"] = 300.0
        self.configure(outcomes=slow, sleep=2, partial=3)
        with mock.patch.object(mutants, "POLL_SECONDS", 0.05):
            code, out, err = run_main(self.repo, "--base", "start")
        self.assertEqual(code, 0, err)
        self.assertFalse(self.result()["sampled"])
        self.assertEqual(["--re" in r["argv"] for r in self.runs()], [False])



class SampleTest(unittest.TestCase):
    def test_G131b_estimate_above_cap_gives_a_fixed_sample_seeded_by_the_tree(self):
        self.assertIsNone(mutants.sample_size(10, 60.0, 30.0, 1, 0.0))  # 10.5 minutes: everything runs
        k = mutants.sample_size(100, 60.0, 30.0, 1, 0.0)  # 100 minutes estimated
        self.assertEqual(k, int((1800 - 30) // 60))
        keys = [f"a.rs:{i:012x}" for i in range(100)]
        self.assertEqual(mutants.sample(keys, k, "tree-a"), mutants.sample(list(reversed(keys)), k, "tree-a"))
        self.assertNotEqual(mutants.sample(keys, k, "tree-a"), mutants.sample(keys, k, "tree-b"))
        self.assertEqual(len(mutants.sample(keys, k, "tree-a")), k)
        self.assertEqual(mutants.sample_size(100, 3600.0, 30.0, 2, 0.0), 2)  # at least one mutant per run


class RealDataTest(unittest.TestCase):
    def test_G129_cargo_mutants_pinned(self):
        versions = tomllib.loads((REPO / "env/versions.toml").read_text())
        (entry,) = [d for d in versions["download"] if d["name"] == "cargo-mutants"]
        self.assertRegex(entry["sha256"], r"^[0-9a-f]{64}$")
        self.assertRegex(entry["version"], r"^\d+\.\d+\.\d+$")
        self.assertIn(f"/v{entry['version']}/", entry["url"])
        containerfile = (REPO / "env/Containerfile").read_text()
        self.assertIn(f"/dl/cargo-mutants-{entry['version']}/", containerfile)
        version = subprocess.run([mutants.TOOL, "mutants", "--version"], capture_output=True, text=True, check=True).stdout
        self.assertEqual(version.split(), ["cargo-mutants", entry["version"]])  # the image has the pinned tool

    def test_G130_map_covers_every_in_scope_crate(self):
        groups = crate_groups.read(REPO)
        members = crate_groups.all_members(REPO, groups)
        # the firmware workspace's members count too
        self.assertLessEqual({"fw-protocol", "fw-core", "fw", "fw-host", "fw-host-cli"}, set(members))
        listed = [c for g in groups.values() for c in g["crates"]]
        self.assertEqual(sorted(listed), sorted(members))  # every member in exactly one group
        self.assertEqual(len(listed), len(set(listed)))
        scope = mutants.in_scope(groups)
        self.assertEqual(sorted(scope), ["fw-core", "fw-host", "fw-protocol", "model-api", "peripherals", "test-tools"])
        self.assertEqual(sorted(c for g in scope.values() for c in g["crates"]), sorted([
            "sim-types", "sim-time", "sim-periph", "sim-regs-macro", "sim-iface", "sim-armv8m-bus",
            "sim-periph-stm32", "sim-periph-generic", "sim-svd", "sim-harness", "oracle-unicorn", "sim-l1-format",
            "sim-docs-tests", "fw-core", "fw-protocol", "fw-host"]))
        self.assertIn("sim-machine", groups["model-api"]["test_packages"])  # the model API's harness tests
        for name, g in groups.items():  # a group's crates and test packages are members of its own workspace
            own = crate_groups.workspace_members(REPO, g["workspace"])
            self.assertTrue(set(g["crates"]) | set(g["test_packages"] or []) <= set(own), name)
        for name, g in groups.items():
            if name not in scope:
                self.assertIsNone(g["test_packages"], name)
        for g in scope.values():
            self.assertTrue(set(g["crates"]) <= set(g["test_packages"]))
            self.assertTrue(set(g["test_packages"]) <= set(members))


class RealRunTest(unittest.TestCase):
    """One end-to-end `mutants.py` run with the real cargo-mutants on RUSTFX (rule G131a); the other [Rust] rules are
    observed on it. The run happens in the first test that needs it, so its time counts against this class's limit."""
    TIME_LIMIT_SECONDS = 300.0
    state = None

    @classmethod
    def tearDownClass(cls):
        if cls.state is not None:
            cls.state["tmp"].cleanup()
            cls.state = None

    def run_once(self):
        cls = type(self)
        if cls.state is not None:
            return cls.state
        tmp = tempfile.TemporaryDirectory()
        repo = make_item(pathlib.Path(tmp.name))
        listed = mutants.keyed(self.list_real(repo), lambda p: (repo / p).read_text())
        before = tree_state(repo)
        started = time.monotonic()
        code, out, err = run_main(repo, "--base", "start")
        cls.state = {"tmp": tmp, "repo": repo, "code": code, "out": out, "err": err, "before": before,
                     "after": tree_state(repo), "listed": listed,
                     "seconds": time.monotonic() - started,
                     "result": json.loads(next((repo / mutants.OUT).glob("*.json")).read_text())}
        return cls.state

    @staticmethod
    def list_real(repo):
        diff = repo.parent / "item.diff"
        diff.write_text(git(repo, "diff", "start...HEAD"))
        group = crate_groups.read(repo)["peripherals"]
        argv = mutants.tool_argv(group, diff, None, None, list_only=True)
        return json.loads(subprocess.run(argv, cwd=repo, capture_output=True, text=True, check=True).stdout)

    def outcome(self, function, original=None, replacement=None):
        s = self.run_once()
        return [m for m in s["result"]["mutants"] if m["function"] == function
                and (original is None or m["original"] == original)
                and (replacement is None or m["replacement"] == replacement)]

    def test_G131a_one_real_run(self):
        s = self.run_once()
        self.assertEqual(s["code"], 0, s["err"])
        self.assertFalse(s["result"]["sampled"])
        self.assertEqual(s["result"]["tested"], s["result"]["listed"])
        self.assertTrue(s["out"][-1].startswith(f"{s['result']['tested']} mutants: "))

    def test_G118_only_changed_functions_are_mutated(self):
        s = self.run_once()
        functions = {m["function"] for m in s["result"]["mutants"]}
        self.assertEqual(functions, {"triple", "clamp", "count_to", "is_even"})
        self.assertNotIn("untouched", {m["function"] for m in s["listed"]})

    def test_G119_killed_only_by_the_board_test(self):
        (zero,) = self.outcome("clamp", replacement="0")
        self.assertEqual(zero["outcome"], "caught")

    def test_G120_endless_loop_times_out(self):
        (endless,) = self.outcome("count_to", original="+=", replacement="*=")
        self.assertEqual(endless["outcome"], "timeout")
        self.assertGreaterEqual(self.run_once()["seconds"], 20.0)  # the tool's minimum timeout

    def test_G121_key_survives_lines_inserted_above(self):
        s = self.run_once()
        with tempfile.TemporaryDirectory() as d:
            repo = make_item(pathlib.Path(d))
            lib = repo / "fx-periph/src/lib.rs"
            lib.write_text(lib.read_text().replace("/// Three times", "// inserted\n// lines\n\n/// Three times", 1))
            commit_all(repo, "lines above")
            moved = mutants.keyed(self.list_real(repo), lambda p: (repo / p).read_text())
        self.assertEqual([m["key"] for m in moved], [m["key"] for m in s["listed"]])
        self.assertNotEqual([m["line"] for m in moved], [m["line"] for m in s["listed"]])

    def test_G123_survivor_listed(self):
        s = self.run_once()
        survivors = [m for m in s["result"]["mutants"] if m["outcome"] == "survived"]
        self.assertTrue(survivors)
        for m in survivors:
            self.assertRegex(m["key"], KEY)
            self.assertTrue(any(l.startswith(f"survived {m['key']} {m['function']} ") for l in s["out"]))

    def test_G126_source_tree_unchanged(self):
        s = self.run_once()
        self.assertTrue(self.outcome("triple"))
        self.assertTrue(all(m["outcome"] == "caught" for m in self.outcome("triple")))  # each wrote the regression file
        self.assertEqual(s["after"], s["before"])
        self.assertEqual(s["after"][1], "")
        self.assertEqual(scratch_dirs(s["repo"]), [])


if __name__ == "__main__":
    unittest.main()
