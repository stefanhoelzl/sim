"""The legacy-only tools out of `tools/` and `x` (feature 3, task 2; specs/planned/process-tooling/gate-tiers.md,
"Commands" and "What moves to `legacy/tools/`"; gate-map.md section 4).

They read the live tree by design, since they check the move itself; their exit: deleted with `legacy/`.
These tests read the live tree's files and change nothing. What they fix:
- The moved modules and data live under `legacy/tools/` at their relative paths (`tools/plan/plancheck.py` at
  `legacy/tools/plan/plancheck.py`, ...), with their tests; nothing under `tools/` (outside `testdata/`) keeps them,
  under their names or as byte-for-byte copies.
- The legacy parts of the modules that stay are defined only under `legacy/tools/` (any file there): `l4`'s cases
  (`CASES`, `EXCLUDED`), `cgprofile`'s `RULES`, `invariants`' `ModelDef` ban, and the legacy docs checks of `docs`
  (the symbol check, the `Crates:` line check, the `model-api` doc build), with `sim-docs-tests` named by none of
  `tools/gate/`'s modules.
- No Python module under `tools/` (outside `testdata/`) and not `x` imports a moved module or uses a moved symbol of a
  module that stays, and none names a moved path other than under `legacy/`.
- `x` offers neither `plan-check`, `regs`, `docs-gen`, nor `profile` in its usage or dispatch; it still offers the
  commands that stay; `./x bench` runs `legacy/tools/bench/bench.py`; `./x perf` and `./x bench` use
  `env/seccomp-perf.json`.
- `tools/gate/crate-groups.toml` doesn't exist: the groups live in each workspace's `[workspace.metadata.gate]`.
- `tools/layers/layers.toml` doesn't exist: the layer rules live in each workspace's data.
- `.config/nextest.toml` names no crate of `legacy/`; its legacy content, and that of the crate groups and the
  layer rules, is under `legacy/`.
- The generic parts stay importable from `tools/gate/`.
- The competitor benchmark's firmware and builder, root `bench/`, live at `legacy/bench/` (feature 5, task 7;
  specs/planned/process-tooling/cleanup.md, "bench/ to legacy/bench/"): each file tracked under `bench/` before the
  move is at `legacy/bench/<path>`, and root `bench/` doesn't exist. No Python module under `tools/` (outside
  `testdata/`, test modules included) and not `x` names a path that starts with `bench/` where `bench/` begins a
  path (not after `/`, a word character, or `-`, so `legacy/bench/` and `tools/bench/` don't match); `./x bench
  --build` runs `legacy/bench/build.py`.
"""
import ast, hashlib, importlib.machinery, importlib.util, json, pathlib, re, sys, tomllib, unittest
from unittest import mock

ROOT = pathlib.Path(__file__).resolve().parents[2]
TOOLS = ROOT / "tools"
LEGACY_TOOLS = ROOT / "legacy/tools"
X = ROOT / "x"
SELF = pathlib.Path(__file__).resolve()

# Each moved file, by its path under tools/ before the move; it lives at legacy/<path> after it.
MOVED_FILES = ["tools/plan/plancheck.py", "tools/plan/test_plancheck.py",
               "tools/docs/gen.py", "tools/docs/test_gen.py",
               "tools/bench/bench.py", "tools/bench/matrix.py", "tools/bench/test_bench.py", "tools/bench/README.md",
               "tools/gate/regsgen.py", "tools/gate/seams.py", "tools/gate/test_seams.py",
               "tools/gate/docs-symbols.toml"]
# The modules no code under tools/ and not x may import (tools/docs/gen.py is the module `gen`).
MOVED_MODULES = {"plancheck", "gen", "bench", "matrix", "regsgen", "seams"}
# Paths only legacy/ may name: the moved files and the directories that leave tools/ whole.
MOVED_PATH = re.compile(r"(?<!legacy/)\btools/(?:plan/|bench/|docs/gen\.py|gate/regsgen\.py|gate/seams\.py"
                        r"|gate/docs-symbols\.toml)")
