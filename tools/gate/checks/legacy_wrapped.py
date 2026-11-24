"""Today's gate statements, wrapped as checks of the registry (gate.checks), one each, under their names. Each runs
whole at every tier, whatever the change: the checks of the tiers replace them module by module
(specs/planned/process-tooling/gate-tiers.md, "Tasks"). The rebuilt tree has no legacy crate, so the parts that ran
the legacy-only tools moved to legacy/tools/gate/gate_legacy.py with them: statement 3 drops the Embench and L4 runs,
statement 7 the hidden-seams check and the model trait's ban, and statement 9 the model API's doc build and the legacy
docs checks (symbols, `Crates:` lines, examples); statement 6, whose three generators all moved, passes with the
reason NO_GENERATORS until the generators of the workspace data replace it. The docs checks of statement 9 (links,
README indexes, diagrams), Vale (statement 12, which leaves this module), and the tool tests of statement 2 are the
checks of checks/docs.py, so statement 2 here runs the property and compile tests, and statement 9 the doctests."""
import gate

NO_GENERATORS = "no generator to compare: ./x regs, the test firmware generator, and ./x docs-gen moved to legacy/tools/"


def generated(_log, _paths):
    """Statement 6 without a generator: nothing can drift; the detail says why."""
    return True, NO_GENERATORS


# (statement, name, stage): a stage takes its log file and the changed paths and returns (ok, detail).
STAGES = [(1, "build", gate.build), (2, "tests", gate.tests), (3, "firmware", gate.firmware),
          (4, "coverage", gate.coverage), (5, "speed", gate.speed), (6, "generated", generated),
          (7, "lints", gate.lints), (8, "layers", gate.layers), (9, "doctests", gate.doctests),
          (10, "licenses", gate.licenses), (11, "unused-deps", gate.unused_deps)]


class Wrapped:
    """One of today's statements as a check: it covers every change at every tier."""

    def __init__(self, statement, name, stage):
        self.statement, self.name, self.stage = statement, name, stage

    def covers(self, _tier, change):
        return lambda log: self.stage(log, list(change.paths))


CHECKS = [Wrapped(*stage) for stage in STAGES]
