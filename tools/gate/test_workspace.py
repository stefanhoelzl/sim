"""Oracle tests of the workspace data reader (tools/gate/workspace.py) and of `crates_of` (tools/gate/change.py),
feature 3, task 3 (specs/planned/process-tooling/gate-tiers.md, "Concepts": Workspace, Workspace data, Change).

The interface these tests fix:

`workspace.discover(root)` -> list of str
    The directory, relative to ROOT ("" for ROOT itself), of every `Cargo.toml` under ROOT whose TOML has a `workspace`
    table, sorted. It walks the file system (an untracked workspace counts) and leaves out ROOT's `legacy/`, every
    directory named `testdata` or `target` at any depth, and `.git`. A manifest it reads that isn't TOML is a
    WorkspaceError.

`workspace.load(root, ws_dir)` -> Workspace
    The workspace in the directory WS_DIR of the working tree ROOT ("" for the root workspace). Members and their
    dependencies come from the manifests, not from `cargo metadata`: the explicit paths of `[workspace] members`, each
    with the `[package] name` of its `Cargo.toml`. The fields:
    - `dir`: WS_DIR;
    - `members`: {package name: its manifest directory, relative to ROOT};
    - `deps`: {package name: set of the members it depends on}, from `dependencies`, `dev-dependencies`, and
      `build-dependencies`, plain or under `target.<cfg>.`; a dependency is a member by its key or, when renamed, by
      its `package`, whether it is declared with `path` or with `workspace = true`;
    - from `[workspace.metadata.gate]`, whose keys are kebab-case in TOML and snake_case here:
      - `platforms`: list of target triples to type-check;
      - `target`: the triple the target-only binaries build for (a string), or None;
      - `target_only`: list of the binaries that build for the target only;
      - `coverage_exempt`: list of the binaries outside coverage (an allow-list);
      - `layers`: the `layers` table as given (today's layers.toml content: `allowed`, `rules`);
      - `mutant_groups`: {group: {"crates": [...], "test_packages": [...]}}, `test-packages` required;
      - `perf_runners`: {runner: its table}, `crates` required; the runner's other keys kept as given;
      - `boards`: {board crate: {"cases": {case: its table}}}; a case has `kind` (one of "load", "verify", "l4"),
        `crates`, and `boot` (a bool, False when absent; the cases with it are an allow-list), and its other keys kept
        as given;
      - `generators`: {name: {"command": [...], "inputs": [...], "outputs": [...]}}, all three required; inputs and
        outputs are globs relative to ROOT;
      - `doc_examples`: the crate whose doctests run the Markdown examples, or None;
      - `inputs`: {crate: list of globs relative to ROOT}, the files outside its directory that the crate reads.
      An absent key is empty ([], {}, or None).
    All of it, the allow-lists included, comes from the working tree at ROOT, uncommitted changes included, as the
    gate builds it.
    Every crate the data names (the lists, groups, runners, board keys and cases, `doc-examples`, the keys of
    `inputs`) is a member of the working tree.
    Malformed data is a WorkspaceError whose text is one line, `<path relative to ROOT>: <reason>`, naming the
    manifest at fault: TOML that doesn't parse, a member without its manifest or its package name, a value of the
    wrong type, an unknown key of `[workspace.metadata.gate]`, a missing required key, an unknown case kind, or a
    crate that is no member.

`workspace.allow_list_changes(root, ws_dir, base)` -> sorted list of str
    The entries added to or removed from the workspace's allow-lists between its manifest at the commit BASE
    (`git show BASE:<ws_dir>/Cargo.toml`) and the working tree's, one line each: `added coverage_exempt: <binary>`,
    `removed coverage_exempt: <binary>`, `added boot: <board>/<case>`, `removed boot: <board>/<case>`. A list (or
    the manifest) absent at BASE counts as empty, so its first introduction shows every entry as added. A case that
    keeps `boot = true` under its board and name is unchanged; a case the branch adds with `boot = true` is added,
    and one it deletes while it had `boot = true` is removed. The gate prints these lines in its summary under
    "allow-list changes", a flag for the reviewer and the human, not a failure. The working tree's data is read and
    checked as `load` does; the base's is parsed only for these two lists.

`change.crates_of(ws, paths)` -> sorted list of str
    The members of the Workspace WS that PATHS (relative to the repository root) touch: each path's owner, the member
    whose manifest directory is the longest one holding it, and each member whose `inputs` match it; then every
    member that depends on one of them, transitively. All members when a path is workspace-wide: `Cargo.toml`,
    `Cargo.lock`, and `deny.toml` in the workspace's directory; `.cargo/**`, `rust-toolchain.toml`, and `clippy.toml`
    in the workspace's directory or any directory above it up to the root (cargo, rustup, and clippy look up the
    tree); and the repository's `tests/**` and `env/**`. A path no rule matches touches nothing.

The fixture testdata/workspace/ holds two workspaces, the root one (six crates, one nested in another's directory) and
fw/; each test copies it into a temporary git repository, whose first commit is the base. Run with
`./x test-tools tools/gate/test_workspace.py`."""
import pathlib, shutil, subprocess, tempfile, unittest

