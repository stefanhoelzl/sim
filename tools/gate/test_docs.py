"""Tests of the gate stage `docs` (tools/gate/docs.py): rules D1-D68 of the old
spec-A-docs-tooling.md "Test plan" (commit 922dd838), one test per rule, named after it. The behavior rules run on small
texts or on temporary git repositories; the real-data rules (R) on
the fixtures of testdata/docs/ (testdata/SOURCES.txt): REAL (real/, real-paths.txt), WORDS (words.txt, external.txt)
and ALLON (allon.vale.ini)."""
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
LAYERS = '[allowed]\n"sim-machine" = []\n"sim-engine" = []\n"sim-time" = []\n'
FENCE = "`" * 3


def words():
    return set((DATA / "words.txt").read_text().split())


def external():
    return set((DATA / "external.txt").read_text().split())


def run(files, vale=ON, code=(), misses=None, base=None, paths=()):
    """docs.check over FILES ({path: text}; the docs files among them are checked, every one is a path of the tree)."""
    texts = {p: t for p, t in files.items() if docs.is_docs_file(p)}
    tree = docs.Tree([*files, *paths], texts, lambda p: files.get(p))
    return docs.check(tree, docs.Switch(vale), set(code), set(), docs.known_crates(LAYERS), misses or {}, base)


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


def real_check(vale=ALLON, misses=None, only=None, base=None):
    tree = real_tree()
    if only is not None:
        tree.texts = {p: t for p, t in tree.texts.items() if docs.matches_any(p, only)}
    return docs.check(tree, docs.Switch(vale), words(), external(), docs.known_crates((REAL / docs.LAYERS).read_text()),
                      misses or {}, base)


ALWAYS = ("not found in the code", "docs-symbols.toml:", "rust example not compiled", "not allowed in a diagram",
          " of .vale.ini match")


def switched(found):
    """The findings of the checks that follow the switch (README, links, Crates:), not those of the checks that apply
    to every docs file (ALWAYS, the sections of .vale.ini included)."""
    return [f for f in found if not any(a in f for a in ALWAYS)]


def item_commit():
    """The last commit of this item (A-docs-checks step 1) in this repository's history."""
    lines = git(REPO, "log", "--format=%H %s", "HEAD").splitlines()
    mine = [line.split(" ", 1)[0] for line in lines if ITEM_SUBJECT.match(line.split(" ", 1)[1])]
    assert mine, f"no commit with the subject prefix {ITEM_SUBJECT.pattern!r}"
    return mine[0]


# The misses of REAL that step 1's parser did not see: a code span wrapped across lines (`System::{cpu_access,` /
# `generic_access}` in profiling.md) paired the backticks after it wrongly on its second line and hid `ChainTail`.
WRAPPED_MISSES = {"specs/architecture/profiling.md": {"ChainTail"}}


def real_misses():
    """The list of misses of REAL: step 1's committed docs-symbols.toml plus WRAPPED_MISSES."""
    committed = docs.parse_misses(git(REPO, "show", f"{item_commit()}:{docs.SYMBOLS_FILE}"))
    return {p: committed.get(p, set()) | WRAPPED_MISSES.get(p, set()) for p in {*committed, *WRAPPED_MISSES}}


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

    def check(self, base="start"):
        return docs.docs_check(str(self.root), base)


# ---------------------------------------------------------------- scope and switch

