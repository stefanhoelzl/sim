"""Tests of the legacy docs checks (docs_legacy.py, moved out of tools/gate/test_docs.py): the symbol check (D32-D49a),
the `Crates:` line (D50-D57), the rust examples as doctests (DOCEX-1..5), and the rules of the generic checks whose
expectations hold the legacy findings (D5, D67). REAL and ALLON stay in tools/gate/testdata/docs/;
WORDS (words.txt, external.txt) and DOCTESTS are in testdata/docs/ here (testdata/SOURCES.txt)."""
import pathlib, re, sys, unittest

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[3] / "tools/gate"))
import docs_legacy  # noqa: E402
import docs  # noqa: E402 (tools/gate/docs.py, on the path through docs_legacy)
import test_docs as generic  # noqa: E402 (the fixtures and the temporary repositories of the generic tests)
from docs_testlib import REPO, git  # noqa: E402

REAL, ALLON, ON, OFF, FENCE = generic.REAL, generic.ALLON, generic.ON, generic.OFF, generic.FENCE
real_tree = generic.real_tree
LEGACY_DATA = pathlib.Path(__file__).resolve().parent / "testdata/docs"  # WORDS and DOCTESTS (testdata/SOURCES.txt)
LAYERS = '[allowed]\n"sim-machine" = []\n"sim-engine" = []\n"sim-time" = []\n'


def words():
    return set((LEGACY_DATA / "words.txt").read_text().split())


def external():
    return set((LEGACY_DATA / "external.txt").read_text().split())


def run(files, vale=ON, code=(), misses=None, base=None, paths=()):
    """docs_legacy.check over FILES ({path: text}; the docs files among them are checked, every one is a path of the
    tree)."""
    texts = {p: t for p, t in files.items() if docs.is_docs_file(p)}
    tree = docs.Tree([*files, *paths], texts, lambda p: files.get(p))
    return docs_legacy.check(tree, docs.Switch(vale), set(code), set(), docs_legacy.known_crates(LAYERS), misses or {},
                             base)


def findings(*args, **kwargs):
    return run(*args, **kwargs).findings


def real_check(vale=ALLON, misses=None, only=None, base=None):
    tree = real_tree()
    if only is not None:
        tree.texts = {p: t for p, t in tree.texts.items() if docs.matches_any(p, only)}
    return docs_legacy.check(tree, docs.Switch(vale), words(), external(),
                             docs_legacy.known_crates((REAL / docs_legacy.LAYERS).read_text()), misses or {}, base)


# The misses of REAL that step 1's parser did not see: a code span wrapped across lines (`System::{cpu_access,` /
# `generic_access}` in profiling.md) paired the backticks after it wrongly on its second line and hid `ChainTail`.
WRAPPED_MISSES = {"specs/architecture/profiling.md": {"ChainTail"}}


def real_misses():
    """The list of misses of REAL: step 1's committed docs-symbols.toml plus WRAPPED_MISSES."""
    committed = docs_legacy.parse_misses(git(REPO, "show", f"{generic.item_commit()}:{docs_legacy.SYMBOLS_FILE}"))
    return {p: committed.get(p, set()) | WRAPPED_MISSES.get(p, set()) for p in {*committed, *WRAPPED_MISSES}}


class Repo(generic.Repo):
    """generic.Repo with the legacy docs check."""

    def check(self, base="start"):
        return docs_legacy.docs_check(str(self.root), base)


class GenericRulesTest(unittest.TestCase):
    def test_D5_no_vale_ini_locally_or_on_main(self):
        files = {"docs/guides/a.md": f"[x](gone.md)\n\n{FENCE}text\n→\n{FENCE}\n",
                 "specs/architecture/x.md": "# X\n\nUses `NoSuchType`.\n"}
        out = findings(files, vale=None)
        self.assertEqual(out, ["docs/guides/a.md:4:1: U+2192 '→' not allowed in a diagram", "docs/guides/a.md:1: link gone.md: no such file",
                               "specs/architecture/x.md:3: `NoSuchType` not found in the code"])
        repo = Repo(self, files)
        ok, _, log = repo.check()
        self.assertEqual(log.splitlines(), out)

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


# ---------------------------------------------------------------- symbols

def arch(text, path="specs/architecture/x.md"):
    return {path: f"# X\n\nCrates: `sim-machine`\n\n{text}\n"}


def sym(files, **kwargs):
    """findings of the symbol check, which ignores the switch: the files are switched off."""
    return findings(files, vale=OFF, **kwargs)


