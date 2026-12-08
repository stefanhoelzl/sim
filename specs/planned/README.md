# planned

Every design not built: the milestone files, the designs a milestone builds on, and the feature design notes. A
design is in planning until a feature builds it; the start of building is its sign-off. A milestone's directory holds
its file (`README.md`), its designs, its design notes, and its spikes; a design that spans milestones is a file in
this directory. Decisions live in the doc they govern ([process](../process/README.md#decisions)).

The files of finished milestones, the spike reports, the [fact base](../facts/README.md), and
[FAILED_APPROACHES.md](../../FAILED_APPROACHES.md) cite decisions as R1 to R84. R74 to R82 are in
[handler-tier/decisions.md](handler-tier/decisions.md); the others are in `specs/decisions.md` at commit `e827e9bc2`
(`git show e827e9bc2:specs/decisions.md`).

## Files
- [targets.md](targets.md): what "correct" means, and the targets
- [benchmarks.md](benchmarks.md): the benchmark list the spikes measure against
- [ci/](ci/README.md): the full gate in GitHub Actions, a scoped gate locally, and tool modules, in planning
- [mutants/](mutants/README.md): the mutation run on cargo-gamma, done
- [memory-access/](memory-access/README.md): one access path for load, store, and fetch, in planning
- [handler-tier/](handler-tier/README.md): the direct x86-64 translator, done
- [fast-tests/](fast-tests/README.md): unit tests under 100 ms and deterministic tests in the gate, done
- [vector-pipeline/](vector-pipeline/README.md): the ISA vectors' inputs and results apart, one oracle call per class, done
- [hw-oracle/](hw-oracle/README.md): the ISA vectors' expected outcomes from an STM32U575, done
- [vectors-and-speed/](vectors-and-speed/README.md): our own ISA vectors and the translator's overhead, done
- [cortex-m-core/](cortex-m-core/README.md): a Cortex-M core running the compute benchmarks at 160 MHz, done
- [process-tooling/](process-tooling/): the feature plans and measurements of the process and tooling milestone
- [exceptions/](exceptions/README.md): core exceptions for any architecture, in planning
- [lean-code/](lean-code/README.md): leaner generated code, from the profile against QEMU, done
- [lean/](lean/proposal.md): the lean process and tooling that replaced it
- [lean-compiler/](lean-compiler/README.md): fewer host instructions to compile a block, done
- [bench-prediction/](bench-prediction/README.md): sim's wall time predicted from the estimate, done; the human replaced it