import change, workspace

FIXTURE = pathlib.Path(__file__).resolve().parent / "testdata/workspace"
ROOT_CRATES = ["fx-app", "fx-app-bench", "fx-core", "fx-io", "fx-lone", "fx-tool"]
FW_CRATES = ["fx-cli", "fx-probe", "fx-proto"]


def git(cwd, *args):
    return subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@x", "-c", "commit.gpgsign=false", *args],
                          cwd=cwd, check=True, capture_output=True, text=True, timeout=60).stdout.strip()


class FixtureCase(unittest.TestCase):
    """A temporary git repository holding a copy of the fixture, committed once; that commit is self.base."""

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = pathlib.Path(tmp.name) / "repo"
        shutil.copytree(FIXTURE, self.root)
        git(self.root, "init", "-q", "-b", "main")
        self.commit("base")
        self.base = git(self.root, "rev-parse", "HEAD")

    def commit(self, message):
        git(self.root, "add", "-A")
        git(self.root, "commit", "-q", "--allow-empty", "-m", message)

    def write(self, path, text):
        (self.root / path).parent.mkdir(parents=True, exist_ok=True)
        (self.root / path).write_text(text)

    def edit(self, path, old, new):
        """Replace OLD by NEW in the file PATH; OLD must be there."""
        text = (self.root / path).read_text()
        self.assertIn(old, text, f"fixture {path} lost {old!r}")
        self.write(path, text.replace(old, new, 1))

    def load(self, ws_dir=""):
        return workspace.load(self.root, ws_dir)


class DiscoverTest(FixtureCase):
    def test_every_workspace_manifest_sorted_and_member_manifests_left_out(self):
        self.assertEqual(workspace.discover(self.root), ["", "fw"])

    def test_an_untracked_workspace_counts(self):
        self.write("hardware/new/Cargo.toml", "[workspace]\nmembers = []\n")
        self.assertEqual(workspace.discover(self.root), ["", "fw", "hardware/new"])

    def test_legacy_testdata_and_target_are_left_out(self):
        for path in ("legacy/Cargo.toml", "legacy/inner/Cargo.toml", "tools/gate/testdata/ws/Cargo.toml",
                     "testdata/Cargo.toml", "target/package/x/Cargo.toml", "fw/target/debug/y/Cargo.toml"):
            self.write(path, "[workspace]\nmembers = []\n")
        self.assertEqual(workspace.discover(self.root), ["", "fw"])


