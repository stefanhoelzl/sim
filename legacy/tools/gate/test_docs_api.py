"""Tests of the doc build of the legacy gate statement 9 (docs_legacy.doc_build_check, moved from tools/gate/) and the
crate groups file: rules DOCS-01..24, 45-47. They run on temporary git repositories built from DOCFX (testdata/docfx/), with the real cargo of the dev container; the
real-data rules (R) on a temporary clone of this repository (RealDocsTest, a class with a longer time limit)."""
import pathlib, re, subprocess, tempfile, tomllib, unittest
from unittest import mock

from docs_api_testlib import (DOCFX, REAL_CACHE, REPO, commit_all, edit, env_with_target, git, item_commits, make_repo,
                              real_clone, tempdir)
import crate_groups_legacy as crate_groups  # noqa: E402 (this directory)
import mutants  # noqa: E402 (tools/gate/, on the path through docs_api_testlib)
import docs_legacy as docs  # noqa: E402

HERE = REPO / "tools/gate"  # the gate's modules and fixtures

FINDING = re.compile(r"^(\d+) findings?: (\S+):(\d+): (\S+): (.+) \(log: target/gate-logs/09-docs\.log\)$")
# The model API at the item's last commit, the commit of the real clone (RealDocsTest), and in the repository.
ITEM_MODEL_API = ["sim-types", "sim-time", "sim-periph", "sim-regs-macro", "sim-iface"]
MODEL_API = [*ITEM_MODEL_API, "sim-armv8m-bus"]


class CargoSpy:
    """subprocess.run that records the `cargo doc` calls (argv, env) and runs every call for real."""

    def __init__(self):
        self.calls, self.real = [], subprocess.run

    def __call__(self, argv, *args, **kwargs):
        if list(argv[:2]) == ["cargo", "doc"]:
            self.calls.append((list(argv), kwargs.get("env")))
        return self.real(argv, *args, **kwargs)


