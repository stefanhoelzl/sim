"""Tests of `./x plan-check` (plancheck.py): the pure checks on plan text and a tree, and the command on a temporary
git repository."""
import contextlib, io, pathlib, subprocess, tempfile, unittest

import plancheck

PART = """## Part 1: drop the anchors
Files: `crates/a/src/lib.rs`, `crates/b/`
Removes: `Anchors`
Tests:
- `a_restore_keeps_the_time`: the rule
"""
DEVIATIONS = """## Deviations
- **`DV1-old-anchors`**: what differs, why, how it goes, removed by phase 2.
"""


def run(plan, tree, *more):
    return plancheck.check([("plan.md", plan), *more], tree)[0]


class PartFieldsTest(unittest.TestCase):
    def test_a_complete_part_has_no_finding(self):
        self.assertEqual(run(PART, {}), [])

    def test_a_part_without_files_is_a_finding(self):
        out = run("## Part 1: x\nTests:\n- `t`: r\n", {})
        self.assertEqual(out, ["plan.md:1: Part 1: x: no `Files:` field with a file"])

    def test_a_part_without_tests_is_a_finding(self):
        out = run("## Part 1: x\nFiles: `a.rs`\n", {})
        self.assertEqual(out, ["plan.md:1: Part 1: x: no `Tests:` field with a test, or `none` with its reason"])

    def test_tests_none_needs_a_reason(self):
        self.assertEqual(run("## Part 1: x\nFiles: `a.md`\nTests: none, docs only\n", {}), [])
        self.assertEqual(len(run("## Part 1: x\nFiles: `a.md`\nTests: none\n", {})), 1)

    def test_a_field_ends_at_a_blank_line(self):
        plan = "## Part 1: x\nFiles: `a.rs`\nTests:\n\n- `t`: not a test of the field\n"
        self.assertEqual(len(run(plan, {})), 1)

    def test_a_subsection_belongs_to_its_part_and_a_sibling_ends_it(self):
        plan = "# Phase 1\n## Part 1: x\n### Build\ntext\n## Part 2: y\nFiles: `a.rs`\nTests: none, no code\n"
        self.assertEqual(run(plan, {}), ["plan.md:2: Part 1: x: no `Files:` field with a file",
                                         "plan.md:2: Part 1: x: no `Tests:` field with a test, or `none` with its "
                                         "reason"])


class RemovalTest(unittest.TestCase):
    def test_a_user_outside_the_files_is_a_finding(self):
        out = run(PART, {"crates/c/src/lib.rs": "use a::Anchors;\n"})
        self.assertEqual(out, ["plan.md:1: Part 1: drop the anchors: `crates/c/src/lib.rs` names `Anchors`, which the "
                               "part removes, and is in no `Files:` up to it"])

    def test_users_in_a_listed_file_or_directory_are_covered(self):
        tree = {"crates/a/src/lib.rs": "pub struct Anchors;", "crates/b/src/x.rs": "Anchors"}
        self.assertEqual(run(PART, tree), [])

    def test_a_glob_covers_its_matches(self):
        plan = PART.replace("`crates/b/`", "`crates/*/README.md`")
        self.assertEqual(run(plan, {"crates/q/README.md": "the `Anchors`"}), [])

    def test_only_whole_words_count(self):
        self.assertEqual(run(PART, {"x.rs": "AnchorsTable anchors MyAnchors"}), [])

    def test_a_function_matches_without_its_parentheses(self):
        plan = PART.replace("`Anchors`", "`old_fn()`")
        self.assertEqual(len(run(plan, {"x.rs": "old_fn(1)"})), 1)

    def test_an_earlier_part_covers_a_later_removal_but_not_the_reverse(self):
        first = "## Part 1: a\nFiles: `x.rs`\nTests: none, moves only\n"
        second = "## Part 2: b\nFiles: `y.rs`\nRemoves: `Old`\nTests: none, removal only\n"
        self.assertEqual(run(first + second, {"x.rs": "Old"}), [])
        self.assertEqual(len(run(second.replace("Part 2", "Part 0") + first, {"x.rs": "Old"})), 1)

    def test_the_failed_approaches_file_keeps_old_names(self):
        self.assertEqual(run(PART, {"FAILED_APPROACHES.md": "Anchors"}), [])

    def test_fixtures_process_text_and_the_tool_keep_old_names(self):
        kept = {"tools/gate/testdata/docs/real/x.md": "Anchors", "testdata/w.txt": "Anchors",
                "specs/process/README.md": "Anchors", "tools/plan/test_plancheck.py": "Anchors"}
        self.assertEqual(run(PART, kept), [])

    def test_a_name_like_a_kept_directory_is_searched(self):
        self.assertEqual(len(run(PART, {"crates/a/mytestdata/x.rs": "Anchors", "specs/processes.md": "Anchors"})), 2)


