# Feature 4: vectors for the last three instructions

Status: agreed by the human (2026-11-30); the design read's ten findings folded in, its four questions decided by
the human. Milestone: [vectors-and-speed](README.md). Backlog: `A-vectors-hints`.

## Goal
Feature 3's generator gave every described instruction vectors but BKPT, WFI, and WFE, which `WITHOUT_VECTORS`
(crates/sim-isa-armv8m/tests/isa/main.rs:779-795) exempts until this feature. Done when BKPT and WFE have vectors that
pass on the translator, `./x vectors check` passes, WFI alone stays exempt with the human's reason, and `./x gate`
passes.

## BKPT: `bkpt` by a rule
- **The outcome:** with halting debug and DebugMonitor off, BKPT escalates to a HardFault with HFSR.DEBUGEVT
  [DDI0553 §B13.4.1 RDVCR p.322; §E2.1.195; the table "HardFault on BKPT escalation"]. Format 3 records an exception
  as raised before escalation and names DEBUGEVT `bkpt` (tests/vectors/README.md; qemu.rs:251), so the outcome is
  `{"exception":"bkpt"}`: Unicorn's answer. QEMU raises a FORCED HardFault (hfsr 0x40000000,
  tests/vectors/disagreements/bkpt-s1-T1-1.json), the deviation.
- **One mechanism:** a rule of the generator's rules table gets an outcome field (rules.rs:183-205), which BKPT's
  rule sets to `bkpt`. The generator stores that outcome, records QEMU's as the disagreement, and queues the case for
  capture once per case, not twice. The vector file names the rule that set an outcome. The runner's `OVERRIDES`
  (main.rs:608-660) stay: they correct single stored vectors from a hardware question, not a class by a DDI0553 rule;
  the undefined class's check (cases.rs:353, generate.rs `accept`) uses the new field if it is the same concept, the
  author says which in the report.
- **`check`** (cli.rs:287-311): for a vector whose outcome a rule set, it compares the oracle that agrees and expects
  the recorded disagreement from the other. The README's "every stored outcome was produced identically by both
  oracles" and `VectorFile.oracles`' doc state the exception (the human, 2026-11-30).
- **The runner:** a translator run that ends with `RunEnd::Breakpoint` reports `bkpt` (halting debug off, §B13.4.1
  RDVCR); today `exception()` (main.rs:469-481) reports completion.
- **The files:** bkpt.json (0 vectors) and hw-capture-queue/bkpt-seed1.jsonl are regenerated in place, not added
  beside (principle 7); the old disagreement records bkpt-s1-T1-1 and -2 are replaced by the new ones.

## WFE: a SEV in every prelude
- WFE with the event register set clears it and completes [DDI0553 §B2.1 p.63-64], as the translator does
  (descriptions/system.rs:568-583). Every prelude starts with a SEV, so the event register is set in every case;
  `Prelude::of` needs no instruction class (oracle.rs:107-140). This also ends a leak: QEMU's event register today
  carries over from the previous step (an exception entry sets it, RBPBR p.63; only a reset clears it, RCXMT p.64).
- The README's fixed context, its prelude line, and the prelude's doc say "event register set". The prelude's byte
  test (oracle/tests.rs:29-48) changes: the author drafts it, the lead commits it, as the milestone did for other
  authors' tests.
- **A WFE vector can fail:** the runner starts with the event register set, as the prelude does, and counts a run
  that ends Sleeping as not completed; a WFE that ignores the event register then fails.
- **A conformance case** in conformance.rs, run on the real oracles: WFE after the prelude completes with the pc
  advanced by 2 on both. On Unicorn WFE is a YIELD and SEV a no-op (unicorn op_helper.c:311-333), so its agreement
  says nothing about the event register; the README notes that gap.

## WFI: exempt
No case completes on both oracles: Unicorn completes WFI on its own (op_helper.c:283-308), QEMU sleeps unless an
interrupt is pending, which needs an NVIC write Unicorn doesn't map; format 3 and the runner have no pending interrupt.
`WITHOUT_VECTORS` keeps WFI with that reason (the human, 2026-11-30); its unit tests are the translator's runs.

## Public API
None: the generator, its CLI, and the vector format are internal tooling.

## Tests that decide "done"
- `each_described_instruction_has_vectors` (main.rs:757) with `WITHOUT_VECTORS` holding only WFI.
- `./x vectors check` passes on both oracles, with BKPT's outcome checked as above; the ISA tests pass.
- The generator: BKPT's rule stores `bkpt` and records QEMU's disagreement once; a rule-set outcome is named in its
  file; `check` passes it and fails it where the agreeing oracle differs.
- The runner: a WFE run that sleeps fails; a breakpoint end reports `bkpt`.
- The conformance case of WFE.

## Mechanisms
- Adds: an outcome field of a rule (and `check`'s handling of it); a SEV in the prelude; the runner's event register
  and its two mappings.
- Deletes: BKPT's and WFE's entries in `WITHOUT_VECTORS`; WFE from `LEFT_OUT` (cli.rs:119-128); every "until feature
  4" in their docs and in the README's `gen` paragraph; the remaining reason names no later feature.

## Risks
- QEMU may not model the event register; the conformance case shows it first. If WFE then sleeps on QEMU, WFE stays
  exempt with that reason and the human hears it.
