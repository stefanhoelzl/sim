"""Tests of the gate stage `docs` (tools/gate/docs.py): rules D1-D68 of the old spec-A-docs-tooling.md "Test plan"
(commit 922dd838), one test per rule, named after it; the rules of the legacy checks (the symbol check, the `Crates:`
line, the rust examples) are in legacy/tools/gate/test_docs_legacy.py. The behavior rules run on small texts or on
temporary git repositories; the real-data rules (R) on the fixtures of testdata/docs/ (testdata/SOURCES.txt): REAL
(real/, real-paths.txt) and ALLON (allon.vale.ini)."""
import os, pathlib, re, subprocess, tempfile, time, unittest
from unittest import mock

import docs
from docs_testlib import REPO, git

DATA = pathlib.Path(__file__).resolve().parent / "testdata/docs"
REAL = DATA / "real"
ALLON = (DATA / "allon.vale.ini").read_text()
ITEM_SUBJECT = re.compile(r"^A-docs-checks step 1[ :]")
ON = "[{docs/**/*.md,specs/**/*.md,crates/*/README.md,crates/*/spec/**/*.md}]\nBasedOnStyles = Google, Sim\n"
OFF = "[{docs/**/*.md,specs/**/*.md,crates/*/README.md,crates/*/spec/**/*.md}]\nBasedOnStyles =\n"
FENCE = "`" * 3
LOG = "target/gate-logs/09-docs.log"  # the log the details of these tests name


def run(files, vale=ON, paths=()):
    """docs.check over FILES ({path: text}; the docs files among them are checked, every one is a path of the tree)."""
    texts = {p: t for p, t in files.items() if docs.is_docs_file(p)}
    tree = docs.Tree([*files, *paths], texts, lambda p: files.get(p))
    return docs.check(tree, docs.Switch(vale))


def findings(*args, **kwargs):
    return run(*args, **kwargs).findings


def real_tree():
    texts = {}
    for path in (REAL.rglob("*")):
        rel = str(path.relative_to(REAL))
        if path.is_file() and docs.is_docs_file(rel):
            texts[rel] = path.read_text()
    paths = (DATA / "real-paths.txt").read_text().splitlines()
    return docs.Tree(paths, texts, lambda p: (REAL / p).read_text() if (REAL / p).is_file() else None)


def real_check(vale=ALLON, only=None):
    tree = real_tree()
    if only is not None:
        tree.texts = {p: t for p, t in tree.texts.items() if docs.matches_any(p, only)}
    return docs.check(tree, docs.Switch(vale))


ALWAYS = ("not allowed in a diagram", " of .vale.ini match")


def switched(found):
    """The findings of the checks that follow the switch (README, links), not those of the checks that apply
    to every docs file (ALWAYS, the sections of .vale.ini included)."""
    return [f for f in found if not any(a in f for a in ALWAYS)]


def item_commit():
    """The last commit of this item (A-docs-checks step 1) in this repository's history."""
    lines = git(REPO, "log", "--format=%H %s", "HEAD").splitlines()
    mine = [line.split(" ", 1)[0] for line in lines if ITEM_SUBJECT.match(line.split(" ", 1)[1])]
    assert mine, f"no commit with the subject prefix {ITEM_SUBJECT.pattern!r}"
    return mine[0]


class Repo:
    """A temporary git repository (branch main, tagged `start`); origin/main points at its first commit."""

    def __init__(self, case, files):
        tmp = tempfile.TemporaryDirectory()
        case.addCleanup(tmp.cleanup)
        self.root = pathlib.Path(tmp.name) / "repo"
        self.root.mkdir()
        git(self.root, "init", "-q", "-b", "main")
        self.write(files)
        self.commit("start")
        git(self.root, "tag", "start")
        git(self.root, "update-ref", "refs/remotes/origin/main", "HEAD")

    def write(self, files):
        for path, text in files.items():
            p = self.root / path
            if text is None:
                p.unlink()
                continue
            p.parent.mkdir(parents=True, exist_ok=True)
            p.write_text(text)

    def commit(self, message="change"):
        git(self.root, "add", "-A")
        git(self.root, "commit", "-q", "--allow-empty", "-m", message)

    def check(self):
        return docs.docs_check(str(self.root), docs.KINDS, LOG)


# ---------------------------------------------------------------- scope and switch

