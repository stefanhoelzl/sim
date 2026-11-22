# Docs

User documentation for the simulator. The page set is small: the reference for writing a peripheral model and for
the external interfaces that model authors implement. Getting-started pages, guides, and concept pages aren't
written yet. Design is in [../specs/](../specs/README.md), and the requirement specs and hardware reference notes
are next to their crate in `crates/*/spec/`.

## Files
- [benchmarks.md](benchmarks.md): speed against QEMU, Renode and Unicorn at 160 MHz, scenarios, fidelity, how to reproduce
- [reference/](reference/README.md): reference pages, one subject per page
- [../specs/README.md](../specs/README.md): the design, the process, and the glossary
- [../specs/architecture/README.md](../specs/architecture/README.md): the architecture as built
- [../specs/process/README.md](../specs/process/README.md): how the agents work: one workspace per topic, jobs, the
  gate, and the backlog
- [../crates/sim-periph-stm32/spec/README.md](../crates/sim-periph-stm32/spec/README.md): peripheral
  requirement specs and test plans
- [../crates/sim-cortex-m/spec/README.md](../crates/sim-cortex-m/spec/README.md): the Cortex-M33 reference notes
- [../crates/sim-board-stm32u585/spec/README.md](../crates/sim-board-stm32u585/spec/README.md): the STM32U585
  board reference notes
- [../sources/manifest.toml](../sources/manifest.toml): source documents (provenance; no PDFs in the
  repository)
