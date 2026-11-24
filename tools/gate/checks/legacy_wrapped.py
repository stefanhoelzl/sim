"""Today's gate statements that no check of the tiers replaces yet, wrapped as checks of the registry (gate.checks),
one each, under their names. Each runs whole at every tier, whatever the change: the checks of the tiers replace them
module by module (specs/planned/process-tooling/gate-tiers.md, "Tasks"). The rebuilt tree has no legacy crate, so the
parts that ran the legacy-only tools moved to legacy/tools/gate/gate_legacy.py with them: statement 3 drops the Embench
and L4 runs; statement 6, whose three generators all moved, passes with the reason NO_GENERATORS until the generators
of the workspace data replace it. The Rust checks (statements 1, 2, 4, 7, 8, 9, 10, and 11) are those of
checks/rust.py, and the docs and tool checks those of checks/docs.py."""
import gate

NO_GENERATORS = "no generator to compare: ./x regs, the test firmware generator, and ./x docs-gen moved to legacy/tools/"


def generated(_log, _change):
    """Statement 6 without a generator: nothing can drift; the detail says why."""
    return True, NO_GENERATORS


# (statement, name, stage): a stage takes its log file and the run's Change and returns (ok, detail).
STAGES = [(3, "firmware", gate.firmware), (5, "speed", gate.speed), (6, "generated", generated)]


class Wrapped:
    """One of today's statements as a check: it covers every change at every tier."""

    def __init__(self, statement, name, stage):
        self.statement, self.name, self.stage = statement, name, stage

    def covers(self, _tier, change):
        return lambda log: self.stage(log, change)


CHECKS = [Wrapped(*stage) for stage in STAGES]
