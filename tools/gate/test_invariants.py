"""Tests of the invariants scanner of gate statement 7 (tools/gate/invariants.py) and the model crates' lint settings
(one clippy run,
the scanner is the macro ban). The scanner runs on the fixture trees of testdata/invariants/ (testdata/SOURCES.txt);
none reads the live repository state, except the committed root clippy.toml, whose clippy run builds in a temporary
directory. The lint settings of the legacy workspace are legacy/tools/gate/test_lint_settings_legacy.py's."""
import os, pathlib, shutil, subprocess, sys, tempfile, tomllib, unittest

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import invariants  # noqa: E402

DATA = HERE / "testdata/invariants"
ROOT = HERE.parents[1]
NO_REASON = "without a reason (`invariant-not-enforced: <id> ...`)"
NO_REASON_CONST = "without a reason (`invariant-not-enforced: <id> ...` or `compile-time: ...`)"


def cargo_env(target):
    """The environment of a clippy run of a fixture crate outside the tree: its build in TARGET, with the toolchain of
    the root rust-toolchain.toml (rustup finds no toolchain file from a temporary directory)."""
    channel = tomllib.loads((ROOT / "rust-toolchain.toml").read_text())["toolchain"]["channel"]
    return {**os.environ, "CARGO_TARGET_DIR": str(target), "RUSTUP_TOOLCHAIN": channel}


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
        self.assertEqual(scan("entry-without-site").entries, 1)  # the planned draft is not read, the Limits bullet no entry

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
    def test_a_build_output_under_target_and_a_crate_outside_the_members_are_no_product_code(self):
        """The product code is the members' of the workspace data, not a fixed directory: crates/stray is no member."""
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            for path, text in (("crates/n/target/debug/src/gen.rs", "pub fn g() { assert!(x); }\n"),
                               ("crates/n/src/lib.rs", "pub fn f() {}\n"), ("crates/n/README.md", "# n\n"),
                               ("crates/n/Cargo.toml", '[package]\nname = "n"\n'),
                               ("Cargo.toml", '[workspace]\nmembers = ["crates/n"]\n'),
                               ("crates/stray/src/lib.rs", "pub fn s() { assert!(x); }\n"),
                               ("specs/architecture/a.md", "# a\n"), ("tools/x/src/a.rs", "pub fn t() { assert!(x); }\n")):
                (root / path).parent.mkdir(parents=True, exist_ok=True)
                (root / path).write_text(text)
            texts, docs, features = invariants.inputs(root)
            self.assertEqual(sorted(texts), ["crates/n/src/lib.rs"])
            self.assertEqual(sorted(docs), ["crates/n/README.md", "specs/architecture/a.md"])
            self.assertEqual(features, {"crates/n": frozenset()})
            self.assertEqual(invariants.check(root), (True, "0 compile-time, 0 named, 0 entries",
                                                      "0 compile-time, 0 named, 0 entries"))

    def test_a_planned_draft_is_no_design_the_scan_reads(self):
        """specs/planned/ holds drafts that aren't built: their entries need no site, and a site can't rest on one."""
        planned = "# Draft\n\n## Invariants not enforced by types\n- **`draft-only`**: not built yet.\n"
        site = "pub fn f() {\n    // invariant-not-enforced: draft-only (rests on a draft)\n    g();\n}\n"
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            for path, text in (("Cargo.toml", '[workspace]\nmembers = ["crates/n"]\n'),
                               ("crates/n/Cargo.toml", '[package]\nname = "n"\n'), ("crates/n/src/lib.rs", site),
                               ("specs/planned/m/draft.md", planned), ("specs/architecture/a.md", "# a\n")):
                (root / path).parent.mkdir(parents=True, exist_ok=True)
                (root / path).write_text(text)
            self.assertEqual(sorted(invariants.inputs(root)[1]), ["specs/architecture/a.md"])
            ok, _, text = invariants.check(root)
            self.assertEqual((ok, text), (False, "crates/n/src/lib.rs:2: invariant id `draft-only` has no entry in a "
                                                 "design's \"Invariants not enforced by types\""))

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


class LintSettingsTest(unittest.TestCase):
    # The bans of the root clippy.toml that the coding guidelines require ("Determinism hygiene"): no HashMap or
    # HashSet iteration, no wall clock, no thread_rng, no threads, and no skipped drop (mem::forget,
    # ManuallyDrop::new, Box::leak).
    ROOT_BANS = {"disallowed-types": ["std::collections::HashMap", "std::collections::HashSet", "std::time::Instant",
                                      "std::time::SystemTime", "rand::rngs::ThreadRng"],
                 "disallowed-methods": ["std::thread::spawn", "rand::thread_rng", "rand::rng",
                                        "std::mem::ManuallyDrop::new", "std::mem::forget", "std::boxed::Box::leak"]}
    # The complexity limits ("Simple over clever").
    ROOT_LIMITS = {"cognitive-complexity-threshold": 10, "too-many-lines-threshold": 60,
                   "excessive-nesting-threshold": 4, "too-many-arguments-threshold": 5}

    def test_the_root_clippy_toml_holds_every_ban_and_limit_of_the_guidelines(self):
        settings = tomllib.loads((ROOT / "clippy.toml").read_text())
        for key, paths in self.ROOT_BANS.items():
            with self.subTest(key=key):
                self.assertEqual([e["path"] for e in settings[key]], paths)
                self.assertTrue(all(e["reason"].strip() for e in settings[key]), key)
        self.assertEqual({k: settings[k] for k in self.ROOT_LIMITS}, self.ROOT_LIMITS)

    def test_skipped_drops(self):
        """The committed root clippy.toml refuses skipping the drop of a guard (a register's `RegMut` writes its cell
        when it drops): `mem::forget` of any value, `ManuallyDrop::new`, and `Box::leak` (peripheral-model.md
        "Power-on, reset, and snapshots"). The clippy lint `mem_forget` of the legacy workspace's lints is
        legacy/tools/gate/test_lint_settings_legacy.py's."""
        with tempfile.TemporaryDirectory() as tmp:
            crate = pathlib.Path(tmp) / "crate"
            shutil.copytree(DATA / "skipped-drops", crate)
            shutil.copy(ROOT / "clippy.toml", crate / "clippy.toml")
            env = cargo_env(pathlib.Path(tmp) / "target")
            r = subprocess.run(["cargo", "clippy", "--offline", "--quiet", "--", "-D", "clippy::disallowed_methods"],
                               cwd=crate, env=env, capture_output=True, text=True)
        self.assertNotEqual(r.returncode, 0)
        self.assertEqual(r.stderr.count("use of a disallowed method `std::mem::forget`"), 2, r.stderr)
        self.assertIn("use of a disallowed method `std::mem::ManuallyDrop::new`", r.stderr)
        self.assertIn("use of a disallowed method `std::boxed::Box::leak`", r.stderr)
        # the forget of the guard, the forget of a plain value, the ManuallyDrop, the leak, and "could not compile"
        self.assertEqual(r.stderr.count("error: "), 5, r.stderr)


if __name__ == "__main__":
    unittest.main()