class ScopeTest(unittest.TestCase):
    def test_D1_docs_files_are_a_positive_list(self):
        outside = ["specs/other/a.md", "specs/backlog/a.md", "specs/hardware/a.md", "specs/hardware/a/b.md", "sources/a.md",
                   "tools/gate/testdata/a.md", "FAILED_APPROACHES.md", "legacy/bench/x.md", "CLAUDE.md"]
        inside = ["docs/a.md", "specs/glossary.md", ".claude/skills/s/SKILL.md", "AGENTS.md"]
        self.assertEqual([p for p in outside + inside if docs.is_docs_file(p)], inside)

    def test_D2_crate_rustdoc_markdown_in_scope(self):
        self.assertEqual([p for p in ["crates/x/README.md", "crates/x/src/m.md", "crates/x/notes.md"]
                          if docs.is_docs_file(p)], ["crates/x/README.md", "crates/x/src/m.md"])

    def test_D3_switch_from_vale_ini(self):
        vale = "[{docs/**/*.md,crates/x/**}]\nBasedOnStyles = Google, Sim\n\n[{specs/planned/**,crates/y/**}]\nBasedOnStyles =\n"
        switch = docs.Switch(vale)
        self.assertTrue(switch.on("docs/a.md"))
        self.assertTrue(switch.on("docs/guides/b.md"))
        self.assertFalse(switch.on("specs/planned/a.md"))
        broken = {"docs/README.md": "[a](a.md)\n", "docs/a.md": "ok\n", "crates/x/README.md": "[x](gone.md)\n", "crates/y/README.md": "[x](gone.md)\n"}
        self.assertEqual(findings(broken, vale=vale), ["crates/x/README.md:1: link gone.md: no such file"])

    def test_D3a_links_in_docs_and_specs_are_checked_whatever_the_switch(self):
        vale = "[{docs/**/*.md,specs/**/*.md}]\nBasedOnStyles =\n"
        self.assertEqual(findings({"docs/a.md": "[x](gone.md)\n", "specs/planned/b.md": "[x](gone.md)\n", "specs/c.md": "[x](gone.md)\n"}, vale=vale),
                         ["docs/a.md:1: link gone.md: no such file", "specs/c.md:1: link gone.md: no such file",
                          "specs/planned/b.md:1: link gone.md: no such file"])

    def test_every_firmware_markdown_file_joins_the_links_and_vale_only(self):
        """Every Markdown file under hardware/fw/ (gate statements 9 and 12), the firmware's README, fw-lib's, and a page
        beside them: its links resolve and Vale reads it. No other file under hardware/ is a docs file."""
        paths = ["hardware/fw/README.md", "hardware/fw/protocol/fw-lib/README.md", "hardware/fw/probe/fw-core/notes.md",
                 "hardware/fw/protocol/fw-lib/src/README.txt", "hardware/README.md"]
        self.assertEqual([p for p in paths if docs.is_docs_file(p)],
                         ["hardware/fw/README.md", "hardware/fw/protocol/fw-lib/README.md",
                          "hardware/fw/probe/fw-core/notes.md"])
        readme = "# Firmware\n\nCrates: `fw-core`, `no-such-crate`\n\nUses `NoSuchType` and `no_such_fn()`.\n\n[x](gone.md)\n"
        vale = "[hardware/fw/**/*.md]\nBasedOnStyles = Google, Sim\n"
        for path in ("hardware/fw/README.md", "hardware/fw/protocol/fw-lib/README.md", "hardware/fw/probe/fw-core/notes.md"):
            for switch in (vale, vale.replace("Google, Sim", "")):
                self.assertEqual(findings({path: readme}, vale=switch), [f"{path}:7: link gone.md: no such file"], switch)
            self.assertTrue(docs.Switch(ALLON).on(path), path)

    def test_D4a_switch_on_locally(self):
        repo = Repo(self, {".vale.ini": "[crates/*/README.md]\nBasedOnStyles =\n", "crates/x/README.md": "[x](gone.md)\n"})
        self.assertTrue(repo.check()[0])
        repo.write({".vale.ini": "[crates/*/README.md]\nBasedOnStyles = Google, Sim\n"})
        repo.commit()
        ok, _, log = repo.check()
        self.assertFalse(ok)
        self.assertIn("crates/x/README.md:1: link gone.md: no such file", log.splitlines())

    def test_D4b_local_settings_worktree_vs_clean_checkout(self):
        repo = Repo(self, {".vale.ini": "[crates/*/README.md]\nBasedOnStyles =\n", "crates/x/README.md": "[x](gone.md)\n"})
        repo.write({".vale.ini": "[crates/*/README.md]\nBasedOnStyles = Google, Sim\n"})  # uncommitted
        self.assertFalse(repo.check()[0], "the worktree's .vale.ini counts")
        clean = repo.root.parent / "clean"
        git(repo.root.parent, "clone", "-q", str(repo.root), str(clean))
        self.assertTrue(docs.docs_check(str(clean), docs.KINDS, LOG)[0], "a clean checkout has HEAD's")

    def test_D5_no_vale_ini_locally_or_on_main(self):
        files = {"docs/guides/a.md": f"[x](gone.md)\n\n{FENCE}text\n→\n{FENCE}\n"}
        out = findings(files, vale=None)
        self.assertEqual(out, ["docs/guides/a.md:4:1: U+2192 '→' not allowed in a diagram", "docs/guides/a.md:1: link gone.md: no such file"])
        repo = Repo(self, files)
        ok, _, log = repo.check()
        self.assertEqual(log.splitlines(), out)

    def test_D5a_initial_vale_ini(self):
        committed = git(REPO, "show", f"{item_commit()}:.vale.ini")
        sections = docs.ini_sections(committed)
        self.assertEqual(len(sections), 8)  # the rows of the sections table that are not "off"
        self.assertEqual([s.on for s in sections], [False] * 8)
        # ALLON has the same rows, all on (step 2 added the rules, step 4 made the globs exclusive: D73a, SettingsTest)
        self.assertEqual([s.on for s in docs.ini_sections(ALLON)], [True] * 10)
        switch = docs.Switch(committed)
        self.assertFalse(any(switch.on(p) for p in real_tree().texts))


    def test_D73b_every_docs_file_needs_exactly_one_section(self):
        vale = "[docs/**/*.md]\nBasedOnStyles =\n[{docs/a.md,specs/*.md}]\nBasedOnStyles =\n[formats]\nmdx = md\n"
        files = {".vale.ini": vale, "docs/a.md": "a\n", "docs/b.md": "b\n", "specs/c.md": "c\n",
                 "crates/x/src/d.md": "d\n", "specs/backlog/e.md": "not a docs file\n"}
        repo = Repo(self, files)
        ok, detail, log = repo.check()
        self.assertFalse(ok)
        self.assertEqual(log.splitlines(), ["crates/x/src/d.md: no section of .vale.ini matches it",
                                            "docs/a.md: 2 sections of .vale.ini match it: [docs/**/*.md], "
                                            "[{docs/a.md,specs/*.md}]"])
        self.assertIn("2 findings: crates/x/src/d.md: no section of .vale.ini matches it", detail)
        # the live tree's .vale.ini against every docs file of REAL (D73a has the rows): the one finding is
        # pilot-metrics.md, which the REAL snapshot still holds and which has since moved out of the tree
        tree = real_tree()
        moved = ["crates/sim-periph-stm32/spec/usart/pilot-metrics.md: no section of .vale.ini matches it"]
        self.assertEqual(docs.section_findings(tree.texts, docs.ini_sections((REPO / docs.VALE_INI).read_text())), moved)
        self.assertEqual(docs.section_findings(tree.texts, docs.ini_sections(ALLON)), moved)
        # no local .vale.ini: nothing to check (D5)
        repo.write({".vale.ini": None})
        self.assertTrue(repo.check()[0])


