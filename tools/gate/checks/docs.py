"""The docs and tool checks of the gate (specs/planned/process-tooling/gate-tiers.md, "The checks by tier": doc links,
Vale, tool tests, oracle tests unchanged): `links`, `readme`, and `diagrams` over the whole worktree at every tier,
since a changed heading breaks links in files the change doesn't touch; `vale` over the switched-on docs the change
touches (all of them when Vale's settings changed, and at the milestone tier); `tool-tests`, the discovery
`./x test-tools` uses, when a tool input changed (always at the feature and milestone tiers); and `oracle-tests`,
the oracle check of tools/gate/oracle.py on the run's plans."""
import importlib.machinery, importlib.util, pathlib

import change
import docs
import oracle

REPOSITORY = pathlib.Path(__file__).resolve().parents[3]  # the repository this module lies in
ROOT = REPOSITORY  # the repository checked; covers and run read it when they're called
X_SCRIPT = REPOSITORY / "x"  # the task runner whose tool test discovery runs
# The tool inputs: a change to one of these files, or to a path under one of these directories, runs the tool tests
# at the task tier, since the tool tests read them.
TOOL_FILES = frozenset({"x", "corpus/build.py", "bench/build.py", docs.VALE_INI, "clippy.toml", "deny.toml"})
TOOL_DIRS = ("tools/", ".config/", "styles/")
VALE_SETTINGS = (docs.VALE_INI, "styles/")  # a change to either makes every switched-on docs file Vale's


class Check:
    """One check of the registry: its name, its gate statement, and `covers(tier, change)`."""

    def __init__(self, name, statement, covers):
        self.name, self.statement, self.covers = name, statement, covers


def shown(log):
    """LOG as a detail names it: relative to ROOT when it lies below it."""
    log = pathlib.Path(log)
    return str(log.relative_to(ROOT)) if log.is_relative_to(ROOT) else str(log)


def logged(log, result):
    """(ok, detail) of a check's (ok, detail, log text); the text goes to the file LOG."""
    ok, detail, text = result
    with open(log, "a") as f:
        f.write(text + "\n")
    return ok, detail


def worktree_check(kind):
    """The `covers` of the docs check KIND of docs.KINDS: it runs at every tier over the whole worktree."""
    def covers(_tier, _change):
        return lambda log: logged(log, docs.docs_check(str(ROOT), {kind}, shown(log)))
    return covers


def vale_covers(tier, the_change):
    """Vale over the switched-on docs files the change touches; over all of them at the milestone tier or when the
    change holds Vale's settings, where a run that checks no file fails (docs.vale_check)."""
    files = docs.vale_files(str(ROOT))
    if tier != "milestone" and not any(p == s or p.startswith(s) for p in the_change.paths for s in VALE_SETTINGS):
        touched = set(the_change.docs)
        files = [p for p in files if p in touched]
        if not files:
            return change.Skip("no switched-on docs file changed")
    return lambda log: logged(log, docs.vale_check(str(ROOT), files, *docs.vale_installation()))


def is_tool_input(path):
    return path in TOOL_FILES or path.startswith(TOOL_DIRS)


def tool_tests_covers(tier, the_change):
    """At the task tier only when the change holds a tool input; always at the other tiers."""
    if tier == "task" and not any(map(is_tool_input, the_change.paths)):
        return change.Skip("no tool input changed")
    return run_tool_tests


def load_x():
    """The task runner X_SCRIPT as a module."""
    loader = importlib.machinery.SourceFileLoader("x_script", str(X_SCRIPT))
    spec = importlib.util.spec_from_loader("x_script", loader)
    module = importlib.util.module_from_spec(spec)
    loader.exec_module(module)
    return module


def run_tool_tests(log):
    """Every test directory of `./x test-tools`'s discovery, each to its end, their output to LOG."""
    x = load_x()
    argvs = x.tool_test_argvs(ROOT, ())
    with open(log, "a") as f:
        failed = x.run_tool_tests(argvs, ROOT, f)
    if failed:
        return False, f"tool tests failed in {', '.join(shown(d) for d in failed)} (log: {shown(log)})"
    return True, f"{len(argvs)} test directories"


def oracle_covers(tier, the_change):
    """The oracle check at every tier."""
    return lambda log: run_oracle(log, tier, the_change)


def run_oracle(log, tier, the_change):
    """The oracle check of the run's plans (at the milestone tier its milestone files); no file fails."""
    if not the_change.plans:
        failures = ["no milestone file" if tier == "milestone" else "no --plan"]
    else:
        failures = oracle.check(ROOT, the_change.plans, the_change.base, tier)
    with open(log, "a") as f:
        f.write("\n".join(failures) + "\n" if failures else "the oracle tests are unchanged\n")
    if not failures:
        return True, f"{len(the_change.plans)} file{'s' if len(the_change.plans) != 1 else ''}"
    return False, failures[0] if len(failures) == 1 else f"{len(failures)} failures: {failures[0]}"


CHECKS = [Check("links", 9, worktree_check("links")), Check("readme", 9, worktree_check("readme")),
          Check("diagrams", 9, worktree_check("diagrams")), Check("vale", 12, vale_covers),
          Check("tool-tests", 2, tool_tests_covers), Check("oracle-tests", 2, oracle_covers)]
