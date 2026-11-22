"""Tests of the invariants scanner of gate statement 7 (tools/gate/invariants.py) and the model crates' lint settings
(one clippy run,
the scanner is the macro ban). The scanner runs on the fixture trees of testdata/invariants/ (testdata/SOURCES.txt);
none reads the live repository state, except the committed lint settings (LINT4-18, the ban on moving an element past
its cell, and the model trait's ban through clippy, whose build output goes to target/test-model-trait-ban/)."""
import os, pathlib, shutil, subprocess, sys, tempfile, tomllib, unittest

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import invariants  # noqa: E402

DATA = HERE / "testdata/invariants"
ROOT = HERE.parents[1]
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
NO_REASON = "without a reason (`invariant-not-enforced: <id> ...`)"
NO_REASON_CONST = "without a reason (`invariant-not-enforced: <id> ...` or `compile-time: ...`)"


def run(case):
    """(ok, detail, findings) of the stage on the fixture tree CASE."""
    ok, detail, text = invariants.check(DATA / case)
    return ok, detail, text.splitlines() if not ok else []


def scan(case):
    texts, docs, features = invariants.inputs(DATA / case)
    return invariants.scan(invariants.product_units(texts, features), docs)


class MacroBanTest(unittest.TestCase):
    LIB = "crates/c/src/lib.rs"

    def test_lint4_01_assert_in_lib_fails(self):
        ok, detail, findings = run("macros")
        self.assertFalse(ok)
        self.assertEqual(detail, f"9 findings: {self.LIB}:9: `assert!` in product code {NO_REASON}")
        self.assertIn(f"{self.LIB}:50: `assert!` in product code {NO_REASON}", findings)  # a product feature's item

    def test_lint4_02_each_macro_fires(self):
        _, _, findings = run("macros")
        macros = {9: "assert", 10: "assert_eq", 11: "assert_ne", 12: "debug_assert", 13: "debug_assert_eq",
                  14: "debug_assert_ne", 16: "panic", 19: "unreachable", 50: "assert"}
        self.assertEqual(findings, [f"{self.LIB}:{n}: `{m}!` in product code {NO_REASON}" for n, m in macros.items()])

    def test_lint4_03_tests_free(self):
        # cfg(test) items, #[path] test modules and the modules they declare, a test-only feature, tests/, benches/,
        # examples/: none of their macros is a finding (each of them holds one)
        _, _, findings = run("macros")
        self.assertEqual([f for f in findings if not f.startswith(f"{self.LIB}:")], [])
        self.assertFalse([f for f in findings if int(f.split(":")[1]) > 50])
        units = invariants.product_units(*[invariants.inputs(DATA / "macros")[i] for i in (0, 2)])
        self.assertEqual(sorted(units), [self.LIB])

    def test_lint4_04_reasoned_sites_pass(self):
        # one clippy run (human 2026-11-02): the reason sits in a comment above the statement or in its expectation
        result = scan("macros")
        self.assertEqual((result.named, result.compile_time, result.entries), (3, 0, 1))

    def test_lint4_05_template_quote_bodies(self):
        lib = "crates/m/src/lib.rs"
        ok, detail, findings = run("template")
        self.assertEqual(findings, [f"{lib}:4: `assert!` in a const context {NO_REASON_CONST}",
                                    f"{lib}:18: `assert!` in a const context {NO_REASON_CONST}",
                                    f"{lib}:25: `unreachable!` in product code {NO_REASON}",
                                    f"{lib}:34: `assert!` in a const context {NO_REASON_CONST}"])  # after `#(..)*`
        self.assertEqual(scan("template").compile_time, 1)  # the reasoned probe inside `const _: () = { .. }`

    def test_renamed_macros(self):
        # a `use` that renames a banned macro (also in a `{..}` group, through a path, to `_`) is a finding, and a
        # call through its alias is a macro site, in the file and through a `pub use` re-export; a module rename
        # (`catch_unwind as guarded`), a variable of the alias's name and `!=` are none; a `macro_rules!` wrapper
        # fails at its template; a rename of the crate std or core is a finding
        lib, other = "crates/r/src/lib.rs", "crates/r/src/other.rs"
        absolute = "crates/q/src/lib.rs"
        renamed = "call the macro by its name"
        _, _, findings = run("renames")
        self.assertEqual(findings, [
            f"{absolute}:3: `p!` (`panic!` renamed) in product code {NO_REASON}",  # another crate, `::r::p!`
            f"{lib}:2: `use` renames `assert!` to `check`: {renamed}",
            f"{lib}:3: `use` renames `panic!` to `p`: {renamed}",
            f"{lib}:4: `use` renames `unreachable!` to `never`: {renamed}",
            f"{lib}:5: `use` renames `assert_eq!` to `same`: {renamed}",
            f"{lib}:5: `use` renames `debug_assert!` to `_`: {renamed}",
            f"{lib}:10: `check!` (`assert!` renamed) in product code {NO_REASON}",
            f"{lib}:12: `p!` (`panic!` renamed) in product code {NO_REASON}",
            f"{lib}:14: `same!` (`assert_eq!` renamed) in product code {NO_REASON}",
            f"{lib}:17: `never!` (`unreachable!` renamed) in product code {NO_REASON}",
            f"{lib}:25: `assert!` in product code {NO_REASON}",  # the prelude path
            f"{lib}:30: `assert!` in product code {NO_REASON}",
            *(f"{lib}:{n}: `{name}` renamed to `{alias}`: the scan finds the banned macros by their `std::` and `core::` "
              "paths" for n, name, alias in [(40, "core", "c"), (41, "std", "s"), (42, "std", "t")]),
            f"{lib}:43: `use` renames `assert_ne!` to `differ`: {renamed}",  # through a path
            f"{lib}:44: `use` renames `assert_ne!` to `debug_assert`: {renamed}",
            f"{other}:3: `p!` (`panic!` renamed) in product code {NO_REASON}",
            f"{other}:8: `debug_assert!` (`assert_ne!` renamed) in product code {NO_REASON}",  # the rename labels it
            f"{other}:9: `debug_assert!` in product code {NO_REASON}"])  # a `core::` path names the macro itself
        self.assertEqual(scan("renames").named, 1)  # the reasoned call through the alias

    def test_generated_file(self):
        ok, _, findings = run("generated")
        self.assertEqual(findings, [f"crates/g/src/regs/u585_stubs.rs:3: `assert!` in product code {NO_REASON}"])
        self.assertEqual(scan("generated").compile_time, 1)

    def test_compile_time_only_in_a_const_context(self):
        lib = "crates/k/src/lib.rs"
        _, _, findings = run("const-context")
        outside = [f"{lib}:{n}: compile-time reason outside a const context" for n in (14, 21, 28, 43, 52)]
        self.assertEqual(findings, sorted(outside + [f"{lib}:35: compile-time reason outside a comment "
                                                     "(`// compile-time: ...` above it)"],
                                          key=lambda f: int(f.split(":")[1])))  # 43, 52: a fn and a closure body
        # a const initializer, a static's `const { }`, the statement of a const item that holds a fn
        self.assertEqual(scan("const-context").compile_time, 3)


