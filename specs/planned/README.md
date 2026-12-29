# planned

Every design not built: the milestone files, the designs a milestone builds on, and the feature design notes. A
design is in planning until a feature builds it; the start of building is its sign-off. A milestone's directory holds
its file (`README.md`), its designs, its design notes, and its spikes; a design that spans milestones is a file in
this directory. Decisions live in the doc they govern ([process](../process/README.md#decisions)).

The files of finished milestones, the spike reports, the [fact base](../facts/README.md), and
[FAILED_APPROACHES.md](../../FAILED_APPROACHES.md) cite decisions as R1 to R84. R74 to R82 are in
`specs/planned/handler-tier/decisions.md` at commit `983c36404`; the others are in `specs/decisions.md` at commit `e827e9bc2`
(`git show e827e9bc2:specs/decisions.md`).

## Files
- [targets.md](targets.md): what "correct" means, and the targets
- [benchmarks.md](benchmarks.md): the benchmark list the spikes measure against
- [ci/](ci/README.md): the full gate in GitHub Actions, a scoped gate locally, and tool modules, done
- [mutants/](mutants/README.md): the mutation run on cargo-gamma, done
- [memory-access/](memory-access/README.md): one access path for load, store, and fetch, done
- [exceptions/](exceptions/README.md): core exceptions for any architecture, done
- [floating-point/](floating-point/README.md): the FP extension of the Cortex-M33: its instructions, its context across
  exceptions, and native paths, in planning
- [external-connections.md](external-connections.md): the external connections, pins, lines between chips, decoders,
  and analog signals, beside the internal ones the connections milestone built
- [interrupts.md](interrupts.md): the parts of the NVIC, the SCB, and SysTick that the interrupts milestone left, and
  what it deferred

The finished milestones merged into `main` before these are at commit `983c36404`
(`git show 983c36404:specs/planned/<milestone>/README.md`): handler-tier, the direct x86-64 translator; fast-tests;
vector-pipeline; hw-oracle; vectors-and-speed, with `bench-tools.md`, the design of `./x bench` and
`./x bench-reference`; cortex-m-core; process-tooling; lean, the lean process (`proposal.md`); lean-code;
lean-compiler; and bench-prediction. The connections milestone, signals between models and their timed events, is at
commit `7363a2d4d` (`git show 7363a2d4d:specs/planned/connections/README.md`). The interrupts milestone, the NVIC,
the SCB, and SysTick, is at commit `f1260dc14` (`git show f1260dc14:specs/planned/interrupts/README.md`), with the
script that renames the architecture's crate at a rebase (`specs/planned/interrupts/rename-arch.py`).
