"""corpus/build.py builds every cache entry aside and moves it in in one step: two builds of one key at once both end with a
usable result, without a lock. A failed build is never cached. A fake recipe stands in for the toolchains; git and the file
system are real."""
import importlib.machinery, importlib.util, json, pathlib, subprocess, tempfile, threading, unittest
from unittest import mock

ROOT = pathlib.Path(__file__).resolve().parents[2]
loader = importlib.machinery.SourceFileLoader("corpus_build", str(ROOT / "corpus/build.py"))
spec = importlib.util.spec_from_loader("corpus_build", loader)
build = importlib.util.module_from_spec(spec)
loader.exec_module(build)

SUITE = {"name": "fake", "repo": "unused", "commit": "c0"}


class FakeRecipe:
    """Writes one test with a file in the place of its ELF; BARRIER: both builds are inside `build` at the same moment."""

    def __init__(self, barrier=None, failing=False, tests=True, failures=()):
        self.barrier, self.failing, self.tests, self.failures, self.work = barrier, failing, tests, list(failures), []

    def fetch(self, logf):
        pass

    def config(self):
        return {"fake": 1}

    def build(self, work, dest, jobs, logf):
        self.work.append(work)
        (work / "partial").write_text("mine")
        if self.barrier:
            self.barrier.wait(timeout=30)
        if self.failing:
            raise RuntimeError("the toolchain failed")
        tests = []
        if self.tests:
            (dest / "a.elf").write_bytes(b"not an ELF")
            tests = [{"name": "a", "elf": "a.elf"}]
        return tests, self.failures, {"marker": threading.current_thread().name}