# Root bench/, moved whole to legacy/bench/ (feature 5, task 7): `bench/` where it begins a path.
MOVED_BENCH_PATH = re.compile(r"(?<![\w/-])bench/")
# Each file tracked under root bench/ before its move, by its path under bench/; it lives at legacy/bench/<path> after.
BENCH_RESULTS = ["20261018T090659Z-c3e557cc8c19", "20261020T210508Z-1471a1100bcc", "20261020T211056Z-c18b487e6db0",
                 "20261020T234540Z-af8f0db9f82f", "20261021T111222Z-aa2b3af93beb", "20261021T135349Z-0c48556ae0bc",
                 "20261025T181206Z-a66889952490"]
BENCH_FILES = ["build.py", "renode/stm32l552-bench.repl",
               *(f"firmware/common/{n}" for n in ("bench.c", "bench.h", "sections.ld", "startup.c")),
               "firmware/coremark-port/core_portme.c", "firmware/coremark-port/core_portme.h",
               "firmware/embench-port/port.c",
               *(f"firmware/scenarios/{n}.c" for n in ("s2_mmio", "s3_dma", "s3_multitimer", "s3_timdma", "s3_timer",
                                                       "s4_startup")),
               *(f"firmware/targets/{t}/{n}" for t in ("qemu-an505", "renode-l552", "u585", "unicorn")
                 for n in ("memory.ld", "plat.c", "plat.h")),
               "firmware/targets/stm32/stm32.h",
               *(f"results/{r}.{e}" for r in BENCH_RESULTS for e in ("json", "txt"))]
# The legacy symbols of the modules that stay in tools/gate/, by module.
MOVED_SYMBOLS = {
    "l4": {"CASES", "EXCLUDED"},
    "cgprofile": {"RULES"},
    "invariants": {"model_ban_findings", "model_ban_inputs", "model_methods", "MODEL_TRAIT", "MODEL_BAN_CRATES",
                   "MODEL_METHOD", "MODEL_TRAIT_START"},
    "docs": {"SYMBOLS_FILE", "SYMBOL_GLOBS", "CRATES_GLOBS", "rust_words", "symbol_candidates", "resolves",
             "parse_misses", "symbol_findings", "all_misses", "format_misses", "external_packages", "crates_line",
             "crates_named", "crates_findings", "known_crates", "doc_build_check", "doc_build_argv", "doc_build_env",
             "doc_findings", "DOCS_LINTS"},
}
# Under legacy/tools/, some module defines each of these: the legacy part went there, not away.
LEGACY_DEFINES = {"CASES", "RULES", "model_ban_findings", "symbol_findings", "crates_findings", "doc_build_check"}
GONE_COMMANDS = ("plan-check", "regs", "docs-gen", "profile")
KEPT_COMMANDS = ("gate", "merge", "tools", "cargo", "test-tools", "mutants", "perf-baseline", "corpus", "hw", "env",
                 "perf", "vectors", "bench")
SECCOMP = ROOT / "env/seccomp-perf.json"
CRATE_FILES = [".config/nextest.toml"]


def tool_files(pattern):
    """The files under tools/ matching PATTERN, outside any testdata/ directory."""
    return sorted(p for p in TOOLS.rglob(pattern) if p.is_file() and "testdata" not in p.relative_to(TOOLS).parts)


def python_sources():
    """(label, source) of every Python module under tools/ (outside testdata/) and of x."""
    return [(str(p.relative_to(ROOT)), p.read_text()) for p in tool_files("*.py")] + [("x", X.read_text())]


def load_x():
    loader = importlib.machinery.SourceFileLoader("x_legacy_out", str(X))
    module = importlib.util.module_from_spec(importlib.util.spec_from_loader("x_legacy_out", loader))
    loader.exec_module(module)
    return module


