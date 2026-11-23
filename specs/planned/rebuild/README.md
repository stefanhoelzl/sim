# Rebuild: principles and evidence

Status: the rebuild's direction is agreed as five principles (principles.md, R44). Everything else here is evidence:
the fact base, the targets and workloads, the spike reports, and the drafts that explored and measured mechanisms.
No API is a contract; each feature designs the part of the framework it first needs.

## Reading order
1. [principles.md](principles.md): the design, five principles, and how the work proceeds; then
   [milestone-process-tooling.md](milestone-process-tooling.md), the first milestone
2. [decisions.md](decisions.md): every decision, with its number (R1 and on) and who made it
3. [targets.md](targets.md), [benchmarks.md](benchmarks.md), [bench-board.md](bench-board.md): what firmware
   observes, the cost targets, the workloads, and the bench board
4. [spikes/](spikes/): the measurements
5. [process.md](process.md): the process
6. Evidence, explored and measured, not a contract: [model-api.md](model-api.md), [dependencies.md](dependencies.md),
   [advance.md](advance.md), [now.md](now.md), [pipeline.md](pipeline.md), [reuse.md](reuse.md); older:
   [state-time.md](state-time.md), [mmio-concept.md](mmio-concept.md), [execution.md](execution.md); the review
   checklist [guideline-check.md](guideline-check.md)

## Files
- [principles.md](principles.md): the five principles of the rebuild
- [milestone-process-tooling.md](milestone-process-tooling.md): the plan of the first milestone, process and tooling
- [decisions.md](decisions.md): decisions and the state of the work
- [targets.md](targets.md): observations O1-O9 and the cost targets
- [benchmarks.md](benchmarks.md): the benchmark list
- [bench-board.md](bench-board.md): the bench board, its bench peripherals, and the bench firmware
- [execution.md](execution.md): the execution axis (code generator, slow-path calls, units, tiers)
- [pipeline.md](pipeline.md): the execution pipeline, with MMIO in it
- [state-time.md](state-time.md): the time axis, served values, forms, per-site specialization
- [mmio-concept.md](mmio-concept.md): MMIO as a first-class part of the design, and its open holes
- [process.md](process.md): the process, re-derived
- [process-howto.md](process-howto.md): the how-to for the agent files, moved out of the process (input to feature 4)
- [dependencies.md](dependencies.md): one mechanism for "something changed, who depends on it"
- [advance.md](advance.md): how model state moves through time: triggers, deliveries, the agenda
- [model-api.md](model-api.md): the model API: models declare, timelines evaluate, the framework owns time
- [reuse.md](reuse.md): what carries over from legacy, and which crates
- [now.md](now.md): one source of truth for the current instant (budget, deadline, latency as views)
- [guideline-check.md](guideline-check.md): the design checked against the guidelines' design rules
- [facts/](facts/): the fact base (chip, firmware, host, lessons, process, agent factories)
- [spikes/](spikes/): the spike reports; their code is on the `study/rebuild-*` branches