class ScopeTest(unittest.TestCase):
    def test_D1_docs_files_are_a_positive_list(self):
        outside = ["specs/other/a.md", "ops/a.md", "sources/a.md", "tools/gate/testdata/a.md", "FAILED_APPROACHES.md",
                   "bench/x.md", "CLAUDE.md"]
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
        beside them: its links resolve and Vale reads it; the symbol check and the `Crates:` check leave it out. No
        other file under hardware/ is a docs file."""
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
        self.assertTrue(docs.docs_check(str(clean), "HEAD")[0], "a clean checkout has HEAD's")

    def test_D5_no_vale_ini_locally_or_on_main(self):
        files = {"docs/guides/a.md": f"[x](gone.md)\n\n{FENCE}text\n→\n{FENCE}\n",
                 "specs/architecture/x.md": "# X\n\nUses `NoSuchType`.\n"}
        out = findings(files, vale=None)
        self.assertEqual(out, ["docs/guides/a.md:4:1: U+2192 '→' not allowed in a diagram", "docs/guides/a.md:1: link gone.md: no such file",
                               "specs/architecture/x.md:3: `NoSuchType` not found in the code"])
        repo = Repo(self, files)
        ok, _, log = repo.check()
        self.assertEqual(log.splitlines(), out)

    def test_D5a_initial_vale_ini(self):
        committed = git(REPO, "show", f"{item_commit()}:.vale.ini")
        sections = docs.vale_sections(committed)
        self.assertEqual(len(sections), 8)  # the rows of the sections table that are not "off"
        self.assertEqual([on for _, on in sections], [False] * 8)
        # ALLON has the same rows, all on (step 2 added the rules, step 4 made the globs exclusive: D73a, SettingsTest)
        self.assertEqual([on for _, on in docs.vale_sections(ALLON)], [True] * 10)
        switch = docs.Switch(committed)
        self.assertFalse(any(switch.on(p) for p in real_tree().texts))


    def test_D73b_every_docs_file_needs_exactly_one_section(self):
        vale = "[docs/**/*.md]\nBasedOnStyles =\n[{docs/a.md,specs/*.md}]\nBasedOnStyles =\n[formats]\nmdx = md\n"
        files = {".vale.ini": vale, "docs/a.md": "a\n", "docs/b.md": "b\n", "specs/c.md": "c\n",
                 "crates/x/src/d.md": "d\n", "ops/e.md": "not a docs file\n"}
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
        self.assertEqual(findings({"docs/a.md": text, LIB: lib("docs/a.md")}, vale=OFF),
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


# ---------------------------------------------------------------- symbols

def arch(text, path="specs/architecture/x.md"):
    return {path: f"# X\n\nCrates: `sim-machine`\n\n{text}\n"}


def sym(files, **kwargs):
    """findings of the symbol check, which ignores the switch: the files are switched off."""
    return findings(files, vale=OFF, **kwargs)


def candidates(text):
    return [name for _, name in docs.symbol_candidates(docs.parse(text))]


class SymbolTest(unittest.TestCase):
    def test_D32_shapes(self):
        text = ("`CortexMSpec`, `optimize()`, `run()`, `sim_ir::passes`, `Instance<H>`, `Part<Stub>`, "
                "`Tiering::production()`")
        self.assertEqual(candidates(text), ["CortexMSpec", "optimize", "run", "sim_ir::passes", "Instance", "Part",
                                            "Tiering::production"])

    def test_D32a_every_code_span_counts(self):
        # A double-backtick span renders as a single-backtick one, so it is a candidate too; so is a span wrapped
        # across lines, and the spans after it pair up as written.
        self.assertEqual(candidates("``CortexMSpec`` and `` `Tick` ``, `System::{a,\nb}` and `ChainTail`"),
                         ["CortexMSpec", "ChainTail"])
        self.assertEqual(sym(arch("``NoSuchType``")), ["specs/architecture/x.md:5: `NoSuchType` not found in the code"])

    def test_D33_exempt_by_shape(self):
        self.assertEqual(candidates("`./x perf stat`, `tools/layers/layers.toml`, `FLASH_ACR`, `Block`, `sim-engine`, "
                                    "`workers`"), [])

    def test_D34_resolves_in_code(self):
        self.assertIn("CortexMSpec", words())
        self.assertEqual(sym(arch("`CortexMSpec`"), code=words()), [])

    def test_D35_miss(self):
        files = {"specs/architecture/x.md": "# X\n\nCrates: `sim-machine`\n\nOne.\n\nTwo.\n`NoSuchType`\n"}
        self.assertEqual(sym(files, code=words()), ["specs/architecture/x.md:8: `NoSuchType` not found in the code"])

    def test_D36_comments_and_strings_do_not_count(self):
        code = docs.rust_words({"a.rs": '// HiddenName in a comment\nfn f() { let s = "HiddenName"; }\n'})
        self.assertNotIn("HiddenName", code)
        self.assertIn("f", code)
        self.assertEqual(sym(arch("`HiddenName`"), code=code),
                         ["specs/architecture/x.md:5: `HiddenName` not found in the code"])

    def test_D37_path_rule(self):
        out = sym(arch("`Tiering::production` and `Nope::production`"), code={"Tiering", "production"})
        self.assertEqual(out, ["specs/architecture/x.md:5: `Nope::production` not found in the code"])

    def test_D38_qualified_external_names(self):
        self.assertIn("cranelift_codegen", external())
        text = "`std::collections::HashSet`, `core::mem::swap()`, `cranelift_codegen::ir::Function`"
        tree = docs.Tree(arch(text), arch(text))
        out = docs.check(tree, docs.Switch(OFF), words(), external(), docs.known_crates(LAYERS), {}).findings
        self.assertEqual(out, [])

    def test_D39_bare_foreign_name(self):
        self.assertEqual(sym(arch("`HashSet`"), code=words()),
                         ["specs/architecture/x.md:5: `HashSet` not found in the code"])

    def test_D39a_workspace_crate_is_no_external_qualifier(self):
        self.assertNotIn("sim_machine", external())
        tree = docs.Tree(arch("`sim_machine::Nope`"), arch("`sim_machine::Nope`"))
        out = docs.check(tree, docs.Switch(OFF), words(), external(), docs.known_crates(LAYERS), {}).findings
        self.assertEqual(out, ["specs/architecture/x.md:5: `sim_machine::Nope` not found in the code"])

    def test_D40_listed_miss_passes(self):
        listed = {"specs/architecture/x.md": {"AccessPolicy"}}
        self.assertEqual(sym(arch("`AccessPolicy`"), code=words(), misses=listed, base=listed), [])

    def test_D41_list_grows(self):
        out = sym(arch("`AccessPolicy`"), code=words(), misses={"specs/architecture/x.md": {"AccessPolicy"}},
                       base={})
        self.assertEqual(out, ["specs/architecture/x.md:5: `AccessPolicy` not found in the code",
                               "docs-symbols.toml: specs/architecture/x.md: AccessPolicy added (the list of misses only "
                               "shrinks)"])

    def test_D42_resolved_entry_stays(self):
        listed = {"specs/architecture/x.md": {"CortexMSpec"}}
        self.assertEqual(sym(arch("`CortexMSpec`"), code=words(), misses=listed, base=listed),
                         ["docs-symbols.toml: specs/architecture/x.md: CortexMSpec resolves now; remove it"])

    def test_D43_vanished_entry_stays(self):
        listed = {"specs/architecture/x.md": {"AccessPolicy"}, "specs/architecture/gone.md": {"Nope"}}
        self.assertEqual(sym(arch("No code name."), code=words(), misses=listed, base=listed),
                         ["docs-symbols.toml: specs/architecture/gone.md: Nope no longer in the file; remove it",
                          "docs-symbols.toml: specs/architecture/x.md: AccessPolicy no longer in the file; remove it"])

    def test_D44_miss_listed_for_another_file(self):
        files = {**arch("`AccessPolicy`", "specs/architecture/a.md"), **arch("`AccessPolicy`", "specs/architecture/b.md")}
        listed = {"specs/architecture/a.md": {"AccessPolicy"}}
        self.assertEqual(sym(files, code=words(), misses=listed, base=listed),
                         ["specs/architecture/b.md:5: `AccessPolicy` not found in the code"])

    def test_D45_only_specs_architecture(self):
        self.assertEqual(findings({"docs/README.md": "[a](a.md)\n", "docs/a.md": "`NoSuchType`\n"}, code=words()), [])

    def test_D46_fenced_blocks_skipped(self):
        self.assertEqual(sym({**arch(f"{FENCE}rust\nlet a: `NoSuchType`;\n{FENCE}"), LIB: lib("specs/architecture/x.md")},
                             code=words()), [])

    def test_D47_todays_misses(self):
        tree = real_tree()
        arch_docs = {p: docs.parse(t) for p, t in tree.texts.items() if p.startswith("specs/architecture/")}
        distinct = {name for d in arch_docs.values() for _, name in docs.symbol_candidates(d)}
        self.assertGreater(len(distinct), 400)
        misses = docs.all_misses(arch_docs, words(), external())
        flat = {name for names in misses.values() for name in names}
        self.assertTrue({"AccessPolicy", "CortexMState", "Exceptions::ensure_fresh", "HashSet", "IndexMap"} <= flat,
                        sorted(flat))
        committed = real_misses()
        self.assertEqual(committed, {p: set(n) for p, n in misses.items()})

    def test_D48_real_list_passes(self):
        committed = real_misses()
        self.assertEqual([f for f in real_check(misses=committed, base=committed).findings
                          if "in the code" in f or f.startswith("docs-symbols.toml")], [])

    def test_D49_shrinking_works(self):
        committed = real_misses()
        file = next(p for p, names in sorted(committed.items()) if "AccessPolicy" in names)
        shrunk = {**committed, file: committed[file] - {"AccessPolicy"}}
        out = [f for f in real_check(misses=shrunk, base=committed).findings
               if "in the code" in f or f.startswith("docs-symbols.toml")]
        lines = [n for n, name in docs.symbol_candidates(docs.parse((REAL / file).read_text())) if name == "AccessPolicy"]
        self.assertTrue(lines)
        self.assertEqual(out, [f"{file}:{n}: `AccessPolicy` not found in the code" for n in lines])

    def test_D49a_full_reads_rules_at_head(self):
        repo = Repo(self, {**arch("`AccessPolicy` and `TierPlan`"), "crates/a/src/lib.rs": "pub struct TierPlan;\n",
                           docs.SYMBOLS_FILE: "[misses]\n"})
        repo.write({docs.SYMBOLS_FILE: '[misses]\n"specs/architecture/x.md" = ["AccessPolicy"]\n'})
        repo.commit()
        self.assertTrue(repo.check(base=None)[0])
        ok, _, log = repo.check(base="start")
        self.assertIn("AccessPolicy added", log)
        repo.write({docs.SYMBOLS_FILE: '[misses]\n"specs/architecture/x.md" = ["AccessPolicy", "TierPlan"]\n'})
        ok, _, log = repo.check(base=None)
        self.assertFalse(ok)
        self.assertEqual(log.splitlines(), ["docs-symbols.toml: specs/architecture/x.md: TierPlan resolves now; remove it"])


# ---------------------------------------------------------------- the Crates: line

def crates(header, path="specs/architecture/x.md"):
    return findings({"specs/architecture/README.md": "[x](x.md)\n", path: f"# X\n\n{header}\n\nThe first paragraph.\n"})


class CratesLineTest(unittest.TestCase):
    def test_D50_list_passes(self):
        self.assertEqual(crates("Crates: `sim-machine`, `sim-engine`\nRead first: [a](x.md)"), [])

    def test_D51_all_crates(self):
        self.assertEqual(crates("Crates: every crate of the workspace"), [])

    def test_D52_continuation(self):
        self.assertEqual(crates("Status: planned\nCrates: `sim-machine`,\n`sim-engine`, `sim-time`"), [])
        self.assertEqual(crates("Crates: `sim-machine`,\n`sim-nothing`"),
                         ["specs/architecture/x.md:4: Crates: unknown crate sim-nothing"])

    def test_D53_missing(self):
        self.assertEqual(crates("Read first: [a](x.md)"), ["specs/architecture/x.md: no Crates: line"])

    def test_D54_unknown_crate(self):
        self.assertEqual(crates("Crates: `sim-machine`, `sim-nothing`"),
                         ["specs/architecture/x.md:3: Crates: unknown crate sim-nothing"])

    def test_D55_not_backticked(self):
        self.assertEqual(crates("Crates: sim-machine"), ["specs/architecture/x.md:3: Crates: expected backticked crate names"])

    def test_D55a_no_item(self):
        for header in ("Crates:", "Crates: ,", "Crates: ``", "Status: planned\nCrates: , ,"):
            line = 3 + header.count("\n")
            self.assertEqual(crates(header), [f"specs/architecture/x.md:{line}: Crates: expected backticked crate names"],
                             header)

    def test_D56_readme_exempt_line_after_first_paragraph(self):
        self.assertEqual(findings({"specs/architecture/README.md": "# A\n\nNo header.\n\n[x](x.md)\n",
                                   "specs/architecture/x.md": "# X\n\nThe first paragraph.\n\nCrates: `sim-machine`\n",
                                   "specs/README.md": "[a](architecture/README.md)\n"}),
                         ["specs/architecture/x.md: no Crates: line"])

    def test_D57_todays_tree_all_switched_on(self):
        out = [f for f in real_check().findings if "Crates:" in f]
        names = ["builder-and-ports", "coding-guidelines", "core-machine", "dma-batch", "jit-joint-design",
                 "memory-access", "peripheral-model", "profiling", "time-functions"]
        self.assertEqual(out, [f"specs/architecture/{n}.md: no Crates: line" for n in names])
        texts = {p: t for p, t in real_tree().texts.items()
                 if re.fullmatch(r"specs/architecture/[^/]+\.md", p) and not p.endswith("README.md")}
        passing = [p for p in texts if f"{p}: no Crates: line" not in out]
        self.assertEqual(len(passing), 17)
        self.assertEqual(sum("Crates: every crate of the workspace" in texts[p] for p in passing), 2)
        # laziness and machine-description (3 at 5ab7fdef, the test plan's count)
        self.assertEqual(sum(bool(re.search(r"^Crates: .*,$", texts[p], re.M)) for p in passing), 2)


# ---------------------------------------------------------------- rust examples (doctests) and length
# The rules DOCEX-1..4 of the old spec-A-docs-checks-5.md "Test plan" (commit 922dd838); DOCEX-4 on DOCTESTS
# (testdata/SOURCES.txt), its doctests run in gate statement 9.

DOCTESTS = DATA / "doctests"
LIB = docs.DOCTESTS_LIB
NOT_COMPILED = "rust example not compiled (include the file in crates/sim-docs-tests)"
IGNORED = "rust example marked ignore (every example outside specs/planned/ compiles)"


def lib(*paths):
    """A lib.rs of the doctests crate that includes PATHS (repository paths)."""
    return "".join(f'#[cfg(doctest)]\n#[doc = include_str!("../../../{p}")]\nmod m{i} {{}}\n\n'
                   for i, p in enumerate(paths))


class ExamplesAndLengthTest(unittest.TestCase):
    def test_DOCEX_1_planned_free(self):
        text = f"# A\n\n{FENCE}rust\nfn a() {{}}\n{FENCE}\n\n{FENCE}rust,ignore\nfn b() {{}}\n{FENCE}\n"
        self.assertEqual(findings({"specs/planned/a.md": text, "specs/planned/interfaces/b.md": text}, vale=OFF), [])

    def test_DOCEX_2_not_included(self):
        text = "# A\n\n1\n2\n\n" + FENCE + "rust\nfn a() {}\n" + FENCE + "\n\n" + FENCE + "rust,no_run\nfn b() {}\n" \
            + FENCE + "\n\n" + FENCE + "toml\na = 1\n" + FENCE + "\n"
        files = {"specs/architecture/x.md": text, "docs/a.md": text, LIB: lib("specs/architecture/y.md")}
        self.assertEqual([f for f in findings(files, vale=OFF) if "rust example" in f],
                         [f"docs/a.md:6: {NOT_COMPILED}", f"docs/a.md:10: {NOT_COMPILED}",
                          f"specs/architecture/x.md:6: {NOT_COMPILED}", f"specs/architecture/x.md:10: {NOT_COMPILED}"])
        # without the crate every example is a finding
        self.assertEqual(findings({"specs/architecture/x.md": f"{FENCE}rust\n{FENCE}\n"}, vale=OFF),
                         [f"specs/architecture/x.md:1: {NOT_COMPILED}"])
        # a Markdown file of specs/ outside the docs files is checked too (read from the tree)
        other = {"specs/other/x.md": text, LIB: lib()}
        self.assertFalse(docs.is_docs_file("specs/other/x.md"))
        self.assertEqual([f for f in findings(other, vale=OFF) if "rust example" in f],
                         [f"specs/other/x.md:6: {NOT_COMPILED}", f"specs/other/x.md:10: {NOT_COMPILED}"])
        # a path of the tree whose text is not available gives nothing
        self.assertEqual(findings({LIB: lib()}, vale=OFF, paths=["specs/other/y.md"]), [])

    def test_DOCEX_5_ignore_marked(self):
        # the signed rule (human 2026-11-04): every example outside specs/planned/ compiles, so no `ignore` mark
        text = (f"# A\n\n{FENCE}rust,ignore\nfn a() {{}}\n{FENCE}\n\n{FENCE}ignore\nfn b() {{}}\n{FENCE}\n\n"
                f"{FENCE}rust ignore-x86\nfn c() {{}}\n{FENCE}\n\n{FENCE}rust,no_run\nfn d() {{}}\n{FENCE}\n\n"
                f"{FENCE}text\nignore\n{FENCE}\n")
        files = {"docs/a.md": text, "specs/planned/a.md": text, LIB: lib("docs/a.md")}
        self.assertEqual([f for f in findings(files, vale=OFF) if "rust example" in f],
                         [f"docs/a.md:{n}: {IGNORED}" for n in (3, 7, 11)])
        # in a file not included, an ignored block is both
        self.assertEqual([f for f in findings({"docs/a.md": f"{FENCE}ignore\n{FENCE}\n", LIB: lib()}, vale=OFF)
                          if "rust example" in f],
                         [f"docs/a.md:1: {NOT_COMPILED}", f"docs/a.md:1: {IGNORED}"])

    def test_DOCEX_3_included(self):
        text = f"# A\n\n{FENCE}rust\nfn a() {{}}\n{FENCE}\n"
        files = {"specs/architecture/x.md": text, "docs/a.md": text, "specs/b.md": text,
                 LIB: lib("specs/architecture/x.md", "docs/a.md") + '#[doc = include_str!( "../../../specs/b.md" )]\n'}
        self.assertEqual([f for f in findings(files, vale=OFF) if "rust example" in f], [])
        self.assertEqual(docs.included_docs(files[LIB]), {"specs/architecture/x.md", "docs/a.md", "specs/b.md"})
        # an include in a comment or of a string, not as documentation, includes nothing
        self.assertEqual(docs.included_docs('// #[doc = include_str!("../../../a.md")]\n'
                                            'const A: &str = include_str!("../../../b.md");\n'), set())
        self.assertEqual(docs.included_docs(None), set())

    def test_DOCEX_4_real(self):
        files = {str(p.relative_to(DOCTESTS)): p.read_text() for p in DOCTESTS.rglob("*") if p.is_file()}
        texts = {p: t for p, t in files.items() if docs.is_docs_file(p)}
        tree = docs.Tree(files, texts, files.get)
        result = docs.check(tree, docs.Switch(OFF), set(), set(), docs.known_crates(LAYERS), {})
        self.assertEqual([f for f in result.findings if "rust example" in f], [])
        rust = {p: [f.line for f in docs.parse(t).fences if docs.info_words(f.info)[:1] == ["rust"]]
                for p, t in texts.items() if not p.startswith("specs/planned/")}
        self.assertEqual(rust, {"docs/reference/interfaces/pin.md": [16], "docs/reference/interfaces/uart.md": [17, 57],
                                "specs/architecture/machine-description.md": [125],
                                "specs/architecture/time-functions.md": [97]})
        self.assertEqual(docs.included_docs(files[LIB]), set(rust))
        # no planned example carries a mark (human 2026-11-04): the 18 of before and the planned pin types
        planned = [(p, docs.info_words(f.info)) for p, t in texts.items() if p.startswith("specs/planned/")
                   for f in docs.parse(t).fences if docs.info_words(f.info)[:1] == ["rust"]]
        self.assertEqual(len(planned), 19)
        self.assertEqual([p for p, words in planned if words != ["rust"]], [])
        self.assertIn(("specs/planned/interfaces/pin.md", ["rust"]), planned)

    def test_D62_length_warns_only(self):
        result = run({"docs/README.md": "[a](a.md)\n", "docs/a.md": "x\n" * 401})
        self.assertEqual(result.findings, [])
        self.assertEqual(result.warnings, ["warning docs/a.md: 401 lines (split above about 400)"])
        self.assertTrue(docs.summary(result)[0])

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
        self.assertTrue(docs.summary(docs.Result([], result.warnings))[0])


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
                               "docs/a.md:1: link gone.md: no such file",
                               "specs/a.md:1: rust example not compiled (include the file in crates/sim-docs-tests)"])
        self.assertEqual(detail, f"3 findings: {log[0]} (log: target/gate-logs/09-docs.log)")

    def test_D68_budget(self):
        tree = real_tree()
        code, ext = words(), external()
        t0 = time.monotonic()
        docs.check(tree, docs.Switch(ALLON), code, ext, docs.known_crates((REAL / docs.LAYERS).read_text()), {})
        self.assertLess(time.monotonic() - t0, 10.0)


if __name__ == "__main__":
    unittest.main()