class FindingClassTest(unittest.TestCase):
    def test_lint4_06_cfg_debug_found(self):
        _, detail, findings = run("debug-assertions")
        self.assertEqual(findings, [f"crates/d/src/lib.rs:{n}: debug_assertions in product code" for n in (1, 5, 10, 13)])
        self.assertEqual(detail, "4 findings: crates/d/src/lib.rs:1: debug_assertions in product code")

    def test_lint4_07_cfg_debug_in_test_ok(self):
        _, _, findings = run("debug-assertions")
        self.assertFalse([f for f in findings if int(f.split(":")[1]) > 13 or "tests/" in f])

    def test_lint4_08_attribute_placement(self):
        lib = "crates/p/src/lib.rs"
        ok, _, findings = run("placement")
        self.assertEqual(findings, [
            f"{lib}:1: inner #![expect(clippy::expect_used)]: the expectation belongs on the check's own statement",
            f"{lib}:3: #[expect(clippy::expect_used)] on an enclosing item, not on the check's own statement",
            f"{lib}:10: #[expect(clippy::unwrap_used)] on an enclosing item, not on the check's own statement",
            f"{lib}:18: #[expect(clippy::expect_used)] without a reason"])
        self.assertEqual(scan("placement").named, 2)  # its own statement, behind another attribute; a match arm

    def test_lint4_08_not_the_checks_own_statement(self):
        lib = "crates/p/src/lib.rs"
        _, _, findings = run("placement-statement")
        self.assertEqual(findings, [
            f"{lib}:2: #[expect(clippy::expect_used)] not on the check's own statement",
            f"{lib}:8: expectation of clippy::disallowed_macros, but the assertion macros are not in disallowed-macros: "
            "the reason goes into a `// invariant-not-enforced: <id> ...` comment above the statement",
            f"{lib}:14: `assert!` in product code {NO_REASON}",  # a trailing comment belongs to its own line
            f"{lib}:19: `assert!` in product code {NO_REASON}",  # another lint's reason is no site reason
            f'{lib}:23: reason does not start "invariant-not-enforced: <id> " or "compile-time: ": '
            '"compile-time:x the first reason counts"'])
        self.assertEqual(scan("placement-statement").named, 3)  # the shared reason once, two comment sites

    def test_lint4_08_generics_in_the_statement(self):
        # a comma of generic arguments (a turbofish, nested type generics) does not end the statement; a comparison
        # or a shift opens no generics, and a real misplacement is still found; the same for a macro's reason above a
        # statement with a generic comma before the macro
        lib = "crates/g/src/lib.rs"
        _, _, findings = run("placement-generics")
        self.assertEqual(findings, [f"{lib}:34: #[expect(clippy::expect_used)] not on the check's own statement",
                                    f"{lib}:41: #[expect(clippy::expect_used)] not on the check's own statement",
                                    f"{lib}:55: `assert!` in product code {NO_REASON}"])
        self.assertEqual(scan("placement-generics").named, 7)  # five expectations, the macro site, the stray comment

    def test_lint4_09_reason_class(self):
        lib = "crates/r/src/lib.rs"
        _, _, findings = run("reason-class")
        prefix = 'reason does not start "invariant-not-enforced: <id> " or "compile-time: ": '
        self.assertEqual(findings, [f'{lib}:2: {prefix}"precondition: x"', f'{lib}:4: {prefix}"invariant: x"',
                                    f'{lib}:11: {prefix}"compile-time:x"'])
        result = scan("reason-class")
        self.assertEqual((result.named, result.compile_time), (1, 1))  # `invariant-not-enforced: foo x`, `compile-time: x`

    def test_lint4_10_id_without_entry(self):
        # both forms of the reason (Guidelines-2, human 2026-11-03): the expectation of an `expect` and the comment
        ok, detail, findings = run("id-without-entry")
        self.assertEqual(findings, ['crates/i/src/lib.rs:2: invariant id `no-entry` has no entry in a design\'s '
                                    '"Invariants not enforced by types"',
                                    'crates/i/src/lib.rs:8: invariant id `no-entry-comment` has no entry in a design\'s '
                                    '"Invariants not enforced by types"'])

    def test_lint4_11_entry_without_site(self):
        _, _, findings = run("entry-without-site")
        self.assertEqual(findings, ["specs/architecture/design.md:4: design entry `built-entry` has no site in product code"])
        self.assertEqual(scan("entry-without-site").entries, 2)  # the planned entry counts, the Limits bullet does not

    def test_lint4_12_comment_site_and_numbered_heading(self):
        self.assertEqual(invariants.check(DATA / "comment-site-numbered"),
                         (True, "0 compile-time, 3 named, 3 entries", "0 compile-time, 3 named, 3 entries"))

    def test_lint4_13_entry_without_id(self):
        _, _, findings = run("entry-without-id")
        self.assertEqual(findings, [f"crates/w/README.md:{n}: entry without a bold id (**`<id>`**)" for n in (5, 6)])

    def test_lint4_21_real_tree_counts(self):
        # a copy of sim-engine's sites and README at 2b4ff496 (testdata/SOURCES.txt): every id both ways
        result = scan("real-sim-engine")
        self.assertEqual(result.findings, [])
        self.assertEqual((result.compile_time, result.named, result.entries), (0, 13, 4))

    def test_summary_lines(self):
        self.assertEqual(invariants.summary(invariants.Result([], 2, 9, 12)), (True, "2 compile-time, 9 named, 12 entries"))
        self.assertEqual(invariants.summary(invariants.Result(["a:1: x", "b:2: y"], 0, 0, 0)), (False, "2 findings: a:1: x"))