def switch_text(switch_on=(), off=()):
    return "".join([*(f"[{g}]\nBasedOnStyles = Google\n" for g in switch_on), *(f"[{g}]\nBasedOnStyles =\n" for g in off)])


# ---------------------------------------------------------------- README index

class ReadmeTest(unittest.TestCase):
    def test_D6_complete_readme_passes(self):
        self.assertEqual(findings({"docs/README.md": "- [a](a.md)\n- [b](b.md)\n- [sub](sub/README.md)\n",
                                   "docs/a.md": "a\n", "docs/b.md": "b\n", "docs/sub/README.md": "[c](c.md)\n",
                                   "docs/sub/c.md": "c\n"}), [])

    def test_D7_missing_readme(self):
        self.assertEqual(findings({"docs/README.md": "[g](guides/a.md)\n", "docs/guides/a.md": "a\n"}),
                         ["docs/guides: no README.md"])

    def test_D8_file_not_listed(self):
        self.assertEqual(findings({"docs/reference/README.md": "[x](x.md)\n", "docs/reference/x.md": "x\n",
                                   "docs/reference/cli.md": "c\n", "docs/README.md": "[r](reference/README.md)\n"}),
                         ["docs/reference/README.md: cli.md not listed"])

    def test_D9_entry_does_not_exist(self):
        self.assertEqual(findings({"docs/README.md": "One.\n\n- [gone](gone.md)\n"}),
                         ["docs/README.md:3: entry gone.md does not exist"])

    def test_D10_subdirectory_listed_by_any_link_into_it(self):
        self.assertEqual(findings({"crates/p/spec/README.md": "[flash](flash/spec.md)\n",
                                   "crates/p/spec/flash/README.md": "[s](spec.md) [t](tests.md)\n",
                                   "crates/p/spec/flash/spec.md": "s\n", "crates/p/spec/flash/tests.md": "t\n"}), [])

    def test_D11_plain_text_is_not_a_listing(self):
        self.assertEqual(findings({"specs/process/README.md": "See notes.md and `notes.md`.\n",
                                   "specs/process/notes.md": "b\n", "specs/README.md": "[p](process/README.md)\n"}),
                         ["specs/process/README.md: notes.md not listed"])

    def test_D12_non_markdown_files_not_required(self):
        self.assertEqual(findings({"crates/b/spec/ref/README.md": "[m](memory-map.md)\n",
                                   "crates/b/spec/ref/memory-map.md": "m\n", "crates/b/spec/ref/inventory.toml": "",
                                   "crates/b/spec/README.md": "[r](ref/README.md)\n"}), [])

    def test_D11a_wrapped_and_commented_entries(self):
        readme = ("- [the first\n  file](a.md)\n<!--\n- [b](b.md)\n-->\n- [c](c.md) <!-- [d](d.md) -->\n"
                  "- [a missing\n  one](gone.md)\n")
        files = {"docs/README.md": readme, **{f"docs/{n}.md": n + "\n" for n in "abcd"}}
        self.assertEqual(findings(files), ["docs/README.md:8: entry gone.md does not exist",
                                           "docs/README.md: b.md not listed", "docs/README.md: d.md not listed"])

    def test_D13_switched_off_dir_ignored(self):
        defects = {"crates/x/spec/README.md": "[gone](gone.md)\n", "crates/x/spec/a.md": "a\n", "crates/x/spec/guides/b.md": "b\n"}
        self.assertEqual(len(findings(defects)), 4)
        self.assertEqual(findings(defects, vale=OFF), [])
        self.assertEqual(findings(defects, vale=switch_text(["specs/**/*.md"], ["crates/**/spec/**/*.md"])), [])
        # a section of its own that is off, as every docs file needs one (D73b)
        self.assertEqual(findings(defects, vale=switch_text(["specs/**/*.md"])),
                         [f"{p}: no section of .vale.ini matches it" for p in sorted(defects)])

    def test_D14_todays_tree_all_switched_on(self):
        readme = [f for f in real_check().findings if " no README.md" in f or " not listed" in f or " entry " in f]
        self.assertEqual(sorted(f for f in readme if f.endswith("no README.md")),
                         sorted([f"{d}: no README.md" for d in ["crates/sim-board-stm32u585/spec/ref"]] +
                                [f"crates/sim-periph-stm32/spec/{p}: no README.md"
                                 for p in ["flash", "gpdma", "gpio", "icache", "pwr", "rcc", "tim", "usart"]]))
        cortex = [f for f in readme if f.startswith("crates/sim-cortex-m/spec/ref/README.md: ")]
        self.assertEqual(len(cortex), 8, cortex)
        self.assertEqual(sorted(f for f in readme if f.startswith("specs/process/")),
                         ["specs/process/README.md: benchmarking.md not listed",
                          "specs/process/README.md: writing-style.md not listed"])
        self.assertEqual(len(readme), 19, readme)

    def test_D15_rewritten_readmes_pass(self):
        vale = switch_text(["{specs/README.md,specs/architecture/README.md,docs/README.md,docs/reference/README.md}"])
        self.assertEqual(switched(real_check(vale=vale).findings), [])


