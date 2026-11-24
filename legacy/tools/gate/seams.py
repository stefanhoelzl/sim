"""Part of gate statement 7: the hidden seams of a model's actions have only the users listed here.

Three hidden forms stay until the transfer masters replace them (peripheral-model.md "Actions and what they take",
timelines.md "Values in handlers and the expiry"), except the core's read of its resume point, which stays:
- `fx.instant()`, a read of the instant that names no timeline;
- `now().instant()`, the same read through a `Now` (`req.now().instant()`, `Now::default().instant()`);
- a `bus: &mut dyn Bus` parameter of an `#[on]` method, a reaction or a trigger's action that masters the bus, on
  one of the master ports the model declares (`bus.on(port)`).

SEAMS lists, for each, the files that may use it. A use in any other `.rs` file under SOURCE_DIRS (outside target/)
fails, and so does a listed file without a use, so the list stays the set of users. Comments and literals don't count:
the scan reads the code with both blanked (`invariants.rust_split`).

Limits: a pragmatic scanner, no parser. `fx.instant(` is found by its text, so a call through another name than `fx`
passes; `Now::instant` is found only where a `now()` call or `Now::default()` is its receiver, so a `Now` bound to a
name first passes; an `#[on]` method is the first `fn` after the attribute, and its parameters are the brackets after
its name.
"""
import pathlib, re, sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[3] / "tools/gate"))  # invariants.py of the repository
import invariants  # noqa: E402
import invariants_legacy  # noqa: E402 (finding_key)

SOURCE_DIRS = ["crates", "hardware/fw"]  # the directories of product code of the legacy tree
INSTANT = re.compile(r"\bfx\s*\.\s*instant\s*\(")
NOW_INSTANT = re.compile(r"(?:\bnow|\bNow\s*::\s*default)\s*\(\s*\)\s*\.\s*instant\s*\(")
ON_ATTR = re.compile(r"#\s*\[\s*on\s*\(")
FN = re.compile(r"\bfn\s+\w+")
BUS_PARAM = re.compile(r"\bbus\s*:\s*&\s*(?:'\w+\s+)?mut\s+dyn\s+(?:(?:::)?\w+\s*::\s*)*Bus\b")

# The seams and the files that may use them, each with the reason in the design.
SEAMS = {
    "`fx.instant()`": [
        # The core's resume point (set by `on_event`, core-machine.md "The core boundary"): it stays, the one user
        # once the transfer masters replace the others.
        "crates/sim-cortex-m/src/dcb.rs",
        # GPDMA's beat engine (until the transfer masters).
        "crates/sim-periph-stm32/src/gpdma.rs",
        "crates/sim-periph-stm32/src/gpdma/control.rs",
        # The unit test of the read itself.
        "crates/sim-periph/src/model/effects_tests.rs",
        # Test models that master the bus or log the instant of an action.
        "crates/sim-machine/src/boundary_tests.rs",
        "crates/sim-machine/tests/accesses/main.rs",
        "crates/sim-machine/tests/harness/main.rs",
        "crates/sim-machine/tests/machine/bulk_copy.rs",
        "crates/sim-machine/tests/machine/counts.rs",
        "crates/sim-machine/tests/machine/models.rs",
        "crates/sim-machine/tests/machine/order.rs",
        "crates/sim-machine/tests/machine/policies.rs",
        "crates/sim-machine/tests/periph/countdown.rs",
        "crates/sim-machine/tests/periph/hooks.rs",
    ],
    "`now().instant()`": [
        # GPDMA's catch-up, the instant its beat engine computes with (until the transfer masters).
        "crates/sim-periph-stm32/src/gpdma.rs",
        # `fx.instant()` itself, which reads through it.
        "crates/sim-periph/src/model/effects.rs",
        # Test models that log the instant of a catch-up or a view, or compare it with their own due instant.
        "crates/sim-machine/tests/accesses/main.rs",
        "crates/sim-machine/tests/machine/lazy_views.rs",
        "crates/sim-machine/tests/machine/models.rs",
        # Test models of held accesses: they log the instant of an access or start a busy time there, outside a
        # stalling attempt, or read it in a timed attempt on purpose, as a read no table holds that a hold must not
        # list (`held_wake_tests.rs` `LAT`).
        "crates/sim-machine/src/held_tests.rs",
        "crates/sim-machine/src/held_wake_tests.rs",
        # A test middleware that reads the instant in its route, as a read that lists no reader, so the place of its
        # walk goes at once (`core_places_tests.rs` `Clocked`).
        "crates/sim-machine/src/core_places_tests.rs",
    ],
    "a `bus` parameter of an `#[on]` method": [
        # GPDMA's beat engine (until the transfer masters).
        "crates/sim-periph-stm32/src/gpdma.rs",
        # Test models that master the bus.
        "crates/sim-machine/src/boundary_tests.rs",
        "crates/sim-machine/src/held_tests.rs",
        "crates/sim-machine/src/interconnect/tests.rs",
        "crates/sim-machine/tests/accesses/main.rs",
        "crates/sim-machine/tests/harness/main.rs",
        "crates/sim-machine/tests/machine/bulk_copy.rs",
        "crates/sim-machine/tests/machine/counts.rs",
        "crates/sim-machine/tests/machine/models.rs",
        "crates/sim-machine/tests/machine/order.rs",
        "crates/sim-machine/tests/machine/policies.rs",
        "crates/sim-machine/tests/periph/countdown.rs",
        "crates/sim-machine/tests/periph/hooks.rs",
        "crates/sim-periph/tests/model.rs",
    ],
}