class DocsStageTest(unittest.TestCase):
    """docs-api on DOCFX: each test changes one thing."""
    TIME_LIMIT_SECONDS = 60.0  # real cargo doc runs on a fresh fixture copy

    def setUp(self):
        self.repo = make_repo(tempdir(self))
        self.lib = self.repo / "fx-api/src/lib.rs"

    def stage(self, environ=None):
        spy = CargoSpy()
        with mock.patch("subprocess.run", spy):
            ok, detail, log = docs.doc_build_check(self.repo,
                                                     environ=environ or env_with_target(self.repo / "target"))
        return ok, detail, log, spy.calls

    def append(self, path, text):
        path.write_text(path.read_text() + text)

    def test_DOCS_01_missing_doc_fails(self):
        self.append(self.lib, "\npub fn f() {}\n")
        line = self.lib.read_text().splitlines().index("pub fn f() {}") + 1
        ok, detail, _, _ = self.stage()
        self.assertFalse(ok)
        m = FINDING.match(detail)
        self.assertTrue(m, detail)
        self.assertEqual(m.groups()[:4], ("1", "fx-api/src/lib.rs", str(line), "missing_docs"))

    def test_DOCS_02_private_undocumented_passes(self):
        self.append(self.lib, "\nfn private() {}\n\npub(crate) fn crate_only() {}\n")
        ok, detail, _, _ = self.stage()
        self.assertTrue(ok, detail)

    def test_DOCS_03_broken_link_fails(self):
        self.append(self.lib, "\n/// See [`Nope`].\npub fn g() {}\n")
        ok, detail, _, _ = self.stage()
        self.assertFalse(ok)
        self.assertIn("rustdoc::broken_intra_doc_links", detail)
        self.assertIn("`Nope`", detail)

    def test_DOCS_04_readme_broken_link_fails(self):
        readme = self.repo / "fx-api/README.md"
        self.append(readme, "See [`Missing`].\n")
        ok, detail, _, _ = self.stage()
        self.assertFalse(ok)
        self.assertIn("`Missing`", detail)
        self.assertIn("fx-api/README.md", detail)
        edit(readme, "[`Missing`]", "[`add`]")
        ok, detail, _, _ = self.stage()
        self.assertTrue(ok, detail)

    def test_DOCS_05_guide_page_link_fails(self):
        self.append(self.repo / "fx-api/src/guide.md", "Gone: [`fx_api::Gone`].\n")
        ok, detail, _, _ = self.stage()
        self.assertFalse(ok)
        self.assertIn("Gone", detail)

    def break_other(self):
        self.append(self.repo / "fx-other/src/lib.rs", "\n/// See [`Nowhere`].\npub fn two() -> u32 {\n    2\n}\n")
        self.append(self.repo / "fx-other/README.md", "See [`Elsewhere`].\n")

    def test_DOCS_06_other_group_ignored(self):
        self.break_other()
        ok, detail, _, _ = self.stage()
        self.assertTrue(ok, detail)

    def test_DOCS_07_scope_follows_groups(self):
        self.break_other()
        commit_all(self.repo)
        ok, detail, _, calls = self.stage()
        self.assertTrue(ok, detail)
        self.assertEqual(self.crates(calls), ["fx-api", "fx-api2"])
        groups = self.repo / crate_groups.GROUPS_FILE
        edit(groups, 'crates = ["fx-api", "fx-api2"]', 'crates = ["fx-api", "fx-api2", "fx-other"]')
        edit(groups, '[groups.other]\ncrates = ["fx-other"]\n', "")
        commit_all(self.repo)
        ok, detail, _, calls = self.stage()
        self.assertFalse(ok)
        self.assertTrue(detail.startswith("2 findings: fx-other/"), detail)  # the README link and `Nowhere`
        self.assertEqual(self.crates(calls), ["fx-api", "fx-api2", "fx-other"])

    @staticmethod
    def crates(calls):
        (argv, _), = calls
        return [argv[i + 1] for i, a in enumerate(argv) if a == "-p"]

    def test_DOCS_08_command_shape(self):
        before = git(self.repo, "status", "--porcelain", "--untracked-files=all")
        environ = {**env_with_target(self.repo / "target"), "RUSTC_BOOTSTRAP": "1", "RUSTDOCFLAGS": "-D warnings"}
        ok, detail, _, calls = self.stage(environ=environ)
        self.assertTrue(ok, detail)
        (argv, env), = calls
        self.assertEqual(argv[:3], ["cargo", "doc", "--no-deps"])
        self.assertEqual(self.crates(calls), ["fx-api", "fx-api2"])
        self.assertFalse(any(a.startswith("+") for a in argv))  # no toolchain override: rust-toolchain / the image's
        self.assertEqual(env["RUSTDOCFLAGS"], "-D missing_docs -D rustdoc::broken_intra_doc_links")
        self.assertNotIn("warnings", env["RUSTDOCFLAGS"])
        self.assertNotIn("RUSTC_BOOTSTRAP", env)
        self.assertEqual(git(self.repo, "status", "--porcelain", "--untracked-files=all"), before)
        self.assertTrue((self.repo / "target/doc/fx_api/index.html").is_file())

    def test_DOCS_09_other_rustdoc_lint_passes(self):
        self.append(self.lib, "\n/// See https://example.com for more.\npub fn h() {}\n")
        ok, detail, log, _ = self.stage()
        self.assertTrue(ok, detail)
        self.assertIn("bare_urls", log)  # a warning in the log, no failure

    def test_DOCS_10_all_crates_reported(self):
        self.append(self.lib, "\n/// See [`Nope`].\npub fn g() {}\n")
        self.append(self.repo / "fx-api2/src/lib.rs", "\npub fn h() {}\n")
        ok, detail, log, _ = self.stage()
        self.assertFalse(ok)
        self.assertTrue(detail.startswith("2 findings: "), detail)
        self.assertIn("unresolved link to `Nope`", log)
        self.assertIn("missing documentation for a function", log)

    def test_DOCS_11_one_line_error(self):
        cases = {"missing": ("\npub fn f() {}\n", "missing_docs"),
                 "link": ("\n/// See [`Nope`].\npub fn g() {}\n", "rustdoc::broken_intra_doc_links"),
                 "compile": ("\n/// Broken: rustdoc checks signatures, not bodies.\npub fn k(_: UndefinedType) {}\n",
                             "error[E0425]")}
        for name, (text, kind) in cases.items():
            with self.subTest(name):
                self.lib.write_text((DOCFX / "fx-api/src/lib.rs").read_text() + text)
                ok, detail, log, _ = self.stage()
                self.assertFalse(ok)
                self.assertNotIn("\n", detail)
                m = FINDING.match(detail)
                self.assertTrue(m, detail)
                self.assertEqual(m.group(4), kind)
                self.assertIn("$ RUSTDOCFLAGS=", log)
                self.assertIn("-->", log)  # rustc's rendered diagnostics are in the log
        with self.subTest("two crates"):
            self.lib.write_text((DOCFX / "fx-api/src/lib.rs").read_text() + cases["link"][0])
            self.append(self.repo / "fx-api2/src/lib.rs", "\npub fn h() {}\n")
            self.assertTrue(self.stage()[1].startswith("2 findings: "))

    def test_DOCS_17_groups_errors(self):
        groups = self.repo / crate_groups.GROUPS_FILE
        edit(groups, "[groups.model-api]", "[groups.api]")
        commit_all(self.repo)
        ok, detail, _, calls = self.stage()
        self.assertEqual((ok, calls), (False, []))
        self.assertEqual(detail, "tools/gate/crate-groups.toml: no [groups.model-api]")
        edit(groups, "[groups.api]", "[groups.model-api]")
        edit(groups, '"fx-api2"]', '"fx-api2", "fx-gone"]')
        commit_all(self.repo)
        ok, detail, _, calls = self.stage()
        self.assertEqual((ok, calls), (False, []))
        self.assertIn("tools/gate/crate-groups.toml", detail)
        self.assertIn("fx-gone", detail)
        self.assertNotIn("\n", detail)



