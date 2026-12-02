"""The source-only suites of corpus/build.py: a suite of `kind = "source"` gets exactly its pinned commit, and the
submodules it lists at the commits that commit pins, into its source directory, and a manifest that names it; nothing
is built. Upstreams are local repositories below target/."""
import importlib.util, json, os, pathlib, shutil, subprocess, unittest, uuid
from unittest import mock

ROOT = pathlib.Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location("corpus_build", ROOT / "corpus/build.py")
build = importlib.util.module_from_spec(spec)
spec.loader.exec_module(build)

GIT_ENV = {"GIT_CONFIG_NOSYSTEM": "1", "GIT_CONFIG_GLOBAL": os.devnull, "GIT_AUTHOR_NAME": "t",
           "GIT_AUTHOR_EMAIL": "t@t", "GIT_COMMITTER_NAME": "t", "GIT_COMMITTER_EMAIL": "t@t",
           # submodules from local paths (git refuses the file protocol for them by default)
           "GIT_CONFIG_COUNT": "1", "GIT_CONFIG_KEY_0": "protocol.file.allow", "GIT_CONFIG_VALUE_0": "always"}


def git(cwd, *args):
    return subprocess.run(["git", *args], cwd=cwd, check=True, capture_output=True, text=True,
                          stdin=subprocess.DEVNULL, timeout=60).stdout.strip()


def commit(repo, name, text):
    """Writes TEXT to REPO/NAME and commits it; the commit."""
    (repo / name).write_text(text)
    git(repo, "add", name)
    git(repo, "commit", "-q", "-m", text)
    return git(repo, "rev-parse", "HEAD")


def new_repo(path):
    path.mkdir(parents=True)
    git(path, "init", "-q")
    return path


class SourceSuiteTest(unittest.TestCase):
    def setUp(self):
        self.dir = ROOT / "target" / "test-corpus" / uuid.uuid4().hex[:8]
        self.addCleanup(shutil.rmtree, self.dir, ignore_errors=True)
        cache = self.dir / "cache"
        for name, value in {"CACHE": cache, "SRC": cache / "src-aside", "BUILD": cache / "build",
                            "OUT": cache / "corpus", "log": lambda msg: None}.items():
            patcher = mock.patch.object(build, name, value)
            patcher.start()
            self.addCleanup(patcher.stop)
        patcher = mock.patch.dict(os.environ, GIT_ENV)
        patcher.start()
        self.addCleanup(patcher.stop)

    def fetch(self, suite):
        """The manifest and the source directory of building SUITE."""
        recipe = build.recipe_of(suite)
        dest = build.build_suite(suite, recipe, build.cache_key(suite, recipe, "img"), "img", 1, False)
        manifest = json.loads((dest / "manifest.json").read_text())
        return manifest, build.CACHE / manifest["source"]

    def test_the_pinned_commit_not_the_tip_is_fetched_and_nothing_is_built(self):
        up = new_repo(self.dir / "up")
        pinned = commit(up, "f", "pinned")
        commit(up, "f", "tip")
        suite = {"name": "p", "kind": "source", "repo": up.as_uri(), "ref": "v1", "commit": pinned}
        manifest, src = self.fetch(suite)
        self.assertEqual(git(src, "rev-parse", "HEAD"), pinned)
        self.assertEqual((src / "f").read_text(), "pinned")
        self.assertEqual({k: manifest[k] for k in ("suite", "repo", "ref", "commit", "kind")},
                         {"suite": "p", "repo": up.as_uri(), "ref": "v1", "commit": pinned, "kind": "source"})
        self.assertNotIn("tests", manifest)

    def test_listed_submodules_are_fetched_at_the_commit_the_pin_records_and_others_are_not(self):
        sub, other = new_repo(self.dir / "sub"), new_repo(self.dir / "other")
        sub_pinned = commit(sub, "s", "sub pinned")
        commit(other, "o", "other")
        up = new_repo(self.dir / "up")
        git(up, "submodule", "add", "-q", sub.as_uri(), "sub")
        git(up, "submodule", "add", "-q", other.as_uri(), "other")
        git(up, "commit", "-q", "-m", "submodules")
        pinned = git(up, "rev-parse", "HEAD")
        commit(sub, "s", "sub tip")
        suite = {"name": "p", "kind": "source", "repo": up.as_uri(), "commit": pinned, "submodules": ["sub"]}
        manifest, src = self.fetch(suite)
        self.assertEqual(git(src / "sub", "rev-parse", "HEAD"), sub_pinned)
        self.assertEqual((src / "sub" / "s").read_text(), "sub pinned")
        self.assertEqual(list((src / "other").iterdir()), [])
        self.assertEqual(manifest["submodules"], ["sub"])

    def test_an_unknown_kind_is_an_error(self):
        with self.assertRaisesRegex(ValueError, "unknown kind 'binary'"):
            build.recipe_of({"name": "p", "kind": "binary", "repo": "r", "commit": "c"})


if __name__ == "__main__":
    unittest.main()