def candidates(text):
    return [name for _, name in docs_legacy.symbol_candidates(docs.parse(text))]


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
        code = docs_legacy.rust_words({"a.rs": '// HiddenName in a comment\nfn f() { let s = "HiddenName"; }\n'})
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
        out = docs_legacy.check(tree, docs.Switch(OFF), words(), external(), docs_legacy.known_crates(LAYERS), {}).findings
        self.assertEqual(out, [])

    def test_D39_bare_foreign_name(self):
        self.assertEqual(sym(arch("`HashSet`"), code=words()),
                         ["specs/architecture/x.md:5: `HashSet` not found in the code"])

    def test_D39a_workspace_crate_is_no_external_qualifier(self):
        self.assertNotIn("sim_machine", external())
        tree = docs.Tree(arch("`sim_machine::Nope`"), arch("`sim_machine::Nope`"))
        out = docs_legacy.check(tree, docs.Switch(OFF), words(), external(), docs_legacy.known_crates(LAYERS), {}).findings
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
        distinct = {name for d in arch_docs.values() for _, name in docs_legacy.symbol_candidates(d)}
        self.assertGreater(len(distinct), 400)
        misses = docs_legacy.all_misses(arch_docs, words(), external())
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
        lines = [n for n, name in docs_legacy.symbol_candidates(docs.parse((REAL / file).read_text())) if name == "AccessPolicy"]
        self.assertTrue(lines)
        self.assertEqual(out, [f"{file}:{n}: `AccessPolicy` not found in the code" for n in lines])

    def test_D49a_full_reads_rules_at_head(self):
        repo = Repo(self, {**arch("`AccessPolicy` and `TierPlan`"), "crates/a/src/lib.rs": "pub struct TierPlan;\n",
                           docs_legacy.SYMBOLS_FILE: "[misses]\n"})
        repo.write({docs_legacy.SYMBOLS_FILE: '[misses]\n"specs/architecture/x.md" = ["AccessPolicy"]\n'})
        repo.commit()
        self.assertTrue(repo.check(base=None)[0])
        ok, _, log = repo.check(base="start")
        self.assertIn("AccessPolicy added", log)
        repo.write({docs_legacy.SYMBOLS_FILE: '[misses]\n"specs/architecture/x.md" = ["AccessPolicy", "TierPlan"]\n'})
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

DOCTESTS = LEGACY_DATA / "doctests"
LIB = docs_legacy.DOCTESTS_LIB
NOT_COMPILED = "rust example not compiled (include the file in crates/sim-docs-tests)"
IGNORED = "rust example marked ignore (every example outside specs/planned/ compiles)"


def lib(*paths):
    """A lib.rs of the doctests crate that includes PATHS (repository paths)."""
    return "".join(f'#[cfg(doctest)]\n#[doc = include_str!("../../../{p}")]\nmod m{i} {{}}\n\n'
                   for i, p in enumerate(paths))


class ExamplesTest(unittest.TestCase):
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
        self.assertEqual(docs_legacy.included_docs(files[LIB]), {"specs/architecture/x.md", "docs/a.md", "specs/b.md"})
        # an include in a comment or of a string, not as documentation, includes nothing
        self.assertEqual(docs_legacy.included_docs('// #[doc = include_str!("../../../a.md")]\n'
                                            'const A: &str = include_str!("../../../b.md");\n'), set())
        self.assertEqual(docs_legacy.included_docs(None), set())

    def test_DOCEX_4_real(self):
        files = {str(p.relative_to(DOCTESTS)): p.read_text() for p in DOCTESTS.rglob("*") if p.is_file()}
        texts = {p: t for p, t in files.items() if docs.is_docs_file(p)}
        tree = docs.Tree(files, texts, files.get)
        result = docs_legacy.check(tree, docs.Switch(OFF), set(), set(), docs_legacy.known_crates(LAYERS), {})
        self.assertEqual([f for f in result.findings if "rust example" in f], [])
        rust = {p: [f.line for f in docs.parse(t).fences if docs.info_words(f.info)[:1] == ["rust"]]
                for p, t in texts.items() if not p.startswith("specs/planned/")}
        self.assertEqual(rust, {"docs/reference/interfaces/pin.md": [16], "docs/reference/interfaces/uart.md": [17, 57],
                                "specs/architecture/machine-description.md": [125],
                                "specs/architecture/time-functions.md": [97]})
        self.assertEqual(docs_legacy.included_docs(files[LIB]), set(rust))
        # no planned example carries a mark (human 2026-11-04): the 18 of before and the planned pin types
        planned = [(p, docs.info_words(f.info)) for p, t in texts.items() if p.startswith("specs/planned/")
                   for f in docs.parse(t).fences if docs.info_words(f.info)[:1] == ["rust"]]
        self.assertEqual(len(planned), 19)
        self.assertEqual([p for p, words in planned if words != ["rust"]], [])
        self.assertIn(("specs/planned/interfaces/pin.md", ["rust"]), planned)


if __name__ == "__main__":
    unittest.main()