class ClippyTest(unittest.TestCase):
    TIME_LIMIT_SECONDS = 60.0

    def test_DOCS_15_clippy_still_enforces(self):
        workspace = tomllib.loads((REPO / "Cargo.toml").read_text())
        self.assertIn(workspace["workspace"]["lints"]["rust"]["missing_docs"], ("warn", "deny"))
        repo = make_repo(tempdir(self))
        (repo / "fx-api/src/lib.rs").write_text((repo / "fx-api/src/lib.rs").read_text() + "\npub fn f() {}\n")
        r = subprocess.run(["cargo", "clippy", "-p", "fx-api", "--", "-D", "warnings"], cwd=repo, capture_output=True,
                           text=True, env=env_with_target(repo / "target"))
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("missing documentation for a function", r.stderr)


class GroupsFileTest(unittest.TestCase):
    def test_DOCS_19_rename_file(self):
        clone = real_clone(tempdir(self))
        self.assertTrue((clone / "tools/gate/crate-groups.toml").is_file())
        old_name = "tools/gate/" + "mutants" + "-groups.toml"
        self.assertFalse((clone / old_name).exists())
        renamed = git(clone, "log", "--format=%H", "--diff-filter=D", "-M", "--", old_name).split()
        self.assertTrue(renamed, "the old file was never renamed")
        sha = renamed[-1]
        status = git(clone, "diff", "-M", "--name-status", f"{sha}^", sha, "--", old_name,
                     "tools/gate/crate-groups.toml")
        self.assertRegex(status, rf"^R\d+\t{re.escape(old_name)}\ttools/gate/crate-groups.toml$")
        old = crate_groups.parse(git(clone, "show", f"{sha}^:{old_name}"))
        new = crate_groups.parse(git(clone, "show", f"{sha}:tools/gate/crate-groups.toml"))
        self.assertEqual(old, new)

    def test_DOCS_20_rename_no_stale_name(self):
        hits = subprocess.run(["git", "grep", "-n", "mutants" + "-groups", "--", ":!ops"], cwd=REPO,
                              capture_output=True, text=True)
        # a line that tells of the rename (the design's protected-changes table and its fixture copies) is no stale use
        self.assertEqual([l for l in hits.stdout.splitlines() if "renamed from" not in l], [])
        self.assertEqual(mutants.GROUPS_FILE, "tools/gate/crate-groups.toml")
        self.assertTrue((HERE / "testdata/rustfx/tools/gate/crate-groups.toml").is_file())
        self.assertIn("crate-groups.toml", mutants.__doc__)

    def test_DOCS_22_one_groups_reader(self):
        repo = make_repo(tempdir(self))
        edit(repo / crate_groups.GROUPS_FILE, 'crates = ["fx-api", "fx-api2"]', 'crates = ["fx-api"]')
        commit_all(repo)
        spy = CargoSpy()
        with mock.patch("subprocess.run", spy):
            ok, detail, _ = docs.doc_build_check(repo, environ=env_with_target(repo / "target"))
        self.assertTrue(ok, detail)
        self.assertEqual(DocsStageTest.crates(spy.calls), ["fx-api"])
        # one loader: no reader parses the file on its own
        for module in ("docs.py", "mutants.py"):
            source = (HERE / module).read_text()
            self.assertIn("crate_groups.", source, module)
            self.assertNotIn("crate-groups.toml\").read_text", source, module)
        modules = [p for p in HERE.glob("*.py") if not p.name.startswith("test_")]
        self.assertEqual([p.name for p in modules if '"tools/gate/crate-groups.toml"' in p.read_text()],
                         ["crate_groups.py"])

    def test_DOCS_23_groups_header(self):
        header = "".join(l for l in (REPO / crate_groups.GROUPS_FILE).read_text().splitlines(keepends=True)
                         if l.startswith("#"))
        for reader in ("./x mutants", "doc build", "./x docs-gen"):
            self.assertIn(reader, header)
        self.assertNotIn("item 2b", header)

    def test_DOCS_24_real_groups(self):
        groups = crate_groups.read(REPO)
        members = crate_groups.all_members(REPO, groups)
        listed = [c for g in groups.values() for c in g["crates"]]
        self.assertEqual(sorted(listed), sorted(members))
        self.assertEqual(len(listed), len(set(listed)))
        self.assertEqual(crate_groups.model_api(groups, members), MODEL_API)
        self.assertEqual(sorted(groups["test-tools"]["crates"]), ["oracle-unicorn", "sim-docs-tests", "sim-harness",
                                                                     "sim-l1-format"])
        self.assertEqual(crate_groups.cli_binaries(REPO), ["sim", "u585-full", "u585-cpu-only", "armcm33"])


