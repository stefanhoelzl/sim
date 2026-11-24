"""The oracle check of the gate (feature 3, task 5; specs/planned/process-tooling/gate-tiers.md, "The checks by tier",
row "oracle tests unchanged"; specs/planned/rebuild/process-howto.md, "The gate (feature 3)").

The interface these tests fix, built against by the implementer:

`tools/gate/oracle.py`:
- `parse_plan(text)`: the `Oracle tests:` lines of the Markdown TEXT, in file order, as a list of `(line, commit,
  paths)` tuples (a named tuple is fine): `line` the 1-based line number, `commit` the first word after the colon,
  `paths` a tuple of the other words. A line counts when, after its indentation and an optional list marker (`-`,
  `*`, or `+`), it starts with `Oracle tests:` outside a code span; a word in backticks counts without them. Lines
  inside a fenced code block (``` or ~~~) and a line where `Oracle tests:` lies in a code span or after other text
  don't count, so an example in a how-to isn't a line. A milestone's file lists its plans the same way, in lines
  `Plan: <path>`.
- `check(root, plans, base, tier)`: the list of failures, each one line, empty when the check passes. `root` is the
  repository (a path); `plans` the repository-relative plan files (`--plan`), read from the worktree; `base` the
  commit of the run's base; `tier` one of `task`, `feature`, `milestone`.
  - For each line of each plan: every path is unchanged from the line's commit to the tree under test, the worktree
    included (a `git diff <commit> -- <paths>` with nothing in it: commits after it, staged and unstaged edits,
    deletions). A failure names the line as `<plan>:<line>` and every changed path (a path may be a directory; the
    failure names the changed files under it), and no unchanged path.
  - A commit git doesn't know, a path the line's commit doesn't hold, and a line without a path are failures that
    name the line and the commit or path.
  - At the task tier, no commit of `<base>..HEAD` changes a plan file; a failure names the plan. The feature and
    milestone tiers don't check this, since a feature's range holds the lead's plan updates.
  - At the milestone tier, `plans` are the milestone's files (`--plan MILESTONE_FILE`, R58), and the plans checked
    are those they list in `Plan:` lines. A milestone file without a `Plan:` line (code spans and code blocks don't
    count), such as a feature plan given by mistake, is the failure `no plans in <milestone file>`.
  - A plan file that doesn't exist is a failure naming it.
  - A plan without an `Oracle tests:` line (code spans and code blocks don't count) is the failure
    `no oracle tests in <plan>` (R58), at every tier; at the milestone tier, for each listed plan without one.

Tests run on temporary git repositories; the plans and tests are fixture text written there.
"""
import importlib, pathlib, subprocess, tempfile, unittest

FENCE = "```"


def git(cwd, *args):
    return subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@x", "-c", "commit.gpgsign=false", *args],
                          cwd=cwd, check=True, capture_output=True, text=True, timeout=60).stdout.strip()


class ParseTest(unittest.TestCase):
    def setUp(self):
        self.oracle = importlib.import_module("oracle")

    def parse(self, text):
        return [(n, c, tuple(p)) for n, c, p in self.oracle.parse_plan(text)]

    def test_a_line_gives_its_number_commit_and_paths(self):
        text = "# Plan\n\nOracle tests: abc1234 tools/a.py tools/b/\n"
        self.assertEqual(self.parse(text), [(3, "abc1234", ("tools/a.py", "tools/b/"))])

    def test_a_list_item_and_words_in_backticks(self):
        text = "- Oracle tests: `abc1234` `tools/a.py`\n  * Oracle tests: def5678 b.py\n+ Oracle tests: 0123abc c.py\n"
        self.assertEqual(self.parse(text), [(1, "abc1234", ("tools/a.py",)), (2, "def5678", ("b.py",)),
                                            (3, "0123abc", ("c.py",))])

    def test_a_code_span_is_no_line(self):
        text = "Per task, one line `Oracle tests: <commit> <path> ...`.\n`Oracle tests: abc1234 a.py`\n"
        self.assertEqual(self.parse(text), [])

    def test_text_before_it_is_no_line(self):
        self.assertEqual(self.parse("The Oracle tests: abc1234 a.py\n"), [])

    def test_a_fenced_block_is_no_line(self):
        text = (f"{FENCE}text\nOracle tests: abc1234 a.py\n{FENCE}\n~~~\nOracle tests: abc1234 b.py\n~~~\n"
                "Oracle tests: def5678 c.py\n")
        self.assertEqual(self.parse(text), [(7, "def5678", ("c.py",))])

    def test_several_lines_in_file_order(self):
        text = "Oracle tests: aaa1111 a.py\n\n## Task 2\nOracle tests: bbb2222 b.py c.py\n"
        self.assertEqual(self.parse(text), [(1, "aaa1111", ("a.py",)), (4, "bbb2222", ("b.py", "c.py"))])


