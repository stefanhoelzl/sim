"""Today's twelve gate statements, wrapped unchanged as checks of the registry (gate.checks), one each, under their names.
Each runs whole at every tier, whatever the change: the checks of the tiers replace them module by module
(specs/planned/process-tooling/gate-tiers.md, "Tasks")."""
import gate

# (statement, name, stage): a stage takes its log file and the changed paths and returns (ok, detail).
STAGES = [(1, "build", gate.build), (2, "tests", gate.tests), (3, "firmware", gate.firmware),
          (4, "coverage", gate.coverage), (5, "speed", gate.speed), (6, "generated", gate.generated),
          (7, "lints", gate.lints), (8, "layers", gate.layers), (9, "docs", gate.doc_examples),
          (10, "licenses", gate.licenses), (11, "unused-deps", gate.unused_deps), (12, "style", gate.style)]


class Wrapped:
    """One of today's statements as a check: it covers every change at every tier."""

    def __init__(self, statement, name, stage):
        self.statement, self.name, self.stage = statement, name, stage

    def covers(self, _tier, change):
        return lambda log: self.stage(log, list(change.paths))


CHECKS = [Wrapped(*stage) for stage in STAGES]