class DeviationTest(unittest.TestCase):
    def test_an_id_with_its_entry_has_no_finding(self):
        self.assertEqual(run(PART + DEVIATIONS, {"a.rs": "// DV1-old-anchors: kept"}), [])

    def test_an_id_in_the_tree_without_an_entry_is_a_finding(self):
        out = run(PART, {"crates/a/src/x.rs": "a\n// see DV3-image-seams\n"})
        self.assertEqual(out, ["crates/a/src/x.rs:2: deviation `DV3-image-seams` has no entry in the plan's section "
                               "`Deviations`"])

    def test_example_ids_in_kept_files_are_no_finding(self):
        kept = {"specs/process/README.md": "`DV2-hidden-now`", "tools/plan/test_plancheck.py": "DV1-x",
                "FAILED_APPROACHES.md": "DV1-y", "tools/docs/testdata/a.md": "DV1-z"}
        self.assertEqual(run(PART, kept), [])

    def test_an_id_in_the_plan_without_an_entry_is_a_finding(self):
        self.assertEqual(len(run(PART + "Uses `DV2-hidden-now`.\n", {})), 1)

    def test_an_entry_in_another_plan_file_counts(self):
        out = run(PART + "Uses `DV1-old-anchors`.\n", {}, ("subplan-A.md", DEVIATIONS))
        self.assertEqual(out, [])

    def test_a_second_entry_is_a_finding(self):
        out = run(PART + DEVIATIONS, {}, ("subplan-A.md", DEVIATIONS))
        self.assertEqual(out, ["subplan-A.md:2: deviation `DV1-old-anchors` has a second entry (first at plan.md:7)"])

    def test_a_section_heading_may_go_on_after_its_name(self):
        plan = PART + "Uses `DV1-old-anchors`.\n" + DEVIATIONS.replace("Deviations", "Deviations (phase 1)")
        self.assertEqual(run(plan, {}), [])

    def test_an_entry_outside_the_section_or_indented_is_no_entry(self):
        plan = PART + "## Notes\n- **`DV1-x`**: no\n" + "## Deviations\n  - **`DV1-y`**: nested\n"
        self.assertEqual(len(run(plan, {})), 2)


class CommandTest(unittest.TestCase):
    def setUp(self):
        self.dir = pathlib.Path(tempfile.mkdtemp())
        self.addCleanup(subprocess.run, ["rm", "-rf", str(self.dir)], check=True)
        subprocess.run(["git", "init", "-q", str(self.dir)], check=True)
        (self.dir / "lib.rs").write_text("pub struct Anchors;\n")
        (self.dir / "blob.bin").write_bytes(b"Anchors\0")
        (self.dir / "untracked.rs").write_text("Anchors")
        subprocess.run(["git", "-C", str(self.dir), "add", "lib.rs", "blob.bin"], check=True)
        self.plan = self.dir / "plan.md"

    def main(self, *argv):
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = plancheck.main(list(argv), self.dir)
        return code, out.getvalue(), err.getvalue()

    def test_a_clean_plan_passes_with_a_summary(self):
        self.plan.write_text(PART.replace("`crates/a/src/lib.rs`", "`lib.rs`") + DEVIATIONS)
        self.assertEqual(self.main(str(self.plan)), (0, "plan-check: ok, 1 parts, 1 deviations\n", ""))

    def test_findings_come_from_tracked_text_files_only(self):
        self.plan.write_text(PART)
        code, out, _ = self.main(str(self.plan))
        self.assertEqual((code, out.count("\n")), (1, 1))
        self.assertIn("`lib.rs` names `Anchors`", out)

    def test_a_missing_plan_is_one_line_on_stderr(self):
        code, out, err = self.main(str(self.dir / "nope.md"))
        self.assertEqual((code, out, err.count("\n")), (1, "", 1))
        self.assertTrue(err.startswith("plan-check: "))

    def test_no_argument_prints_the_usage(self):
        self.assertEqual(self.main(), (1, "", "plan-check: usage: ./x plan-check PLAN...\n"))

    def test_a_directory_that_is_no_repository_is_one_line_on_stderr(self):
        self.plan.write_text(PART)
        bare = tempfile.mkdtemp()
        self.addCleanup(subprocess.run, ["rm", "-rf", bare], check=True)
        self.dir = pathlib.Path(bare)
        code, out, err = self.main(str(self.plan))
        self.assertEqual((code, out, err.count("\n")), (1, "", 1))
        self.assertTrue(err.startswith("plan-check: git ls-files: "))


if __name__ == "__main__":
    unittest.main()
