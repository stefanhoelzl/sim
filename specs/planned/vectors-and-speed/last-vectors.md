# Feature 4: vectors for the last three instructions

Status: draft, for the human. Milestone: [vectors-and-speed](README.md). Backlog: `A-vectors-hints`.

## Goal
Feature 3's generator gave every described instruction vectors but three, which `WITHOUT_VECTORS`
(crates/sim-isa-armv8m/tests/isa/main.rs:782-795) exempts until this feature:
- **BKPT**: the oracles disagree on every case: QEMU a forced HardFault, Unicorn a breakpoint, so the generator
  stores none.
- **WFI** and **WFE**: QEMU's single step doesn't return, since the PE sleeps until an interrupt or an event that
  never comes (crates/sim-vectors/src/cli.rs:123-128).

Done when each of the three has vectors that pass on the translator and on both oracles, or stays in
`WITHOUT_VECTORS` with a reason the human agrees (the milestone's Goal: an exemption stays only where neither oracle
can observe the effect), and `./x gate` passes.

## The cases that end
- **WFE with the event register set** clears it and runs on, without sleeping [DDI0553 §B2.1 p.63-64]; the
  translator writes exactly that (descriptions/system.rs:568-583). The prelude sets the event register by a SEV before
  the case, so QEMU's step returns. The event register isn't in format 3; the case shows that the PE runs on, the pc
  and ITSTATE advanced. WFE with the event register clear sleeps; it stays a unit test.
- **WFI with an interrupt pending** completes even with PRIMASK 1, without taking it: an exception that would
  preempt as if PRIMASK were 0 is a WFI wakeup event [DDI0553 §B2.1.2, RHRMJ]. The prelude would make an interrupt
  pending in the NVIC, which Unicorn doesn't model; if Unicorn can't make WFI complete, WFI stays exempt with that
  reason, its unit tests in translate/runs.
- **BKPT**: no case that ends the same on both oracles exists, since they model debug differently. The human
  decides below.

The author first tries each of WFE and WFI on both oracles by hand (`./x vectors` with one case), and reports what
each oracle does before writing the generator's change.

## For the human
1. **BKPT:** (a) store QEMU's outcome, a HardFault, which DDI0553 gives with halting debug and DebugMonitor off
   [DDI0553 §B13.4.1] and which the core model takes (sim-model-cortex-m/src/lib.rs:258-259), as a rule of the
   generator naming BKPT, Unicorn's breakpoint recorded as a disagreement and queued for capture; or (b) keep BKPT
   exempt, with its reason and the core model's unit tests of BKPT. The lead recommends (a): it is one rule with a
   citation, and the vectors then check that BKPT ends the block where the core model resolves it.
2. **WFI and WFE** stay exempt, each with its reason, where the try shows an oracle can't make them run on.

## Public API
None. The generator's CLI (`gen all` includes WFE, and WFI if it runs on) and the vector files change; both are
internal tooling.

## Tests that decide "done"
- `each_described_instruction_has_vectors` (tests/isa/main.rs:757) with `WITHOUT_VECTORS` holding only what the
  human agrees; `./x vectors check` passes on both oracles; the ISA tests pass on the translator.
- A unit test of the generator's prelude with SEV, and of the BKPT rule if (a).

## Mechanisms
- Adds: a SEV in the prelude for WFE's cases; for (a), one outcome rule in the generator's rules table.
- Deletes: the WFE and WFI exclusions of `gen all` (cli.rs:123-128) where they get vectors, their entries in
  `WITHOUT_VECTORS`.

## Risks
- QEMU may treat WFE as a NOP or as a sleep regardless of the event register; the try shows it first.