class LoadTest(FixtureCase):
    def test_members_by_manifest_directory_relative_to_the_root(self):
        self.assertEqual(self.load().members, {
            "fx-core": "crates/fx-core", "fx-io": "crates/fx-io", "fx-app": "crates/fx-app",
            "fx-app-bench": "crates/fx-app/bench", "fx-tool": "crates/fx-tool", "fx-lone": "crates/fx-lone"})
        fw = self.load("fw")
        self.assertEqual(fw.dir, "fw")
        self.assertEqual(fw.members, {"fx-proto": "fw/fx-proto", "fx-probe": "fw/fx-probe", "fx-cli": "fw/fx-cli"})

    def test_dependencies_of_every_kind_among_members(self):
        self.assertEqual(self.load().deps, {
            "fx-core": set(), "fx-io": {"fx-core"},  # workspace = true
            "fx-app": {"fx-io"},  # dev-dependency by path
            "fx-app-bench": {"fx-app"},  # build-dependency
            "fx-tool": {"fx-core"},  # target-specific, renamed by `package`
            "fx-lone": set()})

    def test_the_gate_data(self):
        ws = self.load()
        self.assertEqual(ws.platforms, ["x86_64-pc-windows-msvc", "aarch64-apple-darwin"])
        self.assertEqual(ws.coverage_exempt, ["fx-tool"])
        self.assertEqual(ws.doc_examples, "fx-app")
        self.assertEqual(ws.inputs, {"fx-io": ["specs/io/**", "corpus/io.toml"]})
        self.assertEqual(ws.layers, {
            "allowed": {"fx-core": [], "fx-io": ["fx-core"], "fx-app": ["fx-io"], "fx-app-bench": ["fx-app"],
                        "fx-tool": ["fx-core"], "fx-lone": []},
            "rules": {"harness_only": ["fx-tool"]}})
        self.assertEqual(ws.mutant_groups,
                         {"core": {"crates": ["fx-core", "fx-io"], "test_packages": ["fx-core", "fx-io", "fx-app"]}})
        self.assertEqual(ws.perf_runners,
                         {"app-bench": {"crates": ["fx-core", "fx-app"], "example": "perf_runner", "profile": "gate"}})
        self.assertEqual(ws.boards, {"fx-app": {"cases": {
            "blink": {"kind": "l4", "crates": ["fx-app", "fx-io"], "boot": True, "budget": "50ms"},
            "load-image": {"kind": "load", "crates": ["fx-app"], "boot": False},
            "sum": {"kind": "verify", "crates": ["fx-core"], "boot": False}}}})
        self.assertEqual(ws.generators, {"io-regs": {"command": ["./x", "regs"], "inputs": ["specs/io/**"],
                                                     "outputs": ["crates/fx-io/src/regs.rs"]}})

    def test_absent_keys_are_empty(self):
        fw = self.load("fw")
        self.assertEqual((fw.target, fw.target_only), ("thumbv8m.main-none-eabihf", ["fx-probe"]))
        self.assertEqual(fw.coverage_exempt, ["fx-probe", "fx-cli"])
        self.assertEqual(fw.mutant_groups, {"proto": {"crates": ["fx-proto"], "test_packages": ["fx-proto", "fx-cli"]}})
        self.assertEqual((fw.platforms, fw.layers, fw.perf_runners, fw.boards, fw.generators, fw.doc_examples, fw.inputs),
                         ([], {}, {}, {}, {}, None, {}))
        self.assertEqual((self.load().target, self.load().target_only), (None, []))