# ---------------------------------------------------------------- diagram characters

def diagram(body, info="text", path="docs/a.md", vale=OFF):  # the diagram check ignores the switch (D22)
    return findings({path: f"# A\n\n{FENCE}{info}\n{body}\n{FENCE}\n"}, vale=vale)


class DiagramTest(unittest.TestCase):
    def test_D16_allowed_set_passes(self):
        ascii_ = "".join(map(chr, range(0x20, 0x7F)))
        self.assertEqual(diagram(f"{ascii_}\n─ │ ┌ ┐ └ ┘ ├ ┤ ┬ ┴ ┼\n► ◄ ▲ ▼"), [])

    def test_D17_other_character(self):
        text = "# A\n\n" + FENCE + "text\nline 4\n" + "x" * 11 + "→\n" + FENCE + "\n"
        self.assertEqual(findings({"docs/a.md": text}, vale=OFF), ["docs/a.md:5:12: U+2192 '→' not allowed in a diagram"])

    def test_D18_emoji(self):
        out = diagram("a \U0001F600")
        self.assertEqual(len(out), 1)
        self.assertIn("U+1F600", out[0])

    def test_D19_tab(self):
        self.assertEqual(diagram("a\tb"), ["docs/a.md:4:2: U+0009 '\t' not allowed in a diagram"])

    def test_D20_only_text_blocks(self):
        text = f"# A\n\nprose → here\n\n{FENCE}rust\nlet a = '→';\n{FENCE}\n\n~~~text\n→\n~~~\n"
        self.assertEqual(findings({"docs/a.md": text}, vale=OFF),
                         ["docs/a.md:10:1: U+2192 '→' not allowed in a diagram"])

    def test_D21_unclosed_block(self):
        self.assertEqual(findings({"docs/a.md": f"# A\n\n{FENCE}text\nok\n\n→ at the end\n"}, vale=OFF),
                         ["docs/a.md:6:1: U+2192 '→' not allowed in a diagram"])

    def test_D21a_fence_in_a_list_item(self):
        text = (f"# A\n\n- outer\n  - inner\n\n    {FENCE}text\n    a → b\n    {FENCE}\n\n  1. item\n     {FENCE}text\n"
                f"     →\n     {FENCE}\n\nOutside a list, an indented code block:\n\n    {FENCE}text\n    → no fence\n")
        self.assertEqual(findings({"docs/a.md": text}, vale=OFF), ["docs/a.md:7:7: U+2192 '→' not allowed in a diagram",
                                                                   "docs/a.md:12:6: U+2192 '→' not allowed in a diagram"])

    def test_D22_applies_to_switched_off_files(self):
        self.assertFalse(docs.Switch(OFF).on("docs/a.md"))
        self.assertEqual(diagram("→", vale=OFF), ["docs/a.md:4:1: U+2192 '→' not allowed in a diagram"])
        self.assertEqual(diagram("→", vale=None), ["docs/a.md:4:1: U+2192 '→' not allowed in a diagram"])

    def test_D23_todays_tree(self):
        tree = real_tree()
        blocks = sum(1 for t in tree.texts.values() for f in docs.parse(t).fences if docs.info_words(f.info)[:1] == ["text"])
        self.assertGreaterEqual(blocks, 43)
        self.assertEqual([f for f in real_check().findings if "not allowed in a diagram" in f], [])


