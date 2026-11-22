"""Tests of the hidden-seams check of gate statement 7 (tools/gate/seams.py), one rule each, on source texts in memory
and on a temporary tree; none reads the live repository state."""
import pathlib, sys, tempfile, unittest

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import seams  # noqa: E402

INSTANT = "`fx.instant()`"
NOW_INSTANT = "`now().instant()`"
BUS = "a `bus` parameter of an `#[on]` method"
NOW = "fn at(&mut self, fx: &mut Effects) {\n    let now = fx.instant();\n}\n"
UP = "fn up(&mut self, req: CatchUpRequest) {\n    let now = req.now().instant();\n}\n"
MASTER = "#[on(Step::events(&self.go))]\nfn copy(&mut self, fx: &mut Effects, bus: &mut dyn Bus) {}\n"


def found(texts, instant=(), now=(), bus=()):
    return seams.findings(texts, {INSTANT: list(instant), NOW_INSTANT: list(now), BUS: list(bus)})


def listed_users():
    """{path: text} with one use of each seam in each file the module lists for it."""
    files = {}
    for seam, use in ((INSTANT, NOW), (NOW_INSTANT, UP), (BUS, MASTER)):
        files.update({p: files.get(p, "") + use for p in seams.SEAMS[seam]})
    return files


class InstantTest(unittest.TestCase):
    def test_a_call_in_a_listed_file_passes(self):
        self.assertEqual(found({"a.rs": NOW}, instant=["a.rs"]), [])

    def test_a_call_outside_the_list_fails_at_its_line(self):
        self.assertEqual(found({"a.rs": NOW}),
                         ["a.rs:2: `fx.instant()` outside the users tools/gate/seams.py lists"])

    def test_every_call_is_a_finding(self):
        self.assertEqual(len(found({"a.rs": NOW + NOW})), 2)

    def test_spaces_around_the_dot_still_call_it(self):
        self.assertEqual(seams.instant_lines("let t = fx . instant ();"), [1])

    def test_a_comment_or_a_string_is_no_call(self):
        self.assertEqual(found({"a.rs": "// fx.instant()\n/// fx.instant()\nlet s = \"fx.instant()\";\n"}), [])

    def test_another_method_named_instant_is_no_call(self):
        self.assertEqual(seams.instant_lines("let t = now.instant(); let u = effects_fx.instant();"), [])


class NowInstantTest(unittest.TestCase):
    def test_a_call_in_a_listed_file_passes(self):
        self.assertEqual(found({"a.rs": UP}, now=["a.rs"]), [])

    def test_a_call_on_a_request_s_now_outside_the_list_fails_at_its_line(self):
        self.assertEqual(found({"a.rs": UP}),
                         ["a.rs:2: `now().instant()` outside the users tools/gate/seams.py lists"])

    def test_a_call_on_a_default_now_counts(self):
        self.assertEqual(seams.now_instant_lines("let t = Now::default().instant();"), [1])
        self.assertEqual(seams.now_instant_lines("let t = sim_periph::time::Now :: default ( ) . instant ();"), [1])

    def test_spaces_inside_the_chain_still_call_it(self):
        self.assertEqual(seams.now_instant_lines("if due <= req . now ( ) . instant ( ) {}"), [1])

    def test_a_comment_or_a_string_is_no_call(self):
        self.assertEqual(found({"a.rs": "// req.now().instant()\nlet s = \"Now::default().instant()\";\n"}), [])

    def test_a_now_value_or_another_method_is_no_call(self):
        code = "let v = req.now().value(&step); let t = now.instant(); let u = snow().instant(); let w = now().at();"
        self.assertEqual(seams.now_instant_lines(code), [])