class AllowListTest(FixtureCase):
    NEW_CASE = '\n[workspace.metadata.gate.boards.fx-app.cases.new]\nkind = "l4"\ncrates = ["fx-app"]\nboot = true\n'

    def changes(self, ws_dir=""):
        return workspace.allow_list_changes(self.root, ws_dir, self.base)

    def test_the_allow_lists_come_from_the_working_tree(self):
        self.edit("Cargo.toml", 'coverage-exempt = ["fx-tool"]', 'coverage-exempt = ["fx-tool", "fx-lone"]')
        self.commit("exempt fx-lone")
        self.edit("Cargo.toml", 'kind = "load"\n', 'kind = "load"\nboot = true\n')  # uncommitted
        self.write("Cargo.toml", (self.root / "Cargo.toml").read_text() + self.NEW_CASE)
        ws = self.load()
        self.assertEqual(ws.coverage_exempt, ["fx-tool", "fx-lone"])
        cases = ws.boards["fx-app"]["cases"]
        self.assertEqual((cases["load-image"]["boot"], cases["new"]["boot"], cases["blink"]["boot"]), (True, True, True))

    def test_an_unchanged_tree_has_no_allow_list_changes(self):
        self.edit("Cargo.toml", 'platforms = ["x86_64-pc-windows-msvc", "aarch64-apple-darwin"]', "platforms = []")
        self.commit("other data")
        self.assertEqual((self.changes(), self.changes("fw")), ([], []))

    def test_added_and_removed_entries_sorted_uncommitted_ones_included(self):
        self.edit("Cargo.toml", 'coverage-exempt = ["fx-tool"]', 'coverage-exempt = ["fx-lone"]')
        self.edit("Cargo.toml", 'kind = "load"\n', 'kind = "load"\nboot = true\n')
        self.commit("swap the exempt binary, boot load-image")
        self.edit("Cargo.toml", "boot = true\n", "")  # blink's, uncommitted
        self.write("Cargo.toml", (self.root / "Cargo.toml").read_text() + self.NEW_CASE)
        self.assertEqual(self.changes(), [
            "added boot: fx-app/load-image", "added boot: fx-app/new", "added coverage_exempt: fx-lone",
            "removed boot: fx-app/blink", "removed coverage_exempt: fx-tool"])

    def test_a_deleted_case_with_boot_is_removed(self):
        block = ('[workspace.metadata.gate.boards.fx-app.cases.blink]\nkind = "l4"\ncrates = ["fx-app", "fx-io"]\n'
                 'boot = true\nbudget = "50ms"\n')
        self.edit("Cargo.toml", block, "")
        self.edit("Cargo.toml", 'crates = ["fx-core"]\nboot = false', 'crates = ["fx-core"]')  # unchanged: false, absent
        self.commit("no blink")
        self.assertEqual(self.changes(), ["removed boot: fx-app/blink"])

    def test_a_list_absent_at_the_base_shows_every_entry_added(self):
        self.edit("Cargo.toml", 'coverage-exempt = ["fx-tool"]\n', "")
        self.commit("no exempt list")
        self.base = git(self.root, "rev-parse", "HEAD")
        self.edit("Cargo.toml", 'doc-examples = "fx-app"\n', 'doc-examples = "fx-app"\ncoverage-exempt = ["fx-tool"]\n')
        self.commit("exempt list back")
        self.assertEqual(self.changes(), ["added coverage_exempt: fx-tool"])

    def test_a_workspace_absent_at_the_base_shows_every_entry_added(self):
        git(self.root, "rm", "-q", "-r", "--cached", "fw")
        git(self.root, "commit", "-q", "-m", "no fw")  # fw/ stays in the working tree, untracked
        self.base = git(self.root, "rev-parse", "HEAD")
        self.commit("fw back")
        self.assertEqual(self.changes("fw"), ["added coverage_exempt: fx-cli", "added coverage_exempt: fx-probe"])
        self.assertEqual(self.load("fw").coverage_exempt, ["fx-probe", "fx-cli"])

    def test_everything_else_comes_from_the_working_tree(self):
        self.edit("Cargo.toml", 'platforms = ["x86_64-pc-windows-msvc", "aarch64-apple-darwin"]',
                  'platforms = ["x86_64-apple-darwin"]')
        self.edit("Cargo.toml", 'fx-io = ["specs/io/**", "corpus/io.toml"]',
                  'fx-io = ["specs/io/**", "corpus/io.toml"]\nfx-lone = ["specs/lone.md"]')
        self.commit("platforms and inputs")
        self.edit("Cargo.toml", 'crates = ["fx-core", "fx-app"]', 'crates = ["fx-app"]')  # uncommitted
        ws = self.load()
        self.assertEqual(ws.platforms, ["x86_64-apple-darwin"])
        self.assertEqual(ws.inputs["fx-lone"], ["specs/lone.md"])
        self.assertEqual(ws.perf_runners["app-bench"]["crates"], ["fx-app"])


