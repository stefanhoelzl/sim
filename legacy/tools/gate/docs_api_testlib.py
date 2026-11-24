"""Shared helpers of test_docs_api.py (moved out of tools/gate/docs_testlib.py): temporary git repositories built from
the fixture DOCFX (testdata/docfx/), and the temporary clone of this repository that the real-data rules run on."""
import os, pathlib, re, shutil, sys, tempfile

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[2] / "tools/gate"))  # the generic part
from docs_testlib import REPO, git  # noqa: E402

DOCFX = HERE / "testdata/docfx"
# The commits of this item carry this subject prefix; the real-data rules compare the parent of the first with the
# last, so they keep testing this item's change after later items moved main on.
ITEM_SUBJECT = re.compile(r"^A-ws-docs-check step 1[ :]")
# A persistent build cache for the real-data rules (dependencies only: the clone's own crates rebuild)
REAL_CACHE = pathlib.Path(os.environ.get("CARGO_TARGET_DIR") or REPO / "target") / "gate-tests/docs"


def commit_all(repo, message="change"):
    git(repo, "add", "-A")
    git(repo, "commit", "-q", "--allow-empty", "-m", message)
    return git(repo, "rev-parse", "HEAD").strip()


def make_repo(tmp):
    """A git repository (branch main) with DOCFX; its first commit is tagged `start`."""
    repo = pathlib.Path(tmp) / "repo"
    shutil.copytree(DOCFX, repo)
    git(repo, "init", "-q", "-b", "main")
    commit_all(repo, "start")
    git(repo, "tag", "start")
    return repo


def edit(path, old, new):
    text = path.read_text()
    assert old in text, (path, old)
    path.write_text(text.replace(old, new, 1))


def env_with_target(target):
    return {**os.environ, "CARGO_TARGET_DIR": str(target)}


def item_commits(repo):
    """(parent of the first, last) commit of this item in REPO's HEAD history."""
    shas = git(repo, "log", "--reverse", "--format=%H %s", "HEAD").splitlines()
    mine = [line.split(" ", 1)[0] for line in shas if ITEM_SUBJECT.match(line.split(" ", 1)[1])]
    assert mine, f"no commit with the subject prefix {ITEM_SUBJECT.pattern!r}"
    return git(repo, "rev-parse", f"{mine[0]}^").strip(), mine[-1]


def real_clone(tmp, commit=None):
    """A temporary clone of this repository at COMMIT (default: the last commit of this item)."""
    clone = pathlib.Path(tmp) / "clone"
    git(tmp, "clone", "-q", "--shared", "--no-checkout", str(REPO), str(clone))
    git(clone, "checkout", "-q", "--detach", commit or item_commits(clone)[1])
    return clone


def tempdir(case):
    """A temporary directory removed after the test CASE."""
    tmp = tempfile.TemporaryDirectory()
    case.addCleanup(tmp.cleanup)
    return pathlib.Path(tmp.name)
