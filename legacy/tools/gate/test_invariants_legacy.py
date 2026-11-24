"""Tests of finding 7, the ban on the model trait's methods (invariants_legacy.py, moved out of
tools/gate/test_invariants.py). The scanner's fixture trees stay in tools/gate/testdata/invariants/."""
import pathlib, shutil, sys, tempfile, unittest

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[2] / "tools/gate"))
import invariants_legacy as invariants  # noqa: E402
import test_invariants as scanner_tests  # noqa: E402 (the scanner's fixtures and expectations)

DATA = scanner_tests.DATA
NO_REASON = scanner_tests.NO_REASON


class ModelBanTest(unittest.TestCase):
    """Finding 7: the model crates' clippy.toml ban exactly the methods of the model trait, in trait order."""
    TRAIT = ("impl X {\n    fn before() {}\n}\n\n#[diagnostic::on_unimplemented(message = \"m\")]\n"
             "pub trait ModelDef: Sized {\n    type Ports: Copy;\n    /// Doc.\n    fn a(s: u8) -> u8;\n\n"
             "    fn b<V: X>(\n        &self,\n        v: &mut V,\n    );\n    const C: Option<u8> = None;\n"
             "    fn c(&self) -> u8 {\n        0\n    }\n}\n\npub trait Other {\n    fn after();\n}\n")
    CLIPPY = "crates/sim-periph-stm32/clippy.toml"

    @staticmethod
    def clippy(*methods):
        lines = ['  { path = "std::thread::spawn", reason = "r" },\n']
        lines += [f'  {{ path = "sim_periph::model::ModelDef::{m}", reason = "r" }},\n' for m in methods]
        return "# c\ndisallowed-types = []\ndisallowed-methods = [\n" + "".join(lines) + "]\n"

    def findings(self, text):
        return invariants.model_ban_findings(self.TRAIT, {self.CLIPPY: text})

    def differ(self, banned):
        return (f"{self.CLIPPY}:3: the banned `sim_periph::model::ModelDef::*` methods {banned} differ from the `fn` "
                f"items of `pub trait ModelDef` in crates/sim-periph/src/model/mod.rs ['a', 'b', 'c']")

    def test_trait_methods_in_order(self):
        self.assertEqual(invariants.model_methods(self.TRAIT), ["a", "b", "c"])

    def test_trait_without_closing_brace(self):
        self.assertEqual(invariants.model_methods("pub trait ModelDef {\n    fn a();\n    fn b();\n"), ["a", "b"])

    def test_equal_passes(self):
        self.assertEqual(self.findings(self.clippy("a", "b", "c")), [])

    def test_missing_method_fails(self):
        self.assertEqual(self.findings(self.clippy("a", "c")), [self.differ(["a", "c"])])

    def test_extra_method_fails(self):
        self.assertEqual(self.findings(self.clippy("a", "b", "c", "d")), [self.differ(["a", "b", "c", "d"])])

    def test_different_order_fails(self):
        self.assertEqual(self.findings(self.clippy("b", "a", "c")), [self.differ(["b", "a", "c"])])

    def test_no_disallowed_methods_fails_at_line_1(self):
        self.assertEqual(self.findings("disallowed-types = []\n"),
                         [f"{self.CLIPPY}:1: the banned `sim_periph::model::ModelDef::*` methods [] differ from the "
                          f"`fn` items of `pub trait ModelDef` in crates/sim-periph/src/model/mod.rs ['a', 'b', 'c']"])

    def test_missing_clippy_toml_fails(self):
        self.assertEqual(self.findings(None), [f"{self.CLIPPY}:1: missing: it bans the methods of the model trait"])

    def test_clippy_toml_not_toml_fails(self):
        [finding] = self.findings("disallowed-methods = [\n")
        self.assertTrue(finding.startswith(f"{self.CLIPPY}:1: not TOML ("), finding)

    def test_trait_without_methods_fails(self):
        no_methods = ("crates/sim-periph/src/model/mod.rs:1: no `fn` items of `pub trait ModelDef`, the methods the "
                      "model crates' clippy.toml ban")
        self.assertEqual(invariants.model_ban_findings(None, {self.CLIPPY: self.clippy()}), [no_methods])
        self.assertEqual(invariants.model_ban_findings("pub trait Other {\n    fn a();\n}\n", {}), [no_methods])

    def test_tree_without_sim_periph_has_no_inputs(self):
        with tempfile.TemporaryDirectory() as tmp:
            self.assertIsNone(invariants.model_ban_inputs(pathlib.Path(tmp)))

    def test_check_reports_the_drift_with_the_scanner_findings(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            shutil.copytree(DATA / "macros", root, dirs_exist_ok=True)
            (root / invariants.MODEL_TRAIT).parent.mkdir(parents=True)
            (root / invariants.MODEL_TRAIT).write_text(self.TRAIT)
            for crate in invariants.MODEL_BAN_CRATES:
                (root / f"crates/{crate}").mkdir()
                (root / f"crates/{crate}/clippy.toml").write_text(self.clippy("a", "b", "c"))
            (root / self.CLIPPY).write_text(self.clippy("a", "b"))
            ok, detail, text = invariants.check(root)
        self.assertFalse(ok)
        self.assertEqual(detail, f"10 findings: {scanner_tests.MacroBanTest.LIB}:9: `assert!` in product code {NO_REASON}")
        # sorted by path: crates/c/ before crates/sim-periph-stm32/
        self.assertEqual(text.splitlines()[-1], self.differ(["a", "b"]))


if __name__ == "__main__":
    unittest.main()