class ErrorTest(FixtureCase):
    BROKEN = [  # (what, file, old text, new text): each breaks one rule of the data
        ("toml", "Cargo.toml", "[workspace.metadata.gate]\n", "[workspace.metadata.gate\n"),
        ("type", "Cargo.toml", 'platforms = ["x86_64-pc-windows-msvc", "aarch64-apple-darwin"]', 'platforms = "x86"'),
        ("type", "Cargo.toml", 'doc-examples = "fx-app"', "doc-examples = 3"),
        ("unknown key", "Cargo.toml", 'coverage-exempt = ["fx-tool"]', 'coverage-exmpt = ["fx-tool"]'),
        ("kind", "Cargo.toml", 'kind = "verify"', 'kind = "boot"'),
        ("boot", "Cargo.toml", "boot = false", 'boot = "no"'),
        ("no member", "Cargo.toml", 'crates = ["fx-core", "fx-app"]', 'crates = ["fx-core", "fx-gone"]'),
        ("no member", "Cargo.toml", 'fx-io = ["specs/io/**", "corpus/io.toml"]', 'fx-gone = ["specs/io/**"]'),
        ("no member", "Cargo.toml", "[workspace.metadata.gate.boards.fx-app.cases.sum]",
         "[workspace.metadata.gate.boards.fx-gone.cases.sum]"),
        ("required", "Cargo.toml", 'test-packages = ["fx-core", "fx-io", "fx-app"]\n', ""),
        ("required", "Cargo.toml", 'command = ["./x", "regs"]\n', ""),
        ("required", "Cargo.toml", 'crates = ["fx-core", "fx-app"]\n', ""),
        ("member manifest", "crates/fx-lone/Cargo.toml", "", None),
        ("package name", "crates/fx-lone/Cargo.toml", 'name = "fx-lone"\n', ""),
        ("member toml", "crates/fx-lone/Cargo.toml", "[package]", "[package"),
    ]

    def test_malformed_data_is_one_line_naming_the_file(self):
        original = {p: (self.root / p).read_text() for p in ("Cargo.toml", "crates/fx-lone/Cargo.toml")}
        for what, path, old, new in self.BROKEN:
            with self.subTest(what=what, new=new):
                try:
                    if new is None:
                        (self.root / path).unlink()
                    else:
                        self.edit(path, old, new)
                    with self.assertRaises(workspace.WorkspaceError) as caught:
                        self.load()
                    message = str(caught.exception)
                    self.assertTrue(message.startswith(f"{path}: "), message)
                    self.assertNotIn("\n", message)
                    if what == "no member":
                        self.assertIn("fx-gone", message)
                finally:
                    for p, text in original.items():
                        self.write(p, text)

    def test_a_target_that_is_no_string_is_one_line_naming_the_file(self):
        self.edit("fw/Cargo.toml", 'target = "thumbv8m.main-none-eabihf"', 'target = ["thumbv8m.main-none-eabihf"]')
        with self.assertRaises(workspace.WorkspaceError) as caught:
            self.load("fw")
        message = str(caught.exception)
        self.assertTrue(message.startswith("fw/Cargo.toml: "), message)
        self.assertNotIn("\n", message)

    def test_a_broken_manifest_of_another_workspace_names_its_file(self):
        self.edit("fw/Cargo.toml", "[workspace]\n", "[workspace\n")
        with self.assertRaises(workspace.WorkspaceError) as caught:
            self.load("fw")
        self.assertTrue(str(caught.exception).startswith("fw/Cargo.toml: "), str(caught.exception))

    def test_discover_names_a_manifest_that_does_not_parse(self):
        self.write("hardware/broken/Cargo.toml", "[workspace\n")
        with self.assertRaises(workspace.WorkspaceError) as caught:
            workspace.discover(self.root)
        message = str(caught.exception)
        self.assertTrue(message.startswith("hardware/broken/Cargo.toml: "), message)
        self.assertNotIn("\n", message)