class BusTest(unittest.TestCase):
    def test_an_on_method_with_a_bus_in_a_listed_file_passes(self):
        self.assertEqual(found({"a.rs": MASTER}, bus=["a.rs"]), [])

    def test_an_on_method_with_a_bus_outside_the_list_fails_at_its_fn(self):
        self.assertEqual(found({"a.rs": MASTER}),
                         ["a.rs:2: a `bus` parameter of an `#[on]` method outside the users tools/gate/seams.py lists"])

    def test_a_bus_through_a_path_counts(self):
        self.assertEqual(seams.bus_lines("#[on(x)]\nfn f(&mut self, bus: &mut dyn sim_periph::Bus) {}"), [2])

    def test_a_bus_with_a_lifetime_counts(self):
        self.assertEqual(seams.bus_lines("#[on(x)]\nfn f<'a>(&mut self, bus: &'a mut dyn Bus) {}"), [2])
        self.assertEqual(seams.bus_lines("#[on(x)]\nfn f(&mut self, bus: & '_ mut dyn ::sim_periph::Bus) {}"), [2])

    def test_further_attributes_and_generics_between_attribute_and_parameters_count(self):
        code = "#[on(due(self.tick(), *self.at))]\n#[inline]\npub fn f<T>(&mut self, bus: &mut dyn Bus) {}"
        self.assertEqual(seams.bus_lines(code), [3])

    def test_a_helper_without_on_takes_a_bus_freely(self):
        self.assertEqual(seams.bus_lines("fn transfer(&self, now: Instant, bus: &mut dyn Bus) {}"), [])

    def test_an_on_method_without_a_bus_is_no_use(self):
        self.assertEqual(seams.bus_lines("#[on(x)]\nfn f(&mut self, fx: &mut Effects) {}\n"
                                         "fn g(&self, bus: &mut dyn Bus) {}"), [])

    def test_a_catch_up_method_is_no_on_method(self):
        self.assertEqual(seams.bus_lines("#[catch_up]\nfn up(&mut self, req: CatchUpRequest, bus: &mut dyn Bus) {}"),
                         [])

    def test_another_parameter_of_type_bus_is_no_use(self):
        self.assertEqual(seams.bus_lines("#[on(x)]\nfn f(&mut self, port: &mut dyn Bus) {}"), [])

    def test_an_attribute_in_a_string_or_comment_is_no_use(self):
        self.assertEqual(found({"a.rs": "// #[on(x)]\nlet s = \"#[on(x)] fn f(bus: &mut dyn Bus)\";\n"}), [])

    def test_an_on_attribute_without_a_fn_or_parameters_is_no_use(self):
        self.assertEqual(seams.bus_lines("#[on(x)]"), [])
        self.assertEqual(seams.bus_lines("#[on(x)]\nfn f"), [])


class ListTest(unittest.TestCase):
    def test_a_listed_file_without_a_use_fails(self):
        self.assertEqual(found({"a.rs": "fn f() {}\n"}, instant=["a.rs"], bus=["b.rs"]),
                         ["a.rs:1: listed in tools/gate/seams.py as a user of `fx.instant()`, but has none",
                          "b.rs:1: listed in tools/gate/seams.py as a user of a `bus` parameter of an `#[on]` method, "
                          "but has none"])

    def test_the_findings_are_sorted_by_path_and_line(self):
        out = found({"b.rs": NOW, "a.rs": "\n" * 9 + NOW + NOW})
        self.assertEqual([f.split(": ")[0] for f in out], ["a.rs:11", "a.rs:14", "b.rs:2"])

    def test_the_module_list_is_the_default(self):
        self.assertEqual(seams.findings(listed_users()), [])

    def test_each_listed_path_is_a_rust_file_under_the_source_dirs(self):
        for allowed in seams.SEAMS.values():
            self.assertEqual(allowed, sorted(set(allowed), key=allowed.index))
            for path in allowed:
                self.assertTrue(path.endswith(".rs") and path.split("/")[0] in seams.SOURCE_DIRS, path)


class CheckTest(unittest.TestCase):
    def tree(self, files):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = pathlib.Path(tmp.name)
        for path, text in files.items():
            (root / path).parent.mkdir(parents=True, exist_ok=True)
            (root / path).write_text(text)
        return root

    def test_a_tree_with_only_the_listed_users_passes(self):
        self.assertEqual(seams.check(self.tree(listed_users())),
                         (True, "hidden seams: only the listed users", "hidden seams: only the listed users"))

    def test_a_tree_with_another_user_fails_with_the_first_finding(self):
        files = listed_users() | {"crates/a/src/lib.rs": NOW}
        ok, detail, text = seams.check(self.tree(files))
        self.assertFalse(ok)
        self.assertEqual(detail, "1 hidden-seam findings: crates/a/src/lib.rs:2: `fx.instant()` outside the users "
                                 "tools/gate/seams.py lists")
        self.assertEqual(text, detail.split("findings: ", 1)[1])

    def test_target_and_other_files_are_not_read(self):
        root = self.tree({"crates/target/debug/x.rs": NOW, "crates/a/src/x.txt": NOW, "tools/x.rs": NOW})
        self.assertEqual(seams.inputs(root), {})


if __name__ == "__main__":
    unittest.main()
