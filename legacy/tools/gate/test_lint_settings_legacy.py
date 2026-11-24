"""The lint settings of the legacy workspace (moved from tools/gate/test_invariants.py with legacy, R55): the model
crates' clippy.toml (legacy/crates/*/clippy.toml), the clippy lints of legacy/Cargo.toml, and legacy/deny.toml.
The model crates' copies start with the entries of the root clippy.toml (ROOT/clippy.toml). Fixtures: testdata/
lint-settings/ (testdata/SOURCES.txt) and tools/gate/testdata/invariants/skipped-drops/; every clippy run builds in a
temporary directory."""
import os, pathlib, shutil, subprocess, tempfile, tomllib, unittest

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[2]
LEGACY = ROOT / "legacy"
DATA = HERE / "testdata/lint-settings"
SKIPPED_DROPS = ROOT / "tools/gate/testdata/invariants/skipped-drops"


def cargo_env(target):
    """The environment of a clippy run of a fixture crate outside the tree: its build in TARGET, with the toolchain of
    the root rust-toolchain.toml (rustup finds no toolchain file from a temporary directory)."""
    channel = tomllib.loads((ROOT / "rust-toolchain.toml").read_text())["toolchain"]["channel"]
    return {**os.environ, "CARGO_TARGET_DIR": str(target), "RUSTUP_TOOLCHAIN": channel}
MODEL_CRATES = ["sim-cortex-m", "sim-periph", "sim-periph-generic", "sim-periph-stm32"]
MODEL_METHODS = ["react", "passes", "output", "trigger", "reset_cells", "restart_anchors", "pin_resolved", "pin_level",
                 "pin_lazy", "resolve_lone_pins", "reset_request", "visit_cells", "save_cells", "commit_anchors",
                 "continuous_clock", "visit_clocks", "master_ports", "deferral", "on_catch_up"]
# The framework-only queries of an anchored clock, banned in the model crates after the model trait's methods.
ANCHORED_QUERIES = ["sim_periph::time::Anchored::runs", "sim_periph::time::Anchored::edge_grid"]
# The methods that move an element without the DerefMut or Drop of its cell (State<T>), banned in the model crates
# after the anchored-clock queries.
CELL_MOVES = (["std::mem::swap", "std::mem::replace", "std::mem::take"]
              + [f"slice::{m}" for m in ("swap", "swap_with_slice", "reverse", "rotate_left", "rotate_right", "sort",
                                         "sort_by", "sort_by_key", "sort_by_cached_key", "sort_unstable",
                                         "sort_unstable_by", "sort_unstable_by_key", "select_nth_unstable",
                                         "select_nth_unstable_by", "select_nth_unstable_by_key")]
              + [f"std::collections::VecDeque::{m}" for m in ("swap", "make_contiguous", "rotate_left",
                                                               "rotate_right")])

class LintSettingsTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        """One temporary target directory for the runs that build the legacy model API."""
        cls.target = tempfile.TemporaryDirectory()
        cls.addClassCleanup(cls.target.cleanup)

    def model_api(self, crate):
        """Adds the legacy model API (sim-periph, sim-regs-macro) to the dependencies of CRATE; its environment."""
        manifest = crate / "Cargo.toml"
        manifest.write_text(f'{manifest.read_text()}\n[dependencies]\n'
                            f'sim-periph = {{ path = "{LEGACY / "crates/sim-periph"}" }}\n'
                            f'sim-regs-macro = {{ path = "{LEGACY / "crates/sim-regs-macro"}" }}\n'
                            'serde = { version = "1", features = ["derive"] }\n')
        return cargo_env(self.target.name)

    def test_lint4_17_cell_in_model_crate(self):
        with tempfile.TemporaryDirectory() as tmp:
            crate = pathlib.Path(tmp) / "model"
            shutil.copytree(DATA / "model-crate", crate)
            shutil.copy(LEGACY / "crates/sim-periph/clippy.toml", crate / "clippy.toml")
            env = cargo_env(pathlib.Path(tmp) / "target")
            r = subprocess.run(["cargo", "clippy", "--offline", "--quiet", "--", "-D", "warnings"], cwd=crate, env=env,
                               capture_output=True, text=True)
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("use of a disallowed type `std::cell::RefCell`", r.stderr)
        self.assertIn("use of a disallowed macro `std::thread_local`", r.stderr)

    def test_cell_moves_in_model_crate(self):
        """The committed clippy.toml of a model crate refuses moving an element past its cell in a `#[model]`
        module: `mem::swap` of two cells, a sort, and a reverse (model.md "Cells")."""
        with tempfile.TemporaryDirectory() as tmp:
            crate = pathlib.Path(tmp) / "model"
            shutil.copytree(DATA / "cell-moves", crate)
            shutil.copy(LEGACY / "crates/sim-periph-stm32/clippy.toml", crate / "clippy.toml")
            env = self.model_api(crate)
            r = subprocess.run(["cargo", "clippy", "--offline", "--quiet", "--", "-D", "warnings"], cwd=crate, env=env,
                               capture_output=True, text=True)
        self.assertNotEqual(r.returncode, 0)
        refused = [m for m in ("std::mem::swap", "slice::sort_by", "slice::reverse")
                   if f"use of a disallowed method `{m}`" in r.stderr]
        self.assertEqual(refused, ["std::mem::swap", "slice::sort_by", "slice::reverse"], r.stderr)
        self.assertEqual(r.stderr.count("use of a disallowed method"), 3, r.stderr)

    def test_skipped_drops_in_every_crate(self):
        """The committed lint settings of every crate refuse skipping the drop of a guard (a register's `RegMut`
        writes its cell when it drops): `mem::forget` of it through the root Cargo.toml's clippy lints, and
        `mem::forget` of any value, `ManuallyDrop::new`, and `Box::leak` through the root clippy.toml
        (peripheral-model.md "Power-on, reset, and snapshots")."""
        root = (LEGACY / "Cargo.toml").read_text().splitlines()
        start = root.index("[workspace.lints.clippy]")
        end = next((i for i in range(start + 1, len(root)) if root[i].startswith("[")), len(root))
        lints = "\n".join(root[start:end])
        with tempfile.TemporaryDirectory() as tmp:
            crate = pathlib.Path(tmp) / "crate"
            shutil.copytree(SKIPPED_DROPS, crate)
            shutil.copy(LEGACY / "clippy.toml", crate / "clippy.toml")
            manifest = crate / "Cargo.toml"
            manifest.write_text(f"{manifest.read_text()}\n{lints}\n\n[lints]\nworkspace = true\n")
            env = cargo_env(pathlib.Path(tmp) / "target")
            r = subprocess.run(["cargo", "clippy", "--offline", "--quiet"], cwd=crate, env=env,
                               capture_output=True, text=True)
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("usage of `mem::forget` on `Drop` type", r.stderr)
        self.assertEqual(r.stderr.count("use of a disallowed method `std::mem::forget`"), 2, r.stderr)
        self.assertIn("use of a disallowed method `std::mem::ManuallyDrop::new`", r.stderr)
        self.assertIn("use of a disallowed method `std::boxed::Box::leak`", r.stderr)
        # the forget of the guard by both lints, the forget of a plain value, the ManuallyDrop, the leak, and
        # "could not compile"
        self.assertEqual(r.stderr.count("error: "), 6, r.stderr)

    def test_model_trait_method_through_a_bound(self):
        """A method of the model trait called through a generic bound (`m.reset_cells(kind)` with `M: ModelDef`)
        fails the committed clippy.toml of a model crate (ports.md "Guarantees")."""
        with tempfile.TemporaryDirectory() as tmp:
            crate = pathlib.Path(tmp) / "model"
            (crate / "src").mkdir(parents=True)
            (crate / "Cargo.toml").write_text('[package]\nname = "model-trait-fixture"\nversion = "0.0.0"\n'
                                              'edition = "2024"\npublish = false\n\n[workspace]\n')
            (crate / "src/lib.rs").write_text("pub fn forge<M: sim_periph::model::ModelDef>(m: &mut M, "
                                              "kind: M::Reset) {\n    m.reset_cells(kind);\n}\n")
            shutil.copy(LEGACY / "crates/sim-periph-stm32/clippy.toml", crate / "clippy.toml")
            env = self.model_api(crate)
            r = subprocess.run(["cargo", "clippy", "--offline", "--quiet", "--", "-D", "warnings"], cwd=crate, env=env,
                               capture_output=True, text=True)
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("use of a disallowed method `sim_periph::model::ModelDef::reset_cells`", r.stderr)

    def test_lint4_18_model_clippy_copies(self):
        root = tomllib.loads((LEGACY / "clippy.toml").read_text())  # the legacy workspace's, which the copies repeat
        common = {"disallowed-types": [f"std::cell::{t}" for t in ("Cell", "RefCell", "OnceCell", "LazyCell")]
                  + [f"std::sync::{t}" for t in ("Mutex", "RwLock", "OnceLock", "LazyLock")]
                  + [f"std::sync::atomic::Atomic{t}" for t in ("Bool", "U8", "U16", "U32", "U64", "Usize", "I8", "I16",
                                                               "I32", "I64", "Isize", "Ptr")],
                  "disallowed-macros": ["std::thread_local"]}
        banned = {"disallowed-methods": [f"sim_periph::model::ModelDef::{m}" for m in MODEL_METHODS]
                  + ANCHORED_QUERIES + CELL_MOVES}
        self.assertEqual(sorted(p.parent.name for p in LEGACY.glob("crates/*/clippy.toml")), MODEL_CRATES)
        for crate in MODEL_CRATES:
            extras = common if crate == "sim-periph" else {**common, **banned}
            copy = tomllib.loads((LEGACY / f"crates/{crate}/clippy.toml").read_text())
            self.assertEqual(set(copy), set(root) | set(extras), crate)
            for key, value in root.items():
                if isinstance(value, list):
                    self.assertEqual(copy[key][:len(value)], value, f"{crate} {key}: the root entries first")
                    self.assertEqual([e["path"] for e in copy[key][len(value):]], extras.get(key, []), f"{crate} {key}")
                else:
                    self.assertEqual(copy[key], value, f"{crate} {key}")
            self.assertEqual([e["path"] for e in copy["disallowed-macros"]], extras["disallowed-macros"], crate)
            self.assertTrue(all(e["reason"] for k in extras for e in copy[k]), crate)

    def test_deny_advisories_settings(self):
        advisories = tomllib.loads((LEGACY / "deny.toml").read_text())["advisories"]
        self.assertEqual(advisories, {"yanked": "deny"})  # defaults for unmaintained and unsound, no ignore entries



if __name__ == "__main__":
    unittest.main()