# ---------------------------------------------------------------- links

class LinkTest(unittest.TestCase):
    def test_D24_file_and_heading_links_pass(self):
        self.assertEqual(findings({"docs/README.md": "[a](a.md) [b](b.md)\n",
                                   "docs/a.md": "# A\n\n[x](b.md#how-it-works), [y](#decisions)\n\n## Decisions\n",
                                   "docs/b.md": "# B\n\n## How it works\n"}), [])

    def test_D25_missing_file(self):
        self.assertEqual(findings({"docs/README.md": "[a](a.md)\n", "docs/a.md": "# A\n\n[x](gone.md)\n"}),
                         ["docs/a.md:3: link gone.md: no such file"])

    def test_D26_renamed_heading(self):
        self.assertEqual(findings({"docs/README.md": "[a](a.md) [b](b.md)\n", "docs/a.md": "[x](b.md#hybrid)\n",
                                   "docs/b.md": "# B\n\n## Hybrid execution\n"}),
                         ["docs/a.md:1: link b.md#hybrid: no heading '#hybrid' in b.md"])

    def test_D27_anchor_rules(self):
        text = "# T\n## `Tiering` and workers\n## Decisions\n## Decisions\n## Wait (WFI)\n"
        self.assertTrue({"tiering-and-workers", "decisions", "decisions-1", "wait-wfi"} <= docs.anchors(text))
        self.assertNotIn("decisions-2", docs.anchors(text))

    def test_D28_not_links(self):
        text = (f"# A\n\n`[x](gone.md)` and [web](https://x/y#z) and [m](mailto:a@b)\n\n{FENCE}\n[y](gone.md)\n{FENCE}\n")
        self.assertEqual(findings({"docs/README.md": "[a](a.md)\n", "docs/a.md": text}), [])

    def test_D28a_wrapped_link_text(self):
        text = ("# A\n\nSee [the hybrid\nexecution](b.md#hybrid) and [a\nlink to\nnothing](gone.md), `a [code\nspan](x.md)`\n"
                "and [ok](b.md).\n")
        self.assertEqual(findings({"docs/README.md": "[a](a.md) [b](b.md)\n", "docs/a.md": text,
                                   "docs/b.md": "# B\n\n## Execution\n"}),
                         ["docs/a.md:4: link b.md#hybrid: no heading '#hybrid' in b.md",
                          "docs/a.md:6: link gone.md: no such file"])

    def test_D28b_html_comments_are_no_links(self):
        text = "# A\n\n<!-- [x](gone.md)\n\n[y](gone.md) -->\nText <!-- [z](gone.md) --> and [w](gone.md).\n"
        self.assertEqual(findings({"docs/README.md": "[a](a.md)\n", "docs/a.md": text}),
                         ["docs/a.md:6: link gone.md: no such file"])

    def test_D29_heading_in_a_code_block(self):
        text = f"# A\n\n{FENCE}\n## Fake\n{FENCE}\n\n[x](#fake)\n"
        self.assertEqual(findings({"docs/README.md": "[a](a.md)\n", "docs/a.md": text}),
                         ["docs/a.md:7: link #fake: no heading '#fake' in a.md"])

    def test_D30_directory_target(self):
        files = {"docs/README.md": "[a](a.md) [s](sub/README.md)\n", "docs/a.md": "[d](sub/)\n",
                 "docs/sub/README.md": "[b](b.md)\n", "docs/sub/b.md": "b\n"}
        self.assertEqual(findings(files), [])

    def test_D31_rewritten_examples(self):
        vale = switch_text(["{specs/architecture/threading.md,crates/sim-ir/README.md}"])
        out = [f for f in real_check(vale=vale).findings if " link " in f]
        self.assertEqual(out, [])
        self.assertIn("(execution.md#", (REAL / "specs/architecture/threading.md").read_text())  # was #hybrid at 5ab7fdef