def import_tool(name):
    """The module tools/gate/NAME, imported fresh from its path, with tools/gate/ on the path for its own imports."""
    gate_dir = str(TOOLS / "gate")
    if gate_dir not in sys.path:
        sys.path.insert(0, gate_dir)
    spec = importlib.util.spec_from_file_location(f"legacy_out_{name}", TOOLS / "gate" / f"{name}.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def top_level_names(tree):
    """The names a module defines at its top level: functions, classes, and assignment targets."""
    names = set()
    for node in tree.body:
        if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
            names.add(node.name)
        elif isinstance(node, (ast.Assign, ast.AnnAssign)):
            targets = node.targets if isinstance(node, ast.Assign) else [node.target]
            names |= {n.id for t in targets for n in ast.walk(t) if isinstance(n, ast.Name)}
    return names


def dotted_tail(node):
    """The last name of the expression NODE when it is a name or an attribute chain (`gate.l4` gives `l4`)."""
    if isinstance(node, ast.Name):
        return node.id
    if isinstance(node, ast.Attribute):
        return node.attr
    return None


def moved_uses(source):
    """The uses of moved modules and symbols in SOURCE: imports of MOVED_MODULES, `<module>.<symbol>` and
    `from <module> import <symbol>` of MOVED_SYMBOLS."""
    uses = []
    for node in ast.walk(ast.parse(source)):
        if isinstance(node, ast.Import):
            uses += [f"import {a.name}" for a in node.names if a.name.split(".")[0] in MOVED_MODULES]
        elif isinstance(node, ast.ImportFrom) and node.module:
            base = node.module.split(".")[0]
            if base in MOVED_MODULES:
                uses.append(f"from {node.module} import")
            uses += [f"from {base} import {a.name}" for a in node.names if a.name in MOVED_SYMBOLS.get(base, ())]
        elif isinstance(node, ast.Attribute) and node.attr in MOVED_SYMBOLS.get(dotted_tail(node.value), ()):
            uses.append(f"{dotted_tail(node.value)}.{node.attr}")
    return uses


def legacy_crates():
    """The package names of the crates of legacy/crates/."""
    return sorted(tomllib.loads(m.read_text())["package"]["name"] for m in (ROOT / "legacy/crates").glob("*/Cargo.toml"))


def named_crates(text, crates):
    return [c for c in crates if re.search(rf"(?<![\w-]){re.escape(c)}(?![\w-])", text)]


def usage_commands(doc):
    return set(re.findall(r"^\s*\./x ([a-z][a-z-]*)", doc, re.M))


def dispatch_commands(source):
    """The command strings `main` of x compares `cmd` with."""
    main = next(n for n in ast.parse(source).body if isinstance(n, ast.FunctionDef) and n.name == "main")
    out = set()
    for node in ast.walk(main):
        if isinstance(node, ast.Compare) and isinstance(node.left, ast.Name) and node.left.id == "cmd":
            for comp in node.comparators:
                consts = comp.elts if isinstance(comp, (ast.Tuple, ast.List, ast.Set)) else [comp]
                out |= {c.value for c in consts if isinstance(c, ast.Constant) and isinstance(c.value, str)}
    return out


class MovedFilesTest(unittest.TestCase):
    def test_each_moved_file_is_under_legacy_tools_at_its_relative_path(self):
        missing = [f"legacy/{p}" for p in MOVED_FILES if not (ROOT / "legacy" / p).is_file()]
        self.assertEqual(missing, [])

    def test_no_moved_file_stays_under_tools(self):
        self.assertEqual([p for p in MOVED_FILES if (ROOT / p).exists()], [])
        self.assertFalse((TOOLS / "plan").exists(), "tools/plan/ leaves whole")
        self.assertFalse((TOOLS / "bench").exists(), "tools/bench/ leaves whole")

    def test_no_module_of_a_moved_name_is_under_tools(self):
        names = {f"{m}.py" for m in MOVED_MODULES} | {"test_plancheck.py", "test_gen.py", "test_bench.py",
                                                       "test_seams.py", "docs-symbols.toml"}
        self.assertEqual([str(p.relative_to(ROOT)) for p in tool_files("*") if p.name in names], [])

    def test_nothing_under_tools_is_a_copy_of_a_moved_file(self):
        moved = {hashlib.sha256((ROOT / "legacy" / p).read_bytes()).hexdigest(): p
                 for p in MOVED_FILES if (ROOT / "legacy" / p).is_file()}
        self.assertTrue(moved, "no moved file is under legacy/tools/ yet")
        copies = [f"{p.relative_to(ROOT)} copies legacy/{moved[h]}" for p in tool_files("*")
                  if (h := hashlib.sha256(p.read_bytes()).hexdigest()) in moved]
        self.assertEqual(copies, [])

    def test_the_legacy_parts_of_the_staying_modules_are_defined_under_legacy_tools(self):
        defined = set()
        if LEGACY_TOOLS.is_dir():
            for p in LEGACY_TOOLS.rglob("*.py"):
                defined |= top_level_names(ast.parse(p.read_text()))
        self.assertEqual(sorted(LEGACY_DEFINES - defined), [])


class StayingModulesTest(unittest.TestCase):
    maxDiff = None

    def test_the_staying_modules_define_no_legacy_symbol(self):
        left = {}
        for module, symbols in MOVED_SYMBOLS.items():
            names = top_level_names(ast.parse((TOOLS / "gate" / f"{module}.py").read_text()))
            if kept := sorted(symbols & names):
                left[module] = kept
        self.assertEqual(left, {})

    def test_no_staying_module_names_the_doc_examples_crate_or_the_model_ban(self):
        hits = [f"{p.relative_to(ROOT)}: {word}" for p in tool_files("*.py") if p != SELF and not p.name.startswith("test_")
                for word in ("sim-docs-tests", "ModelDef", "crates/sim-machine/tests/firmware.py") if word in p.read_text()]
        self.assertEqual(hits, [])

    def test_no_tool_module_and_not_x_uses_a_moved_module_or_symbol(self):
        uses = [f"{label}: {use}" for label, source in python_sources() for use in moved_uses(source)]
        self.assertEqual(uses, [])

    def test_no_tool_module_and_not_x_names_a_moved_path_outside_legacy(self):
        hits = [f"{label}:{n}: {m.group(0)}" for label, source in python_sources() if label != str(SELF.relative_to(ROOT))
                for n, line in enumerate(source.splitlines(), 1) for m in MOVED_PATH.finditer(line)]
        self.assertEqual(hits, [])

    def test_the_generic_parts_stay_importable_from_tools_gate(self):
        wanted = {"gate": ["coverage_verdict", "below_full_coverage", "uncovered", "nextest_with_retry"],
                  "cgprofile": ["compare"],
                  "docs": ["link_findings", "readme_findings", "diagram_findings", "vale_check", "vale_files"],
                  "invariants": ["scan"],
                  "l4": ["console_verdict", "pins_verdict", "core_verdict", "clock_verdict", "corevalidation_verdict",
                         "run_cases"]}
        for name, attrs in wanted.items():
            module = import_tool(name)
            for attr in attrs:
                self.assertTrue(callable(getattr(module, attr, None)), f"{name}.{attr}")


class XCommandsTest(unittest.TestCase):
    def setUp(self):
        self.source = X.read_text()
        self.x = load_x()

    def test_the_usage_drops_the_moved_commands_and_keeps_the_rest(self):
        offered = usage_commands(self.x.__doc__)
        self.assertEqual(sorted(offered & set(GONE_COMMANDS)), [])
        self.assertEqual(sorted(set(KEPT_COMMANDS) - offered), [])

    def test_the_dispatch_drops_the_moved_commands_and_keeps_the_rest(self):
        dispatched = dispatch_commands(self.source)
        self.assertEqual(sorted(dispatched & set(GONE_COMMANDS)), [])
        self.assertEqual(sorted(set(KEPT_COMMANDS) - dispatched), [])

    def test_a_moved_command_is_an_unknown_command(self):
        for cmd in GONE_COMMANDS:
            with self.subTest(cmd):
                self.assert_unknown(cmd)

    def assert_unknown(self, cmd):
        with mock.patch.object(self.x, "run_in_env") as in_env, \
                mock.patch.object(self.x, "run_in_env_code", return_value=0) as in_env_code, \
                mock.patch.object(self.x.subprocess, "run") as run, \
                mock.patch.object(sys, "argv", ["x", cmd, "a"]), \
                self.assertRaisesRegex(SystemExit, rf"^unknown command '{cmd}'; see ./x --help$"):
            self.x.main()
        in_env.assert_not_called()
        in_env_code.assert_not_called()
        run.assert_not_called()

    def test_bench_runs_the_benchmark_from_legacy_tools(self):
        with mock.patch.object(self.x, "run_in_env") as in_env:
            self.x.bench([])
        argv = in_env.call_args.args[0]
        self.assertIn(str(ROOT / "legacy/tools/bench/bench.py"), argv)

    def test_bench_build_runs_the_builder_from_legacy_bench(self):
        with mock.patch.object(self.x, "run_in_env") as in_env:
            self.x.bench(["--build", "--only", "u585"])
        argvs = [c.args[0] for c in in_env.call_args_list]
        builds = [a for a in argvs if str(ROOT / "legacy/bench/build.py") in a]
        self.assertEqual(len(builds), 1, argvs)
        self.assertEqual(builds[0][builds[0].index(str(ROOT / "legacy/bench/build.py")) + 1:], ["--only", "u585"])
        self.assertEqual([a for a in argvs if str(ROOT / "bench/build.py") in a], [])

    def test_perf_and_bench_use_the_seccomp_profile_in_env(self):
        self.assertIn(f"seccomp={SECCOMP}", self.x.PERF_OPTS)
        self.assertEqual(self.x.perf_command(["stat"])[1], self.x.PERF_OPTS)

    def test_the_seccomp_profile_in_env_allows_perf_events(self):
        self.assertTrue(SECCOMP.is_file(), "env/seccomp-perf.json")
        self.assertIn("perf_event_open", json.dumps(json.loads(SECCOMP.read_text())))


class BenchMovedTest(unittest.TestCase):
    def test_each_bench_file_is_under_legacy_bench_at_its_path(self):
        self.assertEqual(len(BENCH_FILES), 42)  # the 42 tracked files of the plan's assumption
        missing = [f"legacy/bench/{p}" for p in BENCH_FILES if not (ROOT / "legacy/bench" / p).is_file()]
        self.assertEqual(missing, [])

    def test_root_bench_is_gone(self):
        self.assertFalse((ROOT / "bench").exists(), "bench/ leaves the root whole")

    def test_the_pattern_matches_bench_where_it_begins_a_path(self):
        begins = ['"bench/build.py"', 'ROOT / "bench/x"', "bench/results", "(bench/renode)", "`bench/a`"]
        inside = ["legacy/bench/build.py", "tools/bench/bench.py", "mybench/a", "s-bench/a", "x_bench/a", "bench.py"]
        self.assertEqual([t for t in begins + inside if MOVED_BENCH_PATH.search(t)], begins)

    def test_no_tool_module_and_not_x_names_root_bench(self):
        hits = [f"{label}:{n}: {line.strip()}" for label, source in python_sources()
                if label != str(SELF.relative_to(ROOT))
                for n, line in enumerate(source.splitlines(), 1) if MOVED_BENCH_PATH.search(line)]
        self.assertEqual(hits, [])


class CrateListsTest(unittest.TestCase):
    def test_the_crate_lists_of_tools_and_the_root_name_no_legacy_crate(self):
        crates = legacy_crates()
        self.assertIn("sim-engine", crates)  # the source of the names is right
        named = {f: names for f in CRATE_FILES if (names := named_crates((ROOT / f).read_text(), crates))}
        self.assertEqual(named, {})

    def test_the_root_crate_groups_file_is_gone(self):
        self.assertFalse((ROOT / "tools/gate/crate-groups.toml").exists(), "tools/gate/crate-groups.toml")

    def test_the_root_layers_file_is_gone(self):
        self.assertFalse((ROOT / "tools/layers/layers.toml").exists(), "tools/layers/layers.toml")

    def test_the_legacy_crate_lists_are_under_legacy(self):
        crates = legacy_crates()
        for path in ("legacy/tools/gate/crate-groups.toml", "legacy/tools/layers/layers.toml"):
            with self.subTest(path):
                self.assertTrue((ROOT / path).is_file(), path)
                self.assertEqual(sorted(set(crates) - set(named_crates((ROOT / path).read_text(), crates))), [])

    def test_the_legacy_props_filter_is_under_legacy(self):
        candidates = [ROOT / "legacy/.config/nextest.toml", *sorted(LEGACY_TOOLS.rglob("nextest.toml"))] \
            if LEGACY_TOOLS.is_dir() else [ROOT / "legacy/.config/nextest.toml"]
        filters = [tomllib.loads(p.read_text()).get("profile", {}).get("props", {}).get("default-filter", "")
                   for p in candidates if p.is_file()]
        self.assertTrue(any("sim-engine::jit" in f for f in filters), "the legacy props filter")


if __name__ == "__main__":
    unittest.main()