class ScannerPartsTest(unittest.TestCase):
    """The boundaries of the scanner's parts (LINT4-08, LINT4-09): reason classes, statement bounds, attributes."""

    def test_reason_class_boundaries(self):
        rc = invariants.reason_class
        self.assertEqual(rc("invariant-not-enforced: foo-2 why"), ("named", "foo-2"))
        self.assertEqual(rc("invariant-not-enforced: foo"), (None, None))  # an expectation's reason says why
        self.assertEqual(rc("invariant-not-enforced: foo", comment=True), ("named", "foo"))
        self.assertEqual(rc("invariant-not-enforced: foo  ", comment=True), ("named", "foo"))
        self.assertEqual(rc("invariant-not-enforced:foo x"), (None, None))
        self.assertEqual(rc("invariant-not-enforced: Foo x"), (None, None))
        self.assertEqual(rc("invariant-not-enforced: foo- x"), (None, None))
        self.assertEqual(rc("compile-time: x"), ("compile-time", None))
        self.assertEqual(rc("compile-time: "), (None, None))
        self.assertEqual(rc(" compile-time: x"), (None, None))

    def test_statement_bounds(self):
        code = "let a = 1;\n    #[x(a, b)]\n    foo(bar, assert!(x))"
        self.assertEqual(invariants.statement_start(code, code.index("assert")), code.index(" assert"))
        self.assertEqual(invariants.statement_start(code, code.index("foo")), code.index(";") + 1)  # over the attribute
        self.assertEqual(invariants.statement_start("assert!(x)", 0), 0)
        start = invariants.statement_start
        for text, after in [("a; let p: P<A, B> = assert!(x)", ";"), ("a; f::<A, V<B, C>>() + assert!(x)", ";"),
                            ("a; let f: Box<dyn Fn(A, B) -> C> = assert!(x)", ";"), ("a<b, c -> assert!(x)", ","),
                            ("a<b, c => assert!(x)", ","), ("a < b, c > assert!(x)", ","), ("a <b, c> assert!(x)", ","),
                            ("a<b, (c, d> assert!(x)", ","), ("a<b; c, d> assert!(x)", ","),
                            ("a<b{ c, d> assert!(x)", ","), ("a<<b, c> assert!(x)", ",")]:
            self.assertEqual(start(text, text.index("assert")), text.rindex(after) + 1, text)
        for text, end in [("if a { b } else { c }; d", "; d"), ("match a { _ => b }\nnext;", "\nnext"),
                          ("x.y(a, b), z", ", z"), ("{ a }.b; c", "; c"), ("{ a }?; c", "; c"), ("a.expect(b) }", "}"),
                          ("open(a", None), ("x.f::<A, B>(c), z", ", z"), ("let m: M<K, V<W, X>> = y; z", "; z"),
                          ("let f: Box<dyn Fn(A, B) -> C> = y, z", ", z"), ("f(a < b, c > d), z", ", z"),
                          ("a < b, c > d", ", c"), ("a << b, c", ", c"), ("a <= b, c", ", c"), ("1<b, c", ", c"),
                          ("x<a; b>, c", "; b"), ("x<a) b>, c", ") b"), ("x<a, b", ", b")]:
            self.assertEqual(invariants.statement_end(text, 0), len(text) if end is None else text.index(end), text)

    def test_after_attributes(self):
        after = invariants.Scan.after_attributes
        self.assertEqual(after("  #[a] #[b(c)]\n  x", 0), 17)
        self.assertEqual(after("#![a] x", 0), 0)  # an inner attribute is no attribute of the statement
        self.assertEqual(after("#model x", 0), 0)  # a template's interpolation

    def test_const_spans(self):
        code = "fn f() {}\npub(crate) static mut S: [u8; 2] = [0; 2];\nfn g() { [const { 1 }; 2] }\n"
        spans = invariants.const_spans(code)
        self.assertEqual([code[a:b].strip() for a, b in spans], ["[u8; 2] = [0; 2]", "{ 1 }"])
        self.assertEqual(invariants.const_spans("fn f<const N: usize>() {}\nconst fn g() {}\nlet p: *const u8;"), [])
        code = "const _: () = { impl T { fn f(&self) -> [u8; 2] { g() } fn d(); } let c = |a| a + 1; h(move || { 2 }) };"
        spans = invariants.const_spans(code)
        self.assertEqual([code[a:b].strip() for a, b in spans],
                         ["() = { impl T { fn f(&self) -> [u8; 2]", "fn d(); } let c = |a|", "; h(move ||", ") }"])
        code = "const _: () = { fn f() { fn g() {} h() } fn #t() { y } m!(fn u) };\n"  # nested, a template's name
        spans = invariants.const_spans(code)
        self.assertEqual([code[a:b].strip() for a, b in spans], ["() = { fn f()", "fn #t()", "m!(fn u) }"])


