"""Shared helpers of the docs tests (test_docs.py, test_vale.py): the repository and its git runner."""
import pathlib, subprocess

HERE = pathlib.Path(__file__).resolve().parent
REPO = HERE.parents[1]


def git(cwd, *args):
    return subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@x", "-c", "commit.gpgsign=false", *args],
                          cwd=cwd, check=True, capture_output=True, text=True).stdout
