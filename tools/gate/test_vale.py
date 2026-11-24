"""Tests of gate statement 12 (tools/gate/docs.py, `vale_files`, `vale_check`) and of the committed .vale.ini. They run the
native Vale of `./x tools` (docs.vale_installation) on temporary directories, or on the REAL fixtures of testdata/docs/ for the sections."""
import collections, json, os, pathlib, shutil, subprocess, tempfile, unittest

import docs
from docs_testlib import REPO, git
from test_docs import ALLON, DATA, Repo

OFF_RULES = {"Google.LyHyphens", "Google.Parens", "Google.Semicolons"}
ON_ROWS = ["docs/**/*.md", "specs/architecture/**/*.md", "hardware/fw/**/*.md"]
IGNORE = "target/\n"
ON = "[{docs/**/*.md,specs/**/*.md}]\nBasedOnStyles = Google, Sim\nVale.Spelling = YES\n" \
     "Vale.Spelling[dictionaries] = en_US\n"
OFF = "[{docs/**/*.md,specs/**/*.md}]\nBasedOnStyles =\n"
CLEAN = "# Notes\n\nThe engine compiles the block.\n"
HIT = "# Notes\n\nThe engine compiles the block, e.g. here.\n"  # Google.Latin
LATIN = "Google.Latin:Use 'for example' instead of 'e.g.'."


def vale_repo(case, files):
    """A Repo (test_docs.py) with FILES and the repository's styles/ (its Sim rules and vocabulary)."""
    styles = {str(p.relative_to(REPO)): p.read_text() for p in (REPO / "styles").rglob("*") if p.is_file()}
    return Repo(case, {".gitignore": IGNORE, **styles, **files})


def run_vale(root, files):
    return docs.vale_check(str(root), files, *docs.vale_installation())


def rules_by_file(log):
    out = collections.defaultdict(list)
    for line in log.splitlines():
        m = docs.ALERT.match(line)
        if m:
            out[m.group(1)].append(m.group(4))
    return out


def copy_tree(case, files, vale=None, vocabulary=None):
    """A temporary directory with FILES, the repository's styles/ and the committed .vale.ini (or VALE); VOCABULARY: words
    added to the allowlist."""
    tmp = tempfile.TemporaryDirectory()
    case.addCleanup(tmp.cleanup)
    root = pathlib.Path(tmp.name)
    for path, text in files.items():
        (root / path).parent.mkdir(parents=True, exist_ok=True)
        (root / path).write_text(text)
    (root / docs.VALE_INI).write_text((REPO / docs.VALE_INI).read_text() if vale is None else vale)
    shutil.copytree(REPO / "styles", root / "styles")
    if vocabulary:
        with open(root / "styles/config/vocabularies/Sim/accept.txt", "a") as f:
            f.write("".join(f"{word}\n" for word in vocabulary))
    return root


def vale_reading(case, sections, paths):
    """{path: [indexes of SECTIONS]} as Vale reads the section patterns: a probe style with one rule per section,
    each switched on only by its section, run over files PATHS."""
    tmp = pathlib.Path(tempfile.mkdtemp())
    case.addCleanup(shutil.rmtree, tmp, True)
    probe = tmp / "styles/Probe"
    probe.mkdir(parents=True)
    lines = [f"StylesPath = {tmp / 'styles'}"]
    for i, s in enumerate(sections):
        (probe / f"S{i}.yml").write_text("extends: existence\nmessage: section\nlevel: error\nscope: raw\n"
                                         "nonword: true\ntokens:\n  - '\\A(?s).'\n")
        lines += [f"[{s.label}]", f"Probe.S{i} = YES"]
    (tmp / "probe.ini").write_text("\n".join(lines) + "\n")
    for path in paths:
        (tmp / "tree" / path).parent.mkdir(parents=True, exist_ok=True)
        (tmp / "tree" / path).write_text("x\n")
    r = subprocess.run([docs.vale_installation()[1], "--no-global", f"--config={tmp / 'probe.ini'}", "--output=line", *paths],
                       cwd=tmp / "tree", capture_output=True, text=True, stdin=subprocess.DEVNULL, timeout=120)
    case.assertEqual(r.stderr, "")
    by_vale = collections.defaultdict(list)
    for path, rules in rules_by_file(r.stdout).items():
        by_vale[path] = sorted(int(rule.split(".S")[1]) for rule in rules)
    return {p: by_vale[p] for p in paths}


