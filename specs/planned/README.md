# planned

Every design not built: the milestone files, the designs a milestone builds on, and the feature design notes. A design
is in planning until a feature builds it; the start of building is its sign-off. A target alone isn't a design: it
stands here only with a plan to reach it, or once it's met. A milestone's directory holds its file (`README.md`), its
designs, its design notes, and its spikes; a design that spans milestones is a file in this directory. Decisions live
in the doc they govern ([process](../process/README.md#decisions)).

The files of finished milestones, the spike reports, the [fact base](../facts/README.md), and
[FAILED_APPROACHES.md](../../FAILED_APPROACHES.md) cite decisions as R1 to R84, of which the logs hold R1 to R82. R74
to R82 are in `specs/planned/handler-tier/decisions.md` at commit `983c36404`; the others are in `specs/decisions.md`
at commit `e827e9bc2` (`git show e827e9bc2:specs/decisions.md`).

## Files
- [targets.md](targets.md): what "correct" means, and the targets
- [benchmarks.md](benchmarks.md): the benchmark list the spikes measure against
- [interceptors.md](interceptors.md): what an MPU, a cache, a security filter, and wait states need of the models on an
  access's way, beside what the dma milestone built
- [bench-board.md](bench-board.md): the bench board's peripherals not built and the bench firmware's images, beside
  those of the [architecture](../architecture/bench-peripherals.md)
- [interrupts.md](interrupts.md): the parts of the NVIC, the SCB, and SysTick that the interrupts milestone left, and
  what it deferred

The finished milestones merged into `main` before these are at commit `983c36404` (`git show
983c36404:specs/planned/<milestone>/README.md`): handler-tier, the direct x86-64 translator; fast-tests;
vector-pipeline; hw-oracle; vectors-and-speed, with `bench-tools.md`, the design of `./x bench` and `./x
bench-reference`; cortex-m-core; process-tooling (no `README.md`; `gate-map.md` and others); lean, the lean process
(`proposal.md`, no `README.md`); lean-code; lean-compiler; and bench-prediction. The connections milestone, signals
between models and their timed events, is at commit `caefe55d3` (`git show
caefe55d3:specs/planned/connections/README.md`). Four milestones are at commit `53b89502d` (`git show
53b89502d:specs/planned/<milestone>/README.md`): memory-access, one access path for load, store, and fetch;
exceptions, core exceptions for any architecture; ci, the gate in GitHub Actions and tool modules; and mutants, the
mutation run on cargo-gamma. The interrupts milestone, the NVIC, the SCB, and SysTick, is at commit `f1260dc14` (`git
show f1260dc14:specs/planned/interrupts/README.md`), with the script that renames the architecture's crate at a rebase
(`specs/planned/interrupts/rename-arch.py`). The floating-point milestone, the FPU of the Cortex-M33, is at commit
`c819a1fab` (`git show c819a1fab:specs/planned/floating-point/README.md`). The dma milestone, masters beside the core
with lazy transfers through interceptors, and the bench DMA with `dmabench`, is at commit `70e57ea9b` (`git show
70e57ea9b:specs/planned/dma/README.md`), with its study of open firmware's DMA (`dma-report.md`) and its spikes. The
external-connections milestone, one type for every digital signal and one MCU with external models on a board, joined
by pads and nets, is at commit `6fec02ba8` (`git show 6fec02ba8:specs/planned/external-connections/README.md`).