class CompileTimeCommentTest(unittest.TestCase):
    def test_guidelines_2_compile_time_reason_is_a_comment(self):
        # Guidelines-2 (human 2026-11-03): a compile-time check carries a comment `// compile-time: …` on its statement;
        # an expectation's `reason = "compile-time: …"` in a const context is no such comment
        lib = "crates/k/src/lib.rs"
        _, _, findings = run("const-context")
        self.assertIn(f"{lib}:35: compile-time reason outside a comment (`// compile-time: ...` above it)", findings)
        self.assertEqual(scan("const-context").compile_time + scan("const-context").named, 3)  # the comments count, line 35 not


class InputsTest(unittest.TestCase):
    def test_a_build_output_under_target_is_no_product_code(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            for path, text in (("crates/n/target/debug/src/gen.rs", "pub fn g() { assert!(x); }\n"),
                               ("crates/n/src/lib.rs", "pub fn f() {}\n"), ("crates/n/README.md", "# n\n"),
                               ("crates/n/Cargo.toml", '[package]\nname = "n"\n'), ("Cargo.toml", "[workspace]\n"),
                               ("specs/architecture/a.md", "# a\n"), ("tools/x/src/a.rs", "pub fn t() { assert!(x); }\n")):
                (root / path).parent.mkdir(parents=True, exist_ok=True)
                (root / path).write_text(text)
            texts, docs, features = invariants.inputs(root)
            self.assertEqual(sorted(texts), ["crates/n/src/lib.rs"])
            self.assertEqual(sorted(docs), ["crates/n/README.md", "specs/architecture/a.md"])
            self.assertEqual(features, {"crates/n": frozenset()})
            self.assertEqual(invariants.check(root), (True, "0 compile-time, 0 named, 0 entries",
                                                      "0 compile-time, 0 named, 0 entries"))

    def test_the_firmware_workspace_is_product_code_and_its_readme_a_built_design(self):
        readme = "# fw\n\n## Invariants not enforced by types\n- **`fw-once`**: called once.\n"
        site = 'fn main() {\n    // invariant-not-enforced: fw-once (one call at boot)\n    init();\n}\n'
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            for path, text in (("Cargo.toml", "[workspace]\n"), ("hardware/fw/README.md", readme),
                               ("hardware/fw/Cargo.toml", '[workspace]\nmembers = ["probe/fw-core", "probe/fw"]\n'),
                               ("hardware/fw/probe/fw-core/Cargo.toml", '[package]\nname = "fw-core"\n'),
                               ("hardware/fw/probe/fw-core/src/lib.rs", "pub fn f() {}\n"),
                               ("hardware/fw/probe/fw/Cargo.toml", '[package]\nname = "fw"\n'),
                               ("hardware/fw/probe/fw/src/main.rs", "fn main() {}\n"),
                               ("hardware/fw/target/debug/src/gen.rs", "pub fn g() { assert!(x); }\n")):
                (root / path).parent.mkdir(parents=True, exist_ok=True)
                (root / path).write_text(text)
            texts, docs, features = invariants.inputs(root)
            self.assertEqual(sorted(texts),
                             ["hardware/fw/probe/fw-core/src/lib.rs", "hardware/fw/probe/fw/src/main.rs"])
            self.assertEqual(sorted(docs), ["hardware/fw/README.md"])
            self.assertEqual(features, {"hardware/fw/probe/fw-core": frozenset(), "hardware/fw/probe/fw": frozenset()})
            ok, _, text = invariants.check(root)
            self.assertEqual((ok, text), (False, "hardware/fw/README.md:4: design entry `fw-once` has no site in product code"))
            (root / "hardware/fw/probe/fw/src/main.rs").write_text(site)
            self.assertEqual(invariants.check(root)[:2], (True, "0 compile-time, 1 named, 1 entries"))
            (root / "hardware/fw/probe/fw-core/src/lib.rs").write_text("pub fn f(x: bool) {\n    assert!(x);\n}\n")
            ok, _, text = invariants.check(root)
            self.assertFalse(ok)
            self.assertTrue(text.startswith("hardware/fw/probe/fw-core/src/lib.rs:2: "), text)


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
        self.assertEqual(detail, f"10 findings: {MacroBanTest.LIB}:9: `assert!` in product code {NO_REASON}")
        # sorted by path: crates/c/ before crates/sim-periph-stm32/
        self.assertEqual(text.splitlines()[-1], self.differ(["a", "b"]))


class LintSettingsTest(unittest.TestCase):
    def test_lint4_17_cell_in_model_crate(self):
        with tempfile.TemporaryDirectory() as tmp:
            crate = pathlib.Path(tmp) / "model"
            shutil.copytree(DATA / "model-crate", crate)
            shutil.copy(ROOT / "crates/sim-periph/clippy.toml", crate / "clippy.toml")
            env = {**os.environ, "CARGO_TARGET_DIR": str(pathlib.Path(tmp) / "target")}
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
            manifest = crate / "Cargo.toml"
            manifest.write_text(f'{manifest.read_text()}\n[dependencies]\n'
                                f'sim-periph = {{ path = "{ROOT / "crates/sim-periph"}" }}\n'
                                f'sim-regs-macro = {{ path = "{ROOT / "crates/sim-regs-macro"}" }}\n'
                                'serde = { version = "1", features = ["derive"] }\n')
            shutil.copy(ROOT / "crates/sim-periph-stm32/clippy.toml", crate / "clippy.toml")
            env = {**os.environ, "CARGO_TARGET_DIR": str(ROOT / "target/test-model-trait-ban")}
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
        root = (ROOT / "Cargo.toml").read_text().splitlines()
        start = root.index("[workspace.lints.clippy]")
        end = next((i for i in range(start + 1, len(root)) if root[i].startswith("[")), len(root))
        lints = "\n".join(root[start:end])
        with tempfile.TemporaryDirectory() as tmp:
            crate = pathlib.Path(tmp) / "crate"
            shutil.copytree(DATA / "skipped-drops", crate)
            shutil.copy(ROOT / "clippy.toml", crate / "clippy.toml")
            manifest = crate / "Cargo.toml"
            manifest.write_text(f"{manifest.read_text()}\n{lints}\n\n[lints]\nworkspace = true\n")
            env = {**os.environ, "CARGO_TARGET_DIR": str(pathlib.Path(tmp) / "target")}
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
            (crate / "Cargo.toml").write_text(
                '[package]\nname = "model-trait-fixture"\nversion = "0.0.0"\nedition = "2024"\npublish = false\n\n'
                f'[dependencies]\nsim-periph = {{ path = "{ROOT / "crates/sim-periph"}" }}\n\n[workspace]\n')
            (crate / "src/lib.rs").write_text("pub fn forge<M: sim_periph::model::ModelDef>(m: &mut M, "
                                              "kind: M::Reset) {\n    m.reset_cells(kind);\n}\n")
            shutil.copy(ROOT / "crates/sim-periph-stm32/clippy.toml", crate / "clippy.toml")
            env = {**os.environ, "CARGO_TARGET_DIR": str(ROOT / "target/test-model-trait-ban")}
            r = subprocess.run(["cargo", "clippy", "--offline", "--quiet", "--", "-D", "warnings"], cwd=crate, env=env,
                               capture_output=True, text=True)
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("use of a disallowed method `sim_periph::model::ModelDef::reset_cells`", r.stderr)

    def test_lint4_18_model_clippy_copies(self):
        root = tomllib.loads((ROOT / "clippy.toml").read_text())
        common = {"disallowed-types": [f"std::cell::{t}" for t in ("Cell", "RefCell", "OnceCell", "LazyCell")]
                  + [f"std::sync::{t}" for t in ("Mutex", "RwLock", "OnceLock", "LazyLock")]
                  + [f"std::sync::atomic::Atomic{t}" for t in ("Bool", "U8", "U16", "U32", "U64", "Usize", "I8", "I16",
                                                               "I32", "I64", "Isize", "Ptr")],
                  "disallowed-macros": ["std::thread_local"]}
        banned = {"disallowed-methods": [f"sim_periph::model::ModelDef::{m}" for m in MODEL_METHODS]
                  + ANCHORED_QUERIES + CELL_MOVES}
        self.assertEqual(sorted(p.parent.name for p in ROOT.glob("crates/*/clippy.toml")), MODEL_CRATES)
        for crate in MODEL_CRATES:
            extras = common if crate == "sim-periph" else {**common, **banned}
            copy = tomllib.loads((ROOT / f"crates/{crate}/clippy.toml").read_text())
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
        advisories = tomllib.loads((ROOT / "deny.toml").read_text())["advisories"]
        self.assertEqual(advisories, {"yanked": "deny"})  # defaults for unmaintained and unsound, no ignore entries


if __name__ == "__main__":
    unittest.main()