class SettingsTest(unittest.TestCase):
    def committed(self):
        return docs.ini_sections((REPO / docs.VALE_INI).read_text())

    def test_only_docs_architecture_and_the_firmware_readmes_are_on(self):
        self.assertEqual([s.label for s in self.committed() if s.on], ON_ROWS)

    def test_a_section_that_is_on_holds_the_stated_lines_only(self):
        lines = [("BasedOnStyles", "Google, Sim"), ("Google.LyHyphens", "NO"), ("Google.Parens", "NO"),
                 ("Google.Semicolons", "NO"), ("Vale.Spelling", "YES"), ("Vale.Spelling[dictionaries]", "en_US")]
        for section in self.committed():
            self.assertEqual(section.keys, lines if section.on else [("BasedOnStyles", "")], section.label)

    def test_effective_rules_are_the_whole_styles_without_the_three_stated(self):
        root = copy_tree(self, {"docs/a.md": CLEAN})
        styles = str(root / docs.VALE_STYLES)
        docs.assemble_styles(str(root), docs.vale_installation()[0], styles)
        config = root / "run.ini"
        config.write_text(docs.run_config((root / docs.VALE_INI).read_text(), styles))
        cfg = json.loads(subprocess.run([docs.vale_installation()[1], "--no-global", f"--config={config}", "ls-config"], cwd=root,
                                        capture_output=True, text=True, check=True, timeout=60).stdout)
        self.assertEqual(cfg["RuleToParams"], {"Vale.Spelling": {"dictionaries": "en_US"}})
        self.assertEqual(cfg.get("Packages") or [], [])
        rules = {style: {f"{style}.{p.stem}" for p in pathlib.Path(styles, style).glob("*.yml")}
                 for style in ("Google", "Sim")}
        for label in ON_ROWS:
            checks = cfg["SChecks"][label]
            effective = set().union(*(rules[s] for s in cfg["SBaseStyles"][label]))
            effective = (effective | {k for k, v in checks.items() if v}) - {k for k, v in checks.items() if not v}
            self.assertEqual(effective, rules["Google"] - OFF_RULES | rules["Sim"] | {"Vale.Spelling"}, label)
            self.assertEqual(OFF_RULES - rules["Google"], set(), "a stated rule that does not exist")

    def test_allon_is_the_committed_file_with_every_row_on(self):
        committed = (REPO / docs.VALE_INI).read_text()
        self.assertEqual(ALLON.split("\n", 1)[1], committed.replace("BasedOnStyles =\n", "BasedOnStyles = Google, Sim\n"))

    def test_every_file_in_exactly_one_section(self):
        sections = self.committed()
        paths = [p for p in (DATA / "real-paths.txt").read_text().splitlines() if docs.is_docs_file(p)]
        moved_since_snapshot = ["crates/sim-periph-stm32/spec/usart/pilot-metrics.md"]
        # future paths: the rows stay exclusive (crates/*/spec/ref/** in the ref/ row only); a docs file of no row
        # matches nothing, and statement 9 fails on it
        future = {"crates/a/spec/x/y/spec.md": [6], "crates/a/b/spec/c/tests.md": [], "crates/a/spec/README.md": [3],
                  "crates/a/src/m/n.md": [3], "docs/x/README.md": [0], "crates/a/spec/ref/sub/x.md": [8],
                  "crates/a/spec/ref/README.md": [8], "crates/a/spec/ref/spec.md": [8],
                  "crates/a/spec/ref/sub/decisions.md": [8], "crates/a/spec/ref/sub/README.md": [8],
                  "crates/a/spec/r/README.md": [3], "crates/a/spec/re/tests.md": [6], "crates/a/spec/refx/errata.md": [7],
                  "crates/a/spec/rcc/README.md": [3], "crates/a/spec/x/y/README.md": [], "specs/other.md": [],
                  "specs/architecture/x/a.md": [1], "specs/glossary.md": [2], "specs/README.md": [2], "AGENTS.md": [5],
                  "hardware/fw/README.md": [9], "hardware/fw/protocol/fw-lib/README.md": [9],
                  "hardware/fw/probe/fw-core/notes.md": [9]}
        edge = list(future)
        matched = {p: [i for i, s in enumerate(sections) if s.match(p)] for p in paths + edge}
        self.assertEqual({p: matched[p] for p in edge}, future)
        for path in paths:
            self.assertEqual(len(matched[path]), 0 if path in moved_since_snapshot else 1, (path, matched[path]))
        self.assertEqual(vale_reading(self, sections, list(dict.fromkeys(paths + edge))), matched)

    def test_glob_reading_equals_vales(self):
        # a pattern without `**`: `*` and a class also span components; with `**`: they stay in one component
        labels = ["crates/*/spec/*/spec.md", "crates/*/spec[!r]q/tests.md", "{a/*.md,b/**/c.md}",
                  "crates/*/spec/{[!r]*,ref?*}/**/x.md"]
        sections = [docs.Section(label, []) for label in labels]
        paths = ["crates/a/spec/x/y/spec.md", "crates/a/b/spec/c/spec.md", "crates/a/spec/q/tests.md",
                 "crates/a/specrq/tests.md", "crates/a/spec/r/z/tests.md", "a/b.md", "a/b/c.md", "b/c.md", "b/x/y/c.md",
                 "crates/a/spec/q/x.md", "crates/a/spec/ref/x.md", "crates/a/spec/refs/v/x.md", "crates/a/b/spec/q/x.md"]
        matched = {p: [i for i, s in enumerate(sections) if s.match(p)] for p in paths}
        self.assertEqual(matched["crates/a/spec/x/y/spec.md"], [0], "without `**` Vale's `*` spans components")
        self.assertEqual(matched["crates/a/spec/q/tests.md"], [1], "without `**` a class matches `/` too")
        self.assertEqual(matched["crates/a/spec/ref/x.md"], [], "with `**` a class stays in one component")
        self.assertEqual(vale_reading(self, sections, paths), matched)