class CacheCase(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.cache = pathlib.Path(tmp.name)
        for name, value in (("OUT", self.cache / "corpus"), ("BUILD", self.cache / "build"), ("SRC", self.cache / "src-aside"),
                            ("CACHE", self.cache)):
            patcher = mock.patch.object(build, name, value)
            patcher.start()
            self.addCleanup(patcher.stop)

    def in_threads(self, *fns):
        results, errors = [None] * len(fns), []

        def call(i, fn):
            try:
                results[i] = fn()
            except Exception as e:  # noqa: BLE001  (the test looks at every error)
                errors.append(e)

        threads = [threading.Thread(target=call, args=(i, fn)) for i, fn in enumerate(fns)]
        for t in threads:
            t.start()
        for t in threads:
            t.join(timeout=60)
        self.assertEqual(errors, [])
        return results


class BuildSuiteTest(CacheCase):
    def test_two_builds_of_one_key_at_once_both_end_with_a_usable_result(self):
        recipe = FakeRecipe(threading.Barrier(2))
        results = self.in_threads(*[lambda: build.build_suite(SUITE, recipe, "k", "image", 1, False)] * 2)
        dest = build.OUT / "k"
        self.assertEqual(results, [dest, dest])
        self.assertEqual(json.loads((dest / "manifest.json").read_text())["cache_key"], "k")
        self.assertEqual(len(set(recipe.work)), 2, "each build has a work directory of its own")
        self.assertEqual([p.name for p in build.OUT.iterdir()], ["k"], "no stage directory is left")
        self.assertEqual(list(build.BUILD.iterdir()), [], "no work directory is left")

    def test_an_existing_destination_counts_as_built(self):
        dest = build.OUT / "k"
        dest.mkdir(parents=True)
        (dest / "manifest.json").write_text("{}")
        recipe = FakeRecipe()
        self.assertEqual(build.build_suite(SUITE, recipe, "k", "image", 1, False), dest)
        self.assertEqual(recipe.work, [])

    def assert_nothing_left(self):
        self.assertEqual(list(build.OUT.iterdir()), [], "nothing published and no .tmp-* stage is left")
        self.assertEqual(list(build.BUILD.iterdir()), [])

    def test_a_failed_build_publishes_nothing_and_removes_its_work_and_stage(self):
        with self.assertRaisesRegex(RuntimeError, "the toolchain failed"):
            build.build_suite(SUITE, FakeRecipe(failing=True), "k", "image", 1, False)
        self.assertFalse((build.OUT / "k").exists())
        self.assert_nothing_left()

    def test_a_failed_build_with_keep_build_keeps_its_work_and_stage(self):
        with self.assertRaisesRegex(RuntimeError, "the toolchain failed"):
            build.build_suite(SUITE, FakeRecipe(failing=True), "k", "image", 1, True)
        self.assertEqual([p.name[:5] for p in build.OUT.iterdir()], [".tmp-"])
        self.assertEqual(len(list(build.BUILD.iterdir())), 1)

    def test_a_suite_with_no_elf_is_not_cached(self):
        with self.assertRaisesRegex(RuntimeError, "fake: no ELF built"):
            build.build_suite(SUITE, FakeRecipe(tests=False), "k", "image", 1, False)
        self.assert_nothing_left()

    def test_an_unexpected_build_failure_is_not_cached(self):
        failed = {"name": "b", "reason": "crate download failed"}
        with self.assertRaisesRegex(RuntimeError, "fake: b: crate download failed"):
            build.build_suite(SUITE, FakeRecipe(failures=[failed]), "k", "image", 1, False)
        self.assert_nothing_left()

    def test_an_expected_build_failure_is_cached_and_stays_in_the_manifest(self):
        failed = {"name": "b", "reason": "the compiler rejects it"}
        suite = {**SUITE, "expected_failures": [{"name": "b", "reason": "upstream bug"}]}
        dest = build.build_suite(suite, FakeRecipe(failures=[failed]), "k", "image", 1, False)
        self.assertEqual(json.loads((dest / "manifest.json").read_text())["build_failures"], [failed])

    def test_rejected_needs_a_name_and_a_reason_in_the_list_of_the_suite(self):
        failed = {"name": "b", "reason": "r"}
        self.assertEqual(build.rejected(SUITE, [{}], []), [])
        self.assertEqual(build.rejected(SUITE, [], []), ["fake: no ELF built"])
        self.assertEqual(build.rejected(SUITE, [{}], [failed]), ["fake: b: r"])
        for entry in ({"name": "b"}, {"name": "b", "reason": ""}, {"name": "c", "reason": "x"}):
            self.assertEqual(build.rejected({**SUITE, "expected_failures": [entry]}, [{}], [failed]), ["fake: b: r"], entry)
        self.assertEqual(build.rejected({**SUITE, "expected_failures": [{"name": "b", "reason": "x"}]}, [{}], [failed]), [])

    def test_a_destination_without_a_manifest_is_no_result(self):
        real_rename = pathlib.Path.rename

        def other_build(path, target):
            pathlib.Path(target).mkdir()
            (pathlib.Path(target) / "stray").write_text("")
            return real_rename(path, target)

        with mock.patch.object(pathlib.Path, "rename", other_build), self.assertRaises(OSError):
            build.build_suite(SUITE, FakeRecipe(), "k", "image", 1, False)


class SuiteBuildFailureTest(CacheCase):
    """What each recipe does with a tool that fails: the tool stands in, the rest is real."""

    def tree(self, *files):
        for path, text in files:
            (self.cache / path).parent.mkdir(parents=True, exist_ok=True)
            (self.cache / path).write_text(text)

    def embassy(self):
        self.tree(("src/tests/stm32/Cargo.toml", '[features]\nf = []\n[[bin]]\nname = "a"\n'), ("src/tests/stm32/src/bin/a.rs", ""),
                  ("overlay/Cargo.lock", ""))
        recipe = build.Embassy({"commit": "c", "features": "f", "name": "embassy", "repo": "r"})
        recipe.src, recipe.overlay = self.cache / "src", self.cache / "overlay"
        recipe.fetch = lambda logf: None
        recipe.toolchain = lambda logf: ({}, "1.0", "rustc 1.0")
        return recipe

    def test_an_embassy_crate_download_failure_is_not_cached(self):
        with mock.patch.object(build, "run", return_value=101) as run, self.assertRaisesRegex(RuntimeError, "embassy: a: "):
            build.build_suite(self.embassy().s, self.embassy(), "k", "image", 1, False)
        self.assertTrue(run.called)
        self.assertFalse((build.OUT / "k").exists())

    def test_an_embassy_cargo_failure_counts_even_when_every_elf_is_there(self):
        def run(cmd, cwd=None, env=None, logfile=None, check=True):
            elf = pathlib.Path(env["CARGO_TARGET_DIR"]) / build.EMBASSY_TARGET / "release/a"
            elf.parent.mkdir(parents=True, exist_ok=True)
            elf.write_bytes(b"x")
            return 101

        work, dest = self.cache / "w", self.cache / "d"
        (dest / "logs").mkdir(parents=True)
        work.mkdir()
        with mock.patch.object(build, "run", run):
            tests, failures, _ = self.embassy().build(work, dest, 1, dest / "logs/build.log")
        self.assertEqual(len(tests), 1)
        self.assertEqual([f["name"] for f in failures], ["cargo build"])

    def test_a_good_embassy_build_has_no_failure(self):
        def run(cmd, cwd=None, env=None, logfile=None, check=True):
            elf = pathlib.Path(env["CARGO_TARGET_DIR"]) / build.EMBASSY_TARGET / "release/a"
            elf.parent.mkdir(parents=True, exist_ok=True)
            elf.write_bytes(b"x")
            return 0

        work, dest = self.cache / "w", self.cache / "d"
        (dest / "logs").mkdir(parents=True)
        work.mkdir()
        with mock.patch.object(build, "run", run):
            tests, failures, _ = self.embassy().build(work, dest, 1, dest / "logs/build.log")
        self.assertEqual((len(tests), failures), (1, []))

    def zephyr_run(self, code):
        def run(cmd, cwd=None, env=None, logfile=None, check=True):
            outdir = pathlib.Path(cmd[cmd.index("--outdir") + 1])
            outdir.mkdir(parents=True)
            (outdir / "twister.json").write_text('{"testsuites": []}')
            return code

        return run

    def zephyr(self, code):
        recipe = build.Zephyr({"commit": "c", "board": "b", "name": "zephyr", "repo": "r"})
        recipe.pyextra = lambda logf: self.cache
        work, dest = self.cache / "w", self.cache / "d"
        (dest / "logs").mkdir(parents=True)
        work.mkdir()
        with mock.patch.object(build, "run", self.zephyr_run(code)):
            return recipe.build(work, dest, 1, dest / "logs/build.log")

    def test_a_twister_failure_with_no_failed_scenario_counts(self):
        names = [f["name"] for f in self.zephyr(1)[1]]
        self.assertEqual(names, ["twister", "twister.hw_stack_protection"])

    def test_a_good_twister_run_has_no_failure(self):
        self.assertEqual(self.zephyr(0)[1], [])

    def cmsis(self, code):
        self.tree(("src/CMSIS/CoreValidation/Project/x", ""))
        recipe = build.Cmsis6({"commit": "c", "name": "cmsis6", "repo": "r"})
        recipe.src, recipe.packs = self.cache / "src", lambda lock, logf: self.cache
        work, dest = self.cache / "w", self.cache / "d"
        (dest / "logs").mkdir(parents=True)
        work.mkdir()

        def run(cmd, cwd=None, env=None, logfile=None, check=True):
            bt = cmd[cmd.index("--context") + 1].split(".")[1].split("+")[0]
            elf = pathlib.Path(cwd) / f"build/{build.CMSIS_TARGET}/GCC/{bt}/Validation/outdir/Validation.elf"
            elf.parent.mkdir(parents=True, exist_ok=True)
            elf.write_bytes(b"x")
            return code

        with mock.patch.object(build, "run", run), mock.patch.object(build, "out", return_value="1.2"), \
                mock.patch.object(build.shutil, "which", return_value="/gcc"):
            return recipe.build(work, dest, 1, dest / "logs/build.log")

    def test_a_cbuild_failure_counts_even_when_the_elf_is_there(self):
        tests, failures, _ = self.cmsis(1)
        self.assertEqual((tests, len(failures)), ([], len(build.CMSIS_BUILD_TYPES)))

    def test_a_good_cbuild_has_no_failure(self):
        tests, failures, _ = self.cmsis(0)
        self.assertEqual((len(tests), failures), (len(build.CMSIS_BUILD_TYPES), []))


class CommandTest(CacheCase):
    def test_a_hung_command_fails(self):
        with mock.patch.object(build, "COMMAND_TIMEOUT", 0.2), self.assertRaises(subprocess.TimeoutExpired):
            build.run(["sleep", "30"], logfile=self.cache / "log")
        with mock.patch.object(build, "COMMAND_TIMEOUT", 0.2), self.assertRaises(subprocess.TimeoutExpired):
            build.run(["sleep", "30"])
        with mock.patch.object(build, "COMMAND_TIMEOUT", 0.2), self.assertRaises(subprocess.TimeoutExpired):
            build.out(["sleep", "30"])

    def test_no_command_waits_on_stdin(self):
        self.assertEqual(build.out(["sh", "-c", "wc -c"]), "0")


class AsideTest(CacheCase):
    def test_two_fills_of_one_entry_at_once_both_get_it(self):
        barrier, dest = threading.Barrier(2), self.cache / "entry"

        def fill(tmp):
            (tmp / "made-by").write_text(threading.current_thread().name)
            barrier.wait(timeout=30)

        results = self.in_threads(*[lambda: build.aside(dest, fill)] * 2)
        self.assertEqual(results, [dest, dest])
        self.assertTrue((dest / "made-by").is_file())
        self.assertEqual([p.name for p in self.cache.iterdir() if p.name.startswith(".tmp")], [])

    def test_an_existing_entry_is_not_filled(self):
        dest = self.cache / "entry"
        dest.mkdir()
        build.aside(dest, lambda tmp: self.fail("filled"))

    def test_a_failed_fill_leaves_nothing(self):
        def fill(tmp):
            (tmp / "partial").write_text("")
            raise RuntimeError("download failed")

        with self.assertRaisesRegex(RuntimeError, "download failed"):
            build.aside(self.cache / "entry", fill)
        self.assertEqual(sorted(p.name for p in self.cache.iterdir() if p.name != "corpus" and p.name != "src"), [])


class PyextraTest(CacheCase):
    def test_an_interrupted_entry_does_not_count_nor_does_what_an_older_tree_left_in_place(self):
        recipe = build.Zephyr({"commit": "c", "board": "b", "name": "zephyr", "repo": "r"})
        req = recipe.overlay / "twister-requirements.txt"
        older = self.cache / "pyextra" / build.sha256_file(req)[:16]  # an older tree fills this path in place: no .done yet
        older.mkdir(parents=True)
        (older / "partial").write_text("")
        filled = []

        def run(cmd, cwd=None, env=None, logfile=None, check=True):
            target = pathlib.Path(cmd[cmd.index("--target") + 1])
            (target / "half").write_text("")
            if not filled:
                filled.append(target)
                raise KeyboardInterrupt
            (target / "whole").write_text("")
            return 0

        with mock.patch.object(build, "run", run):
            with self.assertRaises(KeyboardInterrupt):
                recipe.pyextra(self.cache / "log")
            entry = recipe.pyextra(self.cache / "log")
        self.assertNotEqual(entry, older)
        self.assertTrue((entry / "whole").exists())
        self.assertTrue((older / "partial").exists(), "what another tree writes stays")


class FetchTest(CacheCase):
    def setUp(self):
        super().setUp()
        self.upstream = self.cache / "upstream"
        self.upstream.mkdir()

        def git(*args):
            return subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@x", "-c", "commit.gpgsign=false", *args],
                                  cwd=self.upstream, stdin=subprocess.DEVNULL, check=True, capture_output=True, text=True,
                                  timeout=60).stdout.strip()

        git("init", "-q", "-b", "main")
        git("config", "uploadpack.allowAnySHA1InWant", "true")
        (self.upstream / "a.txt").write_text("source\n")
        git("add", "-A")
        git("commit", "-q", "-m", "start")
        self.commit = git("rev-parse", "HEAD")
        self.log = self.cache / "fetch.log"

    def fetch(self, spec_more=None):
        src = build.source_dir("fake", {"commit": self.commit, **(spec_more or {})})
        return build.aside(src, lambda d: build.git_fetch(d, str(self.upstream), self.commit, self.log))

    def test_two_fetches_at_once_end_with_one_source(self):
        src = self.in_threads(*[self.fetch] * 2)[0]
        self.assertEqual((src / "a.txt").read_text(), "source\n")
        self.assertEqual(sorted(p.name for p in src.parent.iterdir()), [src.name])

    def test_a_finished_fetch_is_not_repeated(self):
        src = self.fetch()
        self.assertEqual(build.aside(src, lambda d: self.fail("fetched again")), src)

    def test_a_fetch_of_another_spec_leaves_the_live_source_alone(self):
        live = self.fetch()
        (live / "in-use-by-another-gate").write_text("")
        other = self.fetch({"modules": ["m"]})
        self.assertNotEqual(other, live)
        self.assertTrue((live / "in-use-by-another-gate").exists())
        self.assertTrue((other / "a.txt").is_file())

    def test_every_recipe_has_its_source_under_a_key_of_its_own(self):
        z = {"commit": "c", "name": "z", "repo": "r"}
        with mock.patch.object(build, "ZEPHYR_MODULES", ["other"]):
            changed = build.Zephyr(z).src
        self.assertNotEqual(build.Zephyr(z).src, changed, "a change of the fetch is another directory")
        self.assertEqual(build.Zephyr(z).src.parent, build.SRC)
        self.assertNotEqual(build.Zephyr(z).src, build.Zephyr({**z, "commit": "d"}).src)
        for recipe in (build.Embassy, build.Cmsis6):
            self.assertEqual(recipe(z).src.parent, build.SRC)
        self.assertEqual(build.Cube(z).src.parent, build.SRC)

    def test_a_failed_download_fails_and_publishes_nothing(self):
        src = self.cache / "src-aside/fake"
        with self.assertRaises(RuntimeError):
            build.aside(src, lambda d: build.git_fetch(d, str(self.cache / "nowhere"), "0" * 40, self.log))
        self.assertFalse(src.exists())
        self.assertEqual(list(src.parent.iterdir()), [])


if __name__ == "__main__":
    unittest.main()