class LinkScopeTest(unittest.TestCase):
    """The link check's scope (specs/planned/process-tooling/cleanup.md, Q5 (a), D2): every Markdown file `LINK_GLOBS`
    matches has its links checked, docs file or not, such as the backlog (specs/backlog/) and specs/hardware/**; those
    that aren't docs files stay out of the README, section, diagram, length, and Vale checks."""

    VALE = "[{docs/**/*.md,specs/**/*.md}]\nBasedOnStyles = Google, Sim\n"  # its glob switches on the non-docs files too
    DOCS = {"specs/README.md": "# Specs\n\n- [glossary](glossary.md)\n", "specs/glossary.md": "# Glossary\n\n## Hybrid\n"}
    LONG = "line\n" * 401
    DIAGRAM = f"{FENCE}text\n→\n{FENCE}\n"

    def repo(self, files):
        return Repo(self, {".vale.ini": self.VALE, **self.DOCS, **files})

    def test_broken_links_outside_the_docs_files_fail_the_link_check(self):
        repo = self.repo({
            "specs/backlog/x.md": "# X\n\n[ok](../glossary.md#hybrid), [bad](gone.md)\n",
            "specs/hardware/x.md": "# Hardware\n\n[bad](../gone.md) [bad heading](../glossary.md#nope)\n",
            "specs/hardware/a/b.md": "[ok](../x.md#hardware) [bad](c.md) [bad heading](../x.md#nope)\n",
            "sources/x.md": "[outside LINK_GLOBS](gone.md)\n", "FAILED_APPROACHES.md": "[outside LINK_GLOBS](gone.md)\n",
            "hardware/README.md": "[outside LINK_GLOBS](gone.md)\n"})
        expected = ["specs/backlog/x.md:3: link gone.md: no such file",
                    "specs/hardware/a/b.md:1: link c.md: no such file",
                    "specs/hardware/a/b.md:1: link ../x.md#nope: no heading '#nope' in x.md",
                    "specs/hardware/x.md:3: link ../gone.md: no such file",
                    "specs/hardware/x.md:3: link ../glossary.md#nope: no heading '#nope' in glossary.md"]
        for kinds in (docs.KINDS, frozenset({"links"})):
            ok, detail, log = docs.docs_check(str(repo.root), kinds, LOG)
            self.assertFalse(ok, kinds)
            self.assertEqual(sorted(log.splitlines()), sorted(expected), kinds)
            self.assertIn("5 findings: specs/", detail)

    def test_valid_links_outside_the_docs_files_pass(self):
        repo = self.repo({"specs/backlog/x.md": "# X\n\n[ok](../glossary.md#hybrid) [up](../README.md)\n",
                          "specs/hardware/x.md": "# Hardware\n\n[ok](a/b.md) [ok](../backlog/x.md#x)\n",
                          "specs/hardware/a/b.md": "[ok](../x.md#hardware) [dir](../)\n"})
        self.assertEqual(docs.docs_check(str(repo.root), docs.KINDS, LOG), (True, "", "no finding"))

    def test_files_outside_the_docs_files_get_no_other_docs_check(self):
        """No README in their directories, no section of .vale.ini, no diagram check, no length warning, no Vale, though
        the .vale.ini glob switches them on; a broken link in them is the only finding."""
        body = f"# X\n\n{self.DIAGRAM}\n{self.LONG}"
        repo = self.repo({"specs/backlog/x.md": body, "specs/hardware/x.md": body, "specs/hardware/a/b.md": body})
        self.assertEqual(docs.docs_check(str(repo.root), docs.KINDS, LOG), (True, "", "no finding"))
        for kinds in (frozenset({"readme"}), frozenset({"diagrams"})):
            self.assertEqual(docs.docs_check(str(repo.root), kinds, LOG), (True, "", "no finding"), kinds)
        self.assertEqual(docs.vale_files(str(repo.root)), ["specs/README.md", "specs/glossary.md"])
        for path in ("specs/backlog/x.md", "specs/hardware/x.md", "specs/hardware/a/b.md"):
            self.assertFalse(docs.is_docs_file(path), path)
            self.assertTrue(docs.Switch(self.VALE).on(path), path)
        # the same checks still see a docs file beside them (the fixture can fail)
        repo.write({"specs/glossary.md": f"# Glossary\n\n{self.DIAGRAM}\n{self.LONG}", "specs/z.md": "z\n"})
        ok, _, log = docs.docs_check(str(repo.root), docs.KINDS, LOG)
        self.assertFalse(ok)
        self.assertEqual(sorted(log.splitlines()),
                         ["specs/README.md: z.md not listed", "specs/glossary.md:4:1: U+2192 '→' not allowed in a diagram",
                          "warning specs/glossary.md: 407 lines (split above about 400)"])