class ValeTest(unittest.TestCase):
    def test_every_switched_on_file_is_checked_and_no_other(self):
        repo = vale_repo(self, {".vale.ini": ON.replace("specs/**/*.md", "specs/architecture/**/*.md") +
                                "[specs/planned/**/*.md]\nBasedOnStyles =\n",
                                "docs/a.md": HIT, "specs/architecture/b.md": HIT, "specs/planned/c.md": HIT})
        files = docs.vale_files(str(repo.root))
        self.assertEqual(files, ["docs/a.md", "specs/architecture/b.md"])
        ok, _, log = run_vale(repo.root, files)
        self.assertFalse(ok)
        self.assertEqual(sorted(log.splitlines()), [f"docs/a.md:3:32:{LATIN}", f"specs/architecture/b.md:3:32:{LATIN}"])

    def test_switched_off_a_file_is_not_checked(self):
        repo = vale_repo(self, {".vale.ini": OFF, "docs/a.md": HIT})
        self.assertEqual(docs.vale_files(str(repo.root)), [])
        repo = vale_repo(self, {"docs/a.md": HIT})
        self.assertEqual(docs.vale_files(str(repo.root)), [], "no .vale.ini")

    def test_settings_of_the_worktree_count(self):
        rule = "extends: existence\nmessage: \"'%s' found\"\nlevel: error\nscope: text\ntokens:\n  - engine\n"
        repo = vale_repo(self, {".vale.ini": ON, "docs/a.md": CLEAN})
        self.assertTrue(run_vale(repo.root, ["docs/a.md"])[0])
        repo.write({"styles/Sim/Engine.yml": rule})  # uncommitted
        ok, _, log = run_vale(repo.root, ["docs/a.md"])
        self.assertFalse(ok)
        self.assertEqual(log.splitlines(), ["docs/a.md:3:5:Sim.Engine:'engine' found"])
        clean = repo.root.parent / "clean"
        git(repo.root.parent, "clone", "-q", str(repo.root), str(clean))
        self.assertTrue(run_vale(clean, ["docs/a.md"])[0], "a clean checkout has HEAD's styles/")

    def test_every_alert_fails(self):
        rule = "extends: existence\nmessage: \"'%s' found\"\nlevel: suggestion\nscope: text\ntokens:\n  - engine\n"
        root = copy_tree(self, {"docs/a.md": CLEAN})
        (root / "styles/Sim/Engine.yml").write_text(rule)
        ok, detail, log = run_vale(root, ["docs/a.md"])
        self.assertFalse(ok)
        self.assertEqual(log.splitlines(), ["docs/a.md:3:5:Sim.Engine:'engine' found"])
        self.assertIn("docs/a.md:3:5:Sim.Engine:'engine' found", detail)
        self.assertIn("(log: target/gate-logs/12-vale.log)", detail)

    def test_section_refs_and_emoji(self):
        text = "# Notes\n\nSee `gates.md` §2 for the rule.\n\nThe end 😀.\n"
        ok, _, log = run_vale(copy_tree(self, {"docs/a.md": text}), ["docs/a.md"])
        self.assertFalse(ok)
        self.assertEqual({line.split(":")[3] for line in log.splitlines()}, {"Sim.SectionRefs", "Sim.Emoji"})

    def test_dated_text(self):
        text = "# Notes\n\nOn 2026-10-30 it changed.\n"
        ok, _, log = run_vale(copy_tree(self, {"docs/a.md": text}), ["docs/a.md"])
        self.assertFalse(ok)
        self.assertIn("Sim.Dated", rules_by_file(log)["docs/a.md"])

    def test_american_spelling(self):
        root = copy_tree(self, {"docs/a.md": "# Notes\n\nThe behaviour and the behavior of Cranelift and sim-engine.\n"})
        ok, _, log = run_vale(root, ["docs/a.md"])
        self.assertFalse(ok)
        self.assertEqual(rules_by_file(log)["docs/a.md"], ["Vale.Spelling"])
        self.assertIn(":3:", log.splitlines()[0])
        self.assertIn("behaviour", (root / "docs/a.md").read_text())

    def test_stated_rules_stay_off(self):
        text = "# Notes\n\nThe block (a part) runs quickly-built code; it ends.\n"
        ok, _, log = run_vale(copy_tree(self, {"docs/a.md": text}), ["docs/a.md"])
        self.assertEqual((ok, log), (True, "no alert"))

    def test_vocabulary_accepts_project_terms(self):
        vocab = REPO / "styles/config/vocabularies/Sim/accept.txt"
        self.assertIn("Cranelift", vocab.read_text().split())
        text = "# sim-ir\n\nThe Cranelift and cranelift backend.\n\n## The Cranelift tier\n"
        root = copy_tree(self, {"docs/a.md": text})
        self.assertEqual(run_vale(root, ["docs/a.md"]), (True, "1 file", "no alert"))
        committed = (REPO / docs.VALE_INI).read_text()
        root = copy_tree(self, {"docs/a.md": text}, vale=committed.replace("Vocab = Sim\n", ""))
        self.assertIn("Vale.Spelling", rules_by_file(run_vale(root, ["docs/a.md"])[2])["docs/a.md"])

    def test_the_one_allowlist_covers_acronyms_and_word_list(self):
        # Google.Acronyms flags an unexplained acronym; Google.WordList flags "cellular data" in favor of another term.
        acronym, listed = "# Notes\n\nThe XQZW runs.\n", "# Notes\n\nIt uses cellular data.\n"
        for text, rule, word in ((acronym, "Google.Acronyms", "XQZW"), (listed, "Google.WordList", "cellular data")):
            root = copy_tree(self, {"docs/a.md": text})
            self.assertIn(rule, rules_by_file(run_vale(root, ["docs/a.md"])[2])["docs/a.md"], word)
            root = copy_tree(self, {"docs/a.md": text}, vocabulary=[word])
            self.assertNotIn(rule, rules_by_file(run_vale(root, ["docs/a.md"])[2])["docs/a.md"], word)

    def test_unknown_rule_key(self):
        committed = (REPO / docs.VALE_INI).read_text()
        vale = committed.replace("Google.Parens = NO\n", "Google.Parens = NO\nGoogle.Parenz = NO\n"
                                                         "Vale.Spellin[dictionaries] = en_US\n", 1)
        ok, detail, log = run_vale(copy_tree(self, {"docs/a.md": CLEAN}, vale=vale), ["docs/a.md"])
        self.assertFalse(ok)
        self.assertEqual(log.splitlines(), ["vale: .vale.ini [docs/**/*.md]: unknown rule Google.Parenz",
                                            "vale: .vale.ini [docs/**/*.md]: unknown rule Vale.Spellin[dictionaries]"])
        self.assertEqual(detail, "2 unknown rules: vale: .vale.ini [docs/**/*.md]: unknown rule Google.Parenz "
                                 "(log: target/gate-logs/12-vale.log)")

    def test_missing_tool(self):
        root = copy_tree(self, {"docs/a.md": CLEAN})
        self.assertEqual(docs.vale_check(str(root), ["docs/a.md"], docs.vale_installation()[0], "no-such-vale-binary"),
                         (False, "vale: binary missing; install it with ./x tools",
                          "vale: binary missing; install it with ./x tools"))
        home = root / "home"
        shutil.copytree(docs.vale_installation()[0], home)
        (home / "dictionaries/en_US.aff").unlink()
        ok, detail, _ = docs.vale_check(str(root), ["docs/a.md"], str(home), docs.vale_installation()[1])
        self.assertEqual((ok, detail), (False, "vale: en_US dictionary missing; install it with ./x tools"))
        shutil.rmtree(home / "styles/Google")
        ok, detail, _ = docs.vale_check(str(root), ["docs/a.md"], str(home), docs.vale_installation()[1])
        self.assertEqual((ok, detail), (False, "vale: Google style package missing; install it with ./x tools"))
        self.assertFalse((root / docs.VALE_STYLES).exists(), "refused before the first change")

    def test_no_file_to_check_fails_before_vale_runs(self):
        root = copy_tree(self, {"docs/a.md": CLEAN})
        line = "vale: no file to check; .vale.ini switches none on"
        self.assertEqual(docs.vale_check(str(root), [], *docs.vale_installation()), (False, line, line))

    def test_no_runtime_fetch(self):
        top, _ = docs.ini_parse((REPO / docs.VALE_INI).read_text())
        self.assertEqual(dict(top), {"StylesPath": "target/vale/styles", "MinAlertLevel": "suggestion", "Vocab": "Sim"})
        root = copy_tree(self, {"docs/a.md": CLEAN})
        self.assertTrue(run_vale(root, ["docs/a.md"])[0])
        styles = root / docs.VALE_STYLES
        self.assertEqual(sorted(p.name for p in styles.iterdir()), ["Google", "Sim", "config"])
        self.assertEqual(sorted(p.name for p in (styles / "config/dictionaries").iterdir()), ["en_US.aff", "en_US.dic"])
        self.assertTrue((styles / "Sim/Dated.yml").is_file())
        self.assertFalse(os.path.exists(root / "styles/Google"), "the package comes from the image")


if __name__ == "__main__":
    unittest.main()