def instant_lines(code):
    """The lines of the `fx.instant(` calls in CODE (comments and literals blanked)."""
    return [invariants.line_of(code, m.start()) for m in INSTANT.finditer(code)]


def now_instant_lines(code):
    """The lines of the `now().instant(` and `Now::default().instant(` calls in CODE (comments and literals blanked)."""
    return [invariants.line_of(code, m.start()) for m in NOW_INSTANT.finditer(code)]


def bus_lines(code):
    """The lines of the `fn` of each `#[on]` method in CODE (comments and literals blanked) that takes a `bus`
    parameter of type `&mut dyn Bus`."""
    lines = []
    for attr in ON_ATTR.finditer(code):
        after = invariants.matching(code, code.index("[", attr.start()))
        fn = FN.search(code, after)
        if fn is None:
            continue
        open_at = code.find("(", fn.end())
        if open_at < 0:
            continue
        if BUS_PARAM.search(code, open_at, invariants.matching(code, open_at)):
            lines.append(invariants.line_of(code, fn.start()))
    return lines


FINDERS = dict(zip(SEAMS, (instant_lines, now_instant_lines, bus_lines)))


def findings(texts, seams=None):
    """Findings `<path>:<line>: <finding>` of TEXTS ({path: Rust source}) against SEAMS ({seam: allowed paths}, the
    module's list by default): a use outside its seam's list, and a listed path without a use."""
    seams = SEAMS if seams is None else seams
    codes = {path: invariants.rust_split(text)[0] for path, text in texts.items()}
    out = []
    for seam, allowed in seams.items():
        users = {path: FINDERS[seam](code) for path, code in codes.items()}
        out += [f"{path}:{line}: {seam} outside the users tools/gate/seams.py lists"
                for path, lines in users.items() if path not in allowed for line in lines]
        out += [f"{path}:1: listed in tools/gate/seams.py as a user of {seam}, but has none"
                for path in allowed if not users.get(path)]
    return sorted(out, key=invariants_legacy.finding_key)


def inputs(root):
    """{path: text} of the `.rs` files under SOURCE_DIRS of the tree at ROOT (pathlib), outside target/."""
    return {p.relative_to(root).as_posix(): p.read_text(errors="replace")
            for d in SOURCE_DIRS for p in sorted((root / d).rglob("*.rs"))
            if "target" not in p.relative_to(root).parts and p.is_file()}


def check(root):
    """(ok, one line, log text) of the seams check on the tree at ROOT."""
    found = findings(inputs(pathlib.Path(root)))
    if not found:
        return True, "hidden seams: only the listed users", "hidden seams: only the listed users"
    return False, f"{len(found)} hidden-seam findings: {found[0]}", "\n".join(found)