# ---------------------------------------------------------------- length

class LengthTest(unittest.TestCase):
    def test_D62_length_warns_only(self):
        result = run({"docs/README.md": "[a](a.md)\n", "docs/a.md": "x\n" * 401})
        self.assertEqual(result.findings, [])
        self.assertEqual(result.warnings, ["warning docs/a.md: 401 lines (split above about 400)"])
        self.assertTrue(docs.summary(result, LOG)[0])

    def test_D63_400_lines(self):
        self.assertEqual(run({"docs/README.md": "[a](a.md)\n", "docs/a.md": "x\n" * 400}).warnings, [])

    def test_D64_todays_long_files(self):
        # the six of the test plan (gates.md has grown from 542 lines since) and, all rows on, six crate specs and notes
        result = real_check()
        expected = {"specs/architecture/builder-and-ports.md": 882, "specs/architecture/jit-joint-design.md": 782,
                    "specs/process/benchmarking.md": 699, "specs/architecture/profiling.md": 577,
                    "specs/process/gates.md": 546, "specs/architecture/core-machine.md": 482,
                    "crates/sim-cortex-m/spec/ref/debug.md": 472, "crates/sim-periph-stm32/spec/gpdma/spec.md": 716,
                    "crates/sim-periph-stm32/spec/rcc/spec.md": 587, "crates/sim-periph-stm32/spec/tim/spec.md": 638,
                    "crates/sim-periph-stm32/spec/usart/spec.md": 1311, "crates/sim-periph-stm32/spec/usart/tests.md": 479}
        self.assertEqual(result.warnings, [f"warning {p}: {n} lines (split above about 400)"
                                           for p, n in sorted(expected.items())])
        self.assertTrue(docs.summary(docs.Result([], result.warnings), LOG)[0])


