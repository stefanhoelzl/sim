"""Tests of tools/layers/check.py: the `__private` text check, the layer rules, and the stale-allowlist check (design
A-private-lint, ports.md "Guarantees"). Every test runs on a temporary crate directory; none reads the live repository or
runs cargo."""
import pathlib, sys, tempfile, unittest

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import check  # noqa: E402

ALLOWED = ["sim-periph", "sim-regs-macro", "sim-machine"]


class PrivateFindingsTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = pathlib.Path(tmp.name)
        self.crate = self.root / "crates/model"

    def write(self, rel, text):
        path = self.crate / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)

    def findings(self, name="model"):
        return check.private_findings(name, self.crate, ALLOWED, root=self.root)

    def test_hit_in_code(self):
        self.write("src/lib.rs", "use sim_periph::__private::Model;\n")
        self.assertEqual(self.findings(), ["ERROR model: crates/model/src/lib.rs:1: names __private"])

    def test_hit_in_line_comment(self):
        self.write("src/lib.rs", "// see sim_periph::__private\n")
        self.assertEqual(self.findings(), ["ERROR model: crates/model/src/lib.rs:1: names __private"])

    def test_hit_in_tests_directory(self):
        self.write("tests/t.rs", "fn f() { __private::x(); }\n")
        self.assertEqual(self.findings(), ["ERROR model: crates/model/tests/t.rs:1: names __private"])

    def test_hit_in_nested_source_file(self):
        self.write("src/a/b.rs", "__private\n")
        self.assertEqual(self.findings(), ["ERROR model: crates/model/src/a/b.rs:1: names __private"])

    def test_line_number_of_the_hit(self):
        self.write("src/lib.rs", "fn a() {}\n\nuse x::__private;\nfn b() {}\n")
        self.assertEqual(self.findings(), ["ERROR model: crates/model/src/lib.rs:3: names __private"])

    def test_two_hits_give_two_findings(self):
        self.write("src/lib.rs", "use x::__private;\nfn b() {}\nuse y::__private;\n")
        self.assertEqual(self.findings(), ["ERROR model: crates/model/src/lib.rs:1: names __private",
                                           "ERROR model: crates/model/src/lib.rs:3: names __private"])

    def test_raw_identifier_hits(self):
        self.write("src/lib.rs", "use sim_periph::r#__private::Model;\n")
        self.assertEqual(self.findings(), ["ERROR model: crates/model/src/lib.rs:1: names __private"])

    def test_longer_words_do_not_hit(self):
        self.write("src/lib.rs", "fn __private_x() {}\nfn my__private() {}\n")
        self.assertEqual(self.findings(), [])

    def test_allowed_crate_with_hits_passes(self):
        self.write("src/lib.rs", "pub mod __private;\n")
        self.assertEqual(self.findings("sim-machine"), [])

    def test_other_suffix_is_not_read(self):
        self.write("tests/ui/bad.stderr", "error: sim_periph::__private\n")
        self.write("src/lib.rs", "fn f() {}\n")
        self.assertEqual(self.findings(), [])

    def test_target_directory_is_not_read(self):
        self.write("target/debug/build/out.rs", "use x::__private;\n")
        self.write("src/lib.rs", "fn f() {}\n")
        self.assertEqual(self.findings(), [])


