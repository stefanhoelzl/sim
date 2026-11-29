# planned

Every design not built: the milestone files, the designs a milestone builds on, and the feature design notes. A
design is in planning until a feature builds it; the start of building is its sign-off (R84). A milestone's
directory holds its file (`README.md`), its designs, its design notes, its decisions, and its spikes; a design that
spans milestones is a file in this directory.

## Files
- [targets.md](targets.md): what "correct" means, and the targets
- [benchmarks.md](benchmarks.md): the benchmark list the spikes measure against
- [memory-access/](memory-access/README.md): one access path for load, store, and fetch, in planning
- [handler-tier/](handler-tier/README.md): the direct x86-64 translator, the milestone in progress
- [cortex-m-core/](cortex-m-core/README.md): a Cortex-M core running the compute benchmarks at 160 MHz, done
- [process-tooling/](process-tooling/): the feature plans and measurements of the process and tooling milestone
- [lean/](lean/proposal.md): the lean process and tooling that replaced it (R65)