# --- real data (a temporary clone of this repository) ---------------------------------------------------------------

class RealDocsTest(unittest.TestCase):
    """docs-api and the selection on a temporary clone at this item's last commit (DOCS-45..47, 61, 62)."""
    TIME_LIMIT_SECONDS = 600.0
    clone = None

    @classmethod
    def setUpClass(cls):
        cls.tmp = tempfile.TemporaryDirectory()
        cls.clone = real_clone(cls.tmp.name)
        cls.base, cls.end = item_commits(cls.clone)

    @classmethod
    def tearDownClass(cls):
        cls.tmp.cleanup()

    def environ(self):
        REAL_CACHE.mkdir(parents=True, exist_ok=True)
        return env_with_target(REAL_CACHE)

    def test_DOCS_45_real_docs_api_passes(self):
        spy = CargoSpy()
        with mock.patch("subprocess.run", spy):
            ok, detail, _ = docs.doc_build_check(self.clone, environ=self.environ())
        self.assertTrue(ok, detail)
        self.assertEqual(DocsStageTest.crates(spy.calls), ITEM_MODEL_API)

    def test_DOCS_46_real_findings_fixed(self):
        recorded = (pathlib.Path(__file__).resolve().parent / "testdata/docs/start-findings.txt").read_text().splitlines()
        self.assertTrue(recorded)
        changed = set(git(self.clone, "diff", "--name-only", self.base, self.end).split())
        for line in recorded:
            path = line.split(":", 1)[0]
            self.assertIn(path, changed, line)
        ok, detail, log = docs.doc_build_check(self.clone, environ=self.environ())
        self.assertTrue(ok, detail)
        for line in recorded:
            message = line.split(": ", 2)[-1]
            self.assertNotIn(message, log, line)

    def test_DOCS_47_no_suppression(self):
        diff = git(self.clone, "diff", "-U0", self.base, self.end, "--",
                   *[f"crates/{c}" for c in ITEM_MODEL_API])
        added = [l[1:] for l in diff.splitlines() if l.startswith("+") and not l.startswith("+++")]
        for line in added:
            self.assertNotRegex(line, r"(allow|expect)\s*\(\s*(missing_docs|rustdoc::)", line)
            self.assertNotIn("doc(hidden)", line)
            self.assertNotRegex(line, r"#!\[doc\s*\(", line)

    def test_DOCS_49_real_doctests(self):
        r = subprocess.run(["cargo", "test", "--doc", "--offline", *[a for c in ITEM_MODEL_API for a in ("-p", c)]],
                           cwd=self.clone, capture_output=True, text=True, env=self.environ())
        self.assertEqual(r.returncode, 0, (r.stdout + r.stderr)[-3000:])
        self.assertIn("test result: ok", r.stdout)



if __name__ == "__main__":
    unittest.main()
