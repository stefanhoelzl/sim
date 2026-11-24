"""The rules of the workspace data reader (tools/gate/workspace.py) that the oracle tests (test_workspace.py) leave out:
the shape errors of the other tables, the errors of the base in allow_list_changes, and dependencies by version. On
the same fixture."""
import unittest

import change, workspace
from test_workspace import FixtureCase, git


class ShapeTest(FixtureCase):
    def broken(self, path, old, new):
        """The one-line WorkspaceError of loading the root workspace with OLD replaced by NEW in PATH."""
        self.edit(path, old, new)
        with self.assertRaises(workspace.WorkspaceError) as caught:
            self.load()
        self.assertNotIn("\n", str(caught.exception))
        return str(caught.exception)

    def test_a_manifest_without_a_workspace_table(self):
        self.write("Cargo.toml", '[package]\nname = "x"\n')
        with self.assertRaisesRegex(workspace.WorkspaceError, r"^Cargo.toml: no \[workspace\] table$"):
            self.load()

    def test_layers_that_are_no_table(self):
        text = (self.root / "Cargo.toml").read_text()
        cut = text[:text.index("[workspace.metadata.gate.layers.allowed]")] + text[text.index("[workspace.metadata.gate.mutant-groups.core]"):]
        self.write("Cargo.toml", cut.replace("[workspace.metadata.gate]\n", "[workspace.metadata.gate]\nlayers = 3\n"))
        with self.assertRaisesRegex(workspace.WorkspaceError,
                                    r"^Cargo.toml: workspace.metadata.gate.layers: must be a table$"):
            self.load()

    def test_an_unknown_key_of_a_group_a_generator_or_a_board(self):
        for old, new, where in (
                ('test-packages = ["fx-core", "fx-io", "fx-app"]\n', 'test-packages = ["fx-core"]\nextra = 1\n',
                 "workspace.metadata.gate.mutant-groups.core"),
                ('outputs = ["crates/fx-io/src/regs.rs"]\n', 'outputs = []\nextra = 1\n',
                 "workspace.metadata.gate.generators.io-regs"),
                ("[workspace.metadata.gate.boards.fx-app.cases.blink]",
                 '[workspace.metadata.gate.boards.fx-app]\nextra = 1\n[workspace.metadata.gate.boards.fx-app.cases.blink]',
                 "workspace.metadata.gate.boards.fx-app")):
            with self.subTest(where=where):
                original = (self.root / "Cargo.toml").read_text()
                self.assertEqual(self.broken("Cargo.toml", old, new), f"Cargo.toml: {where}: unknown key extra")
                self.write("Cargo.toml", original)

    def test_a_dependency_table_that_is_no_table(self):
        self.write("crates/fx-lone/Cargo.toml", "dependencies = 3\n" + (self.root / "crates/fx-lone/Cargo.toml").read_text())
        with self.assertRaisesRegex(workspace.WorkspaceError, r"^crates/fx-lone/Cargo.toml: dependencies: must be a table$"):
            self.load()

    def test_a_manifest_that_is_no_utf8(self):
        (self.root / "crates/fx-lone/Cargo.toml").write_bytes(b'[package]\nname = "\xff"\n')
        with self.assertRaisesRegex(workspace.WorkspaceError, r"^crates/fx-lone/Cargo.toml: not UTF-8$"):
            self.load()


class DependencyTest(FixtureCase):
    def test_a_dependency_by_version_counts_by_its_name(self):
        self.write("crates/fx-lone/Cargo.toml", (self.root / "crates/fx-lone/Cargo.toml").read_text()
                   + '\n[dependencies]\nfx-core = "0.0.0"\nserde = "1"\n')
        self.assertEqual(self.load().deps["fx-lone"], {"fx-core"})

    def test_a_crate_is_no_dependency_of_itself(self):
        self.write("crates/fx-lone/Cargo.toml", (self.root / "crates/fx-lone/Cargo.toml").read_text()
                   + '\n[dev-dependencies]\nfx-lone = { path = "." }\n')
        self.assertEqual(self.load().deps["fx-lone"], set())


class BaseTest(FixtureCase):
    def at_base(self, old, new):
        """Make the base a commit whose root manifest has OLD replaced by NEW, the working tree unchanged."""
        original = (self.root / "Cargo.toml").read_text()
        self.edit("Cargo.toml", old, new)
        self.commit("base")
        self.base = git(self.root, "rev-parse", "HEAD")
        self.write("Cargo.toml", original)

    def test_a_base_manifest_that_does_not_parse_names_the_base(self):
        self.at_base("[workspace.metadata.gate]\n", "[workspace.metadata.gate\n")
        with self.assertRaisesRegex(workspace.WorkspaceError, r"^Cargo.toml: at the base: "):
            workspace.allow_list_changes(self.root, "", self.base)

    def test_a_base_allow_list_of_the_wrong_type_names_the_base(self):
        self.at_base('coverage-exempt = ["fx-tool"]', 'coverage-exempt = "fx-tool"')
        with self.assertRaisesRegex(workspace.WorkspaceError,
                                    r"^Cargo.toml: at the base: workspace.metadata.gate: coverage-exempt must be a list"):
            workspace.allow_list_changes(self.root, "", self.base)

    def test_an_unknown_base_is_a_git_error(self):
        self.base = "0" * 40
        with self.assertRaises(change.GitError):
            workspace.allow_list_changes(self.root, "", self.base)


class DiscoverAtTest(FixtureCase):
    def test_the_workspaces_of_the_base_by_the_rules_of_discover(self):
        for path in ("legacy/Cargo.toml", "tools/testdata/ws/Cargo.toml", "x/target/y/Cargo.toml"):
            self.write(path, "[workspace]\nmembers = []\n")
        self.write("hw/Cargo.toml", "[workspace]\nmembers = []\n")
        self.commit("more manifests")
        base = git(self.root, "rev-parse", "HEAD")
        git(self.root, "rm", "-q", "-r", "fw", "hw")  # gone from the working tree, still at the base
        self.assertEqual(workspace.discover_at(self.root, base), ["", "fw", "hw"])
        self.assertEqual(workspace.discover_at(self.root, self.base), ["", "fw"])

    def test_a_workspace_gone_from_the_working_tree_shows_its_entries_removed(self):
        git(self.root, "rm", "-q", "-r", "fw")
        self.assertEqual(workspace.allow_list_changes(self.root, "fw", self.base),
                         ["removed coverage_exempt: fx-cli", "removed coverage_exempt: fx-probe"])


class WorkspaceWideTest(unittest.TestCase):
    def test_the_globs_of_a_nested_workspace_climb_to_the_root(self):
        self.assertEqual(change.workspace_wide("a/b"), [
            "a/b/Cargo.toml", "a/b/Cargo.lock", "a/b/deny.toml",
            ".cargo/**", "rust-toolchain.toml", "clippy.toml", "a/.cargo/**", "a/rust-toolchain.toml", "a/clippy.toml",
            "a/b/.cargo/**", "a/b/rust-toolchain.toml", "a/b/clippy.toml", "tests/**", "env/**"])


if __name__ == "__main__":
    unittest.main()