class ViolationsTest(unittest.TestCase):
    """`violations` over members and their edges in a temporary tree, as workspace.load and workspace.edges give them."""
    FORBID = "#![forbid(unsafe_code)]\n"
    WHERE = "fw/Cargo.toml"

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = pathlib.Path(tmp.name)
        self.members, self.edges = {}, {}

    def package(self, name, files, deps=()):
        """A member NAME in crates/NAME with FILES and DEPS: (member, its dependency table)."""
        crate = self.root / "crates" / name
        for rel, text in files.items():
            (crate / rel).parent.mkdir(parents=True, exist_ok=True)
            (crate / rel).write_text(text)
        self.members[name], self.edges[name] = f"crates/{name}", set(deps)

    def rules(self, allowed, private_allowed=(), harness_only=(), unsafe_allowed=()):
        return {"allowed": allowed, "rules": {"private_allowed": list(private_allowed), "harness_only": list(harness_only),
                                              "unsafe_allowed": list(unsafe_allowed)}}

    def violations(self, rules):
        return check.violations(rules, self.members, self.edges, self.root, self.WHERE)

    def test_hit_in_tests_of_a_package(self):
        self.package("m", {"src/lib.rs": self.FORBID, "tests/t.rs": "use sim_periph::__private;\n"})
        self.assertEqual(self.violations(self.rules({"m": []})), ["ERROR m: crates/m/tests/t.rs:1: names __private"])

    def test_allowed_package_with_a_hit_passes(self):
        self.package("m", {"src/lib.rs": self.FORBID, "tests/t.rs": "use sim_periph::__private;\n"})
        self.assertEqual(self.violations(self.rules({"m": []}, private_allowed=["m"])), [])

    def test_stale_allowlist_entry(self):
        self.package("m", {"src/lib.rs": self.FORBID})
        self.assertEqual(self.violations(self.rules({"m": []}, private_allowed=["gone"])),
                         ["ERROR gone: in private_allowed of fw/Cargo.toml but not a workspace crate"])

    def test_edges_and_unsafe(self):
        self.package("a", {"src/lib.rs": self.FORBID}, [("b", "dependencies"), ("h", "dev-dependencies"),
                                                         ("c", "dev-dependencies")])
        self.package("b", {"src/lib.rs": "fn f() {}\n"})
        self.package("c", {"src/lib.rs": self.FORBID})
        self.package("h", {"src/lib.rs": self.FORBID})
        self.package("x", {})
        rules = self.rules({"a": [], "b": [], "c": [], "h": []}, harness_only=["h"])
        self.assertEqual(self.violations(rules),
                         ["ERROR a -> b: edge not allowed",
                          "ERROR a -> h: product crate depends on harness-only crate",
                          "ERROR b: missing #![forbid(unsafe_code)] in src/lib.rs",
                          "ERROR x: crate not listed in the layers of fw/Cargo.toml"])
        rules["rules"]["unsafe_allowed"] = ["b"]
        self.assertEqual(len(self.violations(rules)), 3)

    def test_a_build_dependency_is_an_edge(self):
        self.package("a", {"src/lib.rs": self.FORBID}, [("b", "build-dependencies")])
        self.package("b", {"src/lib.rs": self.FORBID})
        self.assertEqual(self.violations(self.rules({"a": [], "b": []})), ["ERROR a -> b: edge not allowed"])

    def test_a_harness_only_crate_may_depend_on_another(self):
        self.package("h1", {"src/lib.rs": self.FORBID}, [("h2", "dependencies")])
        self.package("h2", {"src/lib.rs": self.FORBID})
        rules = self.rules({"h1": ["h2"], "h2": []}, harness_only=["h1", "h2"])
        self.assertEqual(self.violations(rules), [])

    def test_absent_rule_lists_are_empty(self):
        self.package("m", {"src/lib.rs": "fn f() {}\n"})
        self.assertEqual(self.violations({"allowed": {"m": []}}),
                         ["ERROR m: missing #![forbid(unsafe_code)] in src/lib.rs"])


class StaleAllowedTest(unittest.TestCase):
    def test_member_not_in_workspace_fails(self):
        self.assertEqual(check.stale_allowed(["sim-periph", "sim-gone"], {"sim-periph": {}, "sim-machine": {}}, "Cargo.toml"),
                         ["ERROR sim-gone: in private_allowed of Cargo.toml but not a workspace crate"])

    def test_all_members_pass(self):
        self.assertEqual(check.stale_allowed(ALLOWED, {name: {} for name in ALLOWED + ["sim-types"]}, "Cargo.toml"), [])


if __name__ == "__main__":
    unittest.main()