class CratesOfTest(FixtureCase):
    def setUp(self):
        super().setUp()
        self.ws, self.fw = self.load(), self.load("fw")

    def test_a_path_belongs_to_its_crate_and_its_reverse_dependents(self):
        self.assertEqual(change.crates_of(self.ws, ["crates/fx-app/src/lib.rs"]), ["fx-app", "fx-app-bench"])
        self.assertEqual(change.crates_of(self.ws, ["crates/fx-lone/Cargo.toml"]), ["fx-lone"])
        self.assertEqual(change.crates_of(self.fw, ["fw/fx-proto/src/lib.rs"]), FW_CRATES)

    def test_reverse_dependents_transitively_over_every_dependency_kind(self):
        self.assertEqual(change.crates_of(self.ws, ["crates/fx-core/src/lib.rs"]),
                         ["fx-app", "fx-app-bench", "fx-core", "fx-io", "fx-tool"])

    def test_the_longest_manifest_directory_owns_a_path(self):
        self.assertEqual(change.crates_of(self.ws, ["crates/fx-app/bench/src/main.rs"]), ["fx-app-bench"])

    def test_a_declared_input_belongs_to_its_crate(self):
        for path in ("specs/io/uart.md", "specs/io/deep/regs.toml", "corpus/io.toml"):
            with self.subTest(path=path):
                self.assertEqual(change.crates_of(self.ws, [path]), ["fx-app", "fx-app-bench", "fx-io"])

    def test_a_path_no_rule_matches_touches_nothing(self):
        for ws, path in ((self.ws, "corpus/other.toml"), (self.ws, "tools/gate/gate.py"), (self.ws, "README.md"),
                         (self.ws, "fw/fx-proto/src/lib.rs"), (self.fw, "crates/fx-core/src/lib.rs"),
                         (self.fw, "fw/README.md"), (self.fw, "fw/tests/x.rs"), (self.fw, "Cargo.toml"),
                         (self.fw, "Cargo.lock"), (self.fw, "deny.toml"), (self.ws, "crates/fx-core.rs")):
            with self.subTest(ws=ws.dir, path=path):
                self.assertEqual(change.crates_of(ws, [path]), [])
        self.assertEqual(change.crates_of(self.ws, []), [])

    def test_several_paths_join(self):
        self.assertEqual(change.crates_of(self.ws, ["crates/fx-lone/src/lib.rs", "crates/fx-app/bench/build.rs"]),
                         ["fx-app-bench", "fx-lone"])

    def test_a_workspace_wide_path_touches_every_crate(self):
        cases = [(self.ws, ROOT_CRATES, p) for p in (
            "Cargo.toml", "Cargo.lock", "deny.toml", ".cargo/config.toml", "rust-toolchain.toml", "clippy.toml",
            "tests/firmware/x.rs", "env/versions.toml")]
        cases += [(self.fw, FW_CRATES, p) for p in (
            "fw/Cargo.toml", "fw/Cargo.lock", "fw/deny.toml", "fw/.cargo/config.toml", "fw/rust-toolchain.toml",
            "fw/clippy.toml", ".cargo/config.toml", "rust-toolchain.toml", "clippy.toml", "tests/x.rs", "env/a/b")]
        for ws, crates, path in cases:
            with self.subTest(ws=ws.dir, path=path):
                self.assertEqual(change.crates_of(ws, ["README.md", path]), crates)


if __name__ == "__main__":
    unittest.main()