class CheckTest(unittest.TestCase):
    """A repository: the oracle tests committed (self.tests), then the plan naming them (self.base, the task's base),
    then the task's commits."""

    PLAN = "specs/planned/m/f.md"

    def setUp(self):
        self.oracle = importlib.import_module("oracle")
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = pathlib.Path(tmp.name)
        git(self.root, "init", "-q", "-b", "main")
        self.write("src.rs", "fn a() {}\n")
        self.write("tools/t/test_a.py", "a\n")
        self.write("tools/t/test_b.py", "b\n")
        self.write("tools/u/test_c.py", "c\n")
        self.tests = self.commit("tests")
        self.plan_text = (f"# Feature\n\n## Task 1\nOracle tests: {self.tests} tools/t/test_a.py tools/t/test_b.py\n\n"
                          f"## Task 2\nOracle tests: {self.tests} tools/u/\n")
        self.write(self.PLAN, self.plan_text)
        self.write("specs/planned/m/milestone.md", f"# Milestone\n\nPlan: {self.PLAN}\n")
        self.base = self.commit("plan")

    def write(self, path, text):
        (self.root / path).parent.mkdir(parents=True, exist_ok=True)
        (self.root / path).write_text(text)

    def commit(self, message):
        git(self.root, "add", "-A")
        git(self.root, "commit", "-q", "--allow-empty", "-m", message)
        return git(self.root, "rev-parse", "HEAD")

    def check(self, tier="task", plans=None):
        return self.oracle.check(self.root, [self.PLAN] if plans is None else plans, self.base, tier)

    def assert_one_failure(self, failures, *needles, absent=()):
        self.assertEqual(len(failures), 1, failures)
        self.assertEqual(len(failures[0].splitlines()), 1, failures[0])
        for needle in needles:
            self.assertIn(needle, failures[0])
        for name in absent:
            self.assertNotIn(name, failures[0])

    def test_unchanged_oracle_tests_pass_at_every_tier(self):
        self.write("src.rs", "fn b() {}\n")
        self.commit("the implementation")
        self.assertEqual(self.check("task"), [])
        self.assertEqual(self.check("feature"), [])
        self.assertEqual(self.check("milestone", ["specs/planned/m/milestone.md"]), [])

    def test_a_committed_change_fails_naming_the_line_and_the_path(self):
        self.write("tools/t/test_a.py", "weakened\n")
        self.commit("weaken")
        self.assert_one_failure(self.check(), f"{self.PLAN}:4", "tools/t/test_a.py", absent=["test_b.py"])

    def test_an_uncommitted_change_fails(self):
        self.write("tools/t/test_b.py", "weakened\n")
        self.assert_one_failure(self.check(), f"{self.PLAN}:4", "tools/t/test_b.py", absent=["test_a.py"])

    def test_a_deletion_fails(self):
        (self.root / "tools/t/test_a.py").unlink()
        self.assert_one_failure(self.check(), f"{self.PLAN}:4", "tools/t/test_a.py")

    def test_a_change_under_a_directory_names_the_file(self):
        self.write("tools/u/test_c.py", "weakened\n")
        self.commit("weaken")
        self.assert_one_failure(self.check(), f"{self.PLAN}:7", "tools/u/test_c.py")

    def test_the_feature_tier_checks_every_line(self):
        self.write("tools/u/test_c.py", "weakened\n")
        self.commit("weaken")
        self.assert_one_failure(self.check("feature"), f"{self.PLAN}:7", "tools/u/test_c.py")

    def test_an_unknown_commit_fails_naming_it(self):
        unknown = "0123456789abcdef0123456789abcdef01234567"
        self.write(self.PLAN, self.plan_text.replace(f"{self.tests} tools/u/", f"{unknown} tools/u/"))
        self.base = self.commit("plan with an unknown commit")
        self.assert_one_failure(self.check(), f"{self.PLAN}:7", unknown)

    def test_a_path_the_commit_doesnt_hold_fails_naming_it(self):
        self.write(self.PLAN, self.plan_text.replace("tools/u/", "tools/u/test_gone.py"))
        self.base = self.commit("plan with a typo")
        self.assert_one_failure(self.check(), f"{self.PLAN}:7", "tools/u/test_gone.py")

    def test_a_line_without_a_path_fails(self):
        self.write(self.PLAN, self.plan_text.replace(f"{self.tests} tools/u/", self.tests))
        self.base = self.commit("plan without a path")
        self.assert_one_failure(self.check(), f"{self.PLAN}:7")

    def test_the_task_tier_fails_a_plan_changed_in_its_range(self):
        self.write(self.PLAN, self.plan_text + "\nA note.\n")
        self.commit("the task edits the plan")
        failures = self.check("task")
        self.assertEqual(len(failures), 1, failures)
        self.assertIn(self.PLAN, failures[0])

    def test_the_feature_tier_allows_plan_changes_in_its_range(self):
        self.write(self.PLAN, self.plan_text + "\nA note.\n")
        self.commit("the lead edits the plan")
        self.assertEqual(self.check("feature"), [])

    def test_the_milestone_tier_checks_the_plans_its_file_lists(self):
        self.write("specs/planned/m/other.md", f"Oracle tests: {self.tests} src.rs\n")
        self.commit("a plan the milestone doesn't list")
        self.write("src.rs", "fn b() {}\n")
        self.write("tools/t/test_a.py", "weakened\n")
        self.commit("weaken")
        self.assert_one_failure(self.check("milestone", ["specs/planned/m/milestone.md"]), f"{self.PLAN}:4",
                                "tools/t/test_a.py", absent=["src.rs"])

    def test_the_milestone_tier_allows_plan_changes_in_the_range(self):
        self.write(self.PLAN, self.plan_text + "\nA note.\n")
        self.commit("the lead edits the plan")
        self.assertEqual(self.check("milestone", ["specs/planned/m/milestone.md"]), [])

    def test_a_missing_plan_fails_naming_it(self):
        self.assert_one_failure(self.check(plans=["specs/planned/m/gone.md"]), "specs/planned/m/gone.md")

    def test_a_plan_without_an_oracle_tests_line_fails_at_every_tier(self):
        self.write(self.PLAN, f"# Feature\n\nPer task, one line `Oracle tests: {self.tests} src.rs`.\n\n"
                              f"{FENCE}text\nOracle tests: {self.tests} src.rs\n{FENCE}\n")
        self.base = self.commit("a plan with examples only")
        for tier, plans in (("task", None), ("feature", None), ("milestone", ["specs/planned/m/milestone.md"])):
            with self.subTest(tier=tier):
                failures = self.check(tier, plans)
                self.assertEqual(failures, [f"no oracle tests in {self.PLAN}"])

    def test_the_milestone_tier_fails_each_listed_plan_without_a_line(self):
        self.write("specs/planned/m/empty.md", "# Feature\n\nNo tests yet.\n")
        self.write("specs/planned/m/milestone.md", f"# Milestone\n\nPlan: {self.PLAN}\nPlan: specs/planned/m/empty.md\n")
        self.commit("a second plan without a line")
        self.assertEqual(self.check("milestone", ["specs/planned/m/milestone.md"]),
                         ["no oracle tests in specs/planned/m/empty.md"])

    def test_a_milestone_file_without_plan_lines_fails(self):
        """A feature plan given as the milestone file by mistake names no plans, so it can't pass as 0 lines."""
        self.write("specs/planned/m/milestone.md", f"# Milestone\n\nPer feature, one line `Plan: {self.PLAN}`.\n")
        self.commit("a milestone file without plans")
        for milestone in ("specs/planned/m/milestone.md", self.PLAN):
            with self.subTest(milestone=milestone):
                self.assertEqual(self.check("milestone", [milestone]), [f"no plans in {milestone}"])

    def test_a_line_in_a_code_block_of_the_plan_isnt_checked(self):
        self.write(self.PLAN, self.plan_text + f"\n{FENCE}text\nOracle tests: {self.tests} src.rs\n{FENCE}\n")
        self.base = self.commit("an example in the plan")
        self.write("src.rs", "fn b() {}\n")
        self.commit("the implementation")
        self.assertEqual(self.check(), [])


if __name__ == "__main__":
    unittest.main()