# ---------------------------------------------------------------- the stage

class StageTest(unittest.TestCase):
    def test_D67_one_line_per_finding_first_in_the_summary(self):
        repo = Repo(self, {".vale.ini": ON, "docs/README.md": "[a](a.md)\n",
                           "docs/a.md": f"[x](gone.md)\n\n{FENCE}text\n→\n{FENCE}\n",
                           "specs/planned/a.md": f"{FENCE}rust\nfn a() {{}}\n{FENCE}\n",
                           "specs/a.md": f"{FENCE}rust\nfn a() {{}}\n{FENCE}\n",
                           "specs/README.md": "[p](planned/a.md) [a](a.md)\n", "specs/planned/README.md": "[a](a.md)\n"})
        ok, detail, text = repo.check()
        self.assertFalse(ok)
        log = text.splitlines()
        self.assertEqual(log, ["docs/a.md:4:1: U+2192 '→' not allowed in a diagram",
                               "docs/a.md:1: link gone.md: no such file"])
        self.assertEqual(detail, f"2 findings: {log[0]} (log: target/gate-logs/09-docs.log)")

    def test_each_kind_runs_on_its_own(self):
        """The gate's checks `links`, `readme`, and `diagrams` (checks/docs.py) each report only their kind; the
        sections of .vale.ini and the length warning go with the README check."""
        files = {"docs/README.md": "[a](a.md)\n", "docs/a.md": f"[x](gone.md)\n\n{FENCE}text\n→\n{FENCE}\n",
                 "docs/c.md": "x\n" * 401}
        tree = docs.Tree(files, dict(files), files.get)
        expected = {"links": (["docs/a.md:1: link gone.md: no such file"], []),
                    "diagrams": (["docs/a.md:4:1: U+2192 '→' not allowed in a diagram"], []),
                    "readme": (["docs/README.md: c.md not listed"],
                               ["warning docs/c.md: 401 lines (split above about 400)"])}
        for kind, (found, warned) in expected.items():
            with self.subTest(kind=kind):
                result = docs.check(tree, docs.Switch(ON), {kind})
                self.assertEqual((result.findings, result.warnings), (found, warned))
        twice = ON + "[docs/a.md]\nBasedOnStyles = Google\n"
        self.assertEqual(docs.check(tree, docs.Switch(twice), {"readme"}).findings[:1],
                         ["docs/a.md: 2 sections of .vale.ini match it: [{docs/**/*.md,specs/**/*.md,crates/*/README.md,"
                          "crates/*/spec/**/*.md}], [docs/a.md]"])
        self.assertEqual(docs.check(tree, docs.Switch(twice), {"links", "diagrams"}).findings,
                         ["docs/a.md:4:1: U+2192 '→' not allowed in a diagram",
                          "docs/a.md:1: link gone.md: no such file"])

    def test_the_detail_names_the_log_it_is_given(self):
        repo = Repo(self, {".vale.ini": ON, "docs/README.md": "[a](a.md)\n", "docs/a.md": "[x](gone.md)\n"})
        self.assertEqual(docs.docs_check(str(repo.root), {"links"}, "target/gate-logs/09-links.log")[:2],
                         (False, "1 finding: docs/a.md:1: link gone.md: no such file "
                                 "(log: target/gate-logs/09-links.log)"))

    def test_D68_budget(self):
        tree = real_tree()
        t0 = time.monotonic()
        docs.check(tree, docs.Switch(ALLON))
        self.assertLess(time.monotonic() - t0, 10.0)


if __name__ == "__main__":
    unittest.main()
