# Feature 4: the rest of the instructions

Status: agreed (the lead, under R77 and R78; the design read's 13 findings folded in; one author, class by class,
L17). Milestone: [handler-tier](README.md). The design is R76; features 2 and 3 ([translator.md](translator.md),
[benchmark-instructions.md](benchmark-instructions.md)) are the base.

## Goal
Every instruction today's decoder decodes is described and translated, so that the switch (feature 5) loses
nothing. Done when:
- `described_by_todays_decoder` (crates/sim-isa-armv8m/src/lib.rs:277) names every word today's decoder decodes
  to an instruction other than `Undefined` and `UndefinedInIt`, checked by a test over every 16-bit halfword and a
  sample of 32-bit words (hints, barriers, and BKPT are told apart by their words, lib.rs:280-298);
- each class's L1 vectors pass on the translator as one-instruction blocks: all that pass on today's interpreter,
  the 600 `fp_nocp*` vectors included;
- the lockstep and slicing properties draw every new instruction, checked by a test that each described
  instruction has a word the generator keeps;
- the benchmarks still give the same results on both executors.

## Classes, in this order, one author (L17)
The classes share places that are edits, not appends: `COUNT` (descriptions/mod.rs:42), the arms of `described`
(instr.rs:534, 608-616), the `Hint::Nop` arms (lib.rs:280-284), `WITHOUT_VECTORS` (l1/main.rs:545), the lockstep
test's `DSP` list (props/main.rs:85), and the flag helpers `store_all` and `forget_host` (flags.rs, `pub(super)`).
So one author writes them in order, as feature 3 did, and runs the lockstep property after each.
- **A, DSP and SIMD.** Behind `dsp`:
  - the multiplies: SMULWy, SMLAWy, SMUAD(X), SMUSD(X), SMLAD(X), SMLSD(X), SMMUL(R), SMMLA(R), SMMLS(R),
    SMLALxy, SMLALD(X), SMLSLD(X), UMAAL;
  - USAD8, USADA8, SSAT16, USAT16, QADD, QSUB, QDADD, QDSUB;
  - the parallel adds and subtracts: the prefixes S, Q, SH, U, UQ, UH, each with ADD8, ADD16, SUB8, SUB16, ASX,
    SAX;
  - SEL, PKHBT, PKHTB, SXTB16, UXTB16, SXTAB16, UXTAB16.

  Not behind `dsp`, since they are Main Extension instructions [DDI0553 §C2.4.209 p.887, §C2.4.284 p.999]: SSAT
  and USAT. Q and GE go through `x.state`. `SameRdLoRdHi` covers SMLALxy, SMLALD, SMLSLD, and UMAAL [100230 §C.11
  p.127].
- **B, synchronization and unprivileged accesses:**
  - LDREX(B/H), STREX(B/H), CLREX, with the local monitor in the `Exclusive` slot as today (slots.rs:73-75). On the
    M33 an STREX passes after an LDREX at another address or size [100230 §C.9 p.125]. An unaligned STREX faults
    whatever the monitor holds [§E2.1.125 p.1976].
  - LDA(B/H), STL(B/H), LDAEX(B/H), STLEX(B/H).
  - LDRT, STRT, LDRBT, STRBT, LDRHT, STRHT, LDRSBT, LDRSHT: as the privileged forms, since with no MPU and no PPB
    modeled, privilege changes no access. They are unprivileged in every mode [§E2.1.301 p.2045]; the MPU's
    backlog item `A-mpu-enforce` takes the difference.
  - PLD, PLI, and the unallocated memory hints (t32_mem.rs:254-261) as NOPs, as today.
- **C, system instructions and hints:**
  - MRS and MSR with today's privilege and register rules (lower/system.rs:41-237). GE only with the DSP extension
    [§C2.4.125 p.756, §C2.4.126 p.762], which today's lowering ignores (lower/system.rs:28-36, 145-157); with `dsp`
    false the lockstep test compares the state with GE masked out (L18).
  - CPS; CPS inside an IT block raises UNDEFINSTR whatever the condition [100230 §C.7 p.124], a new case
    `CpsInItBlock` resolved `UndefinedFirst`, as today (decode/mod.rs:43).
  - DMB, DSB, ISB, CSDB [§C2.4.44 p.608], SSBB, PSSBB (t32_ctrl.rs:103), and the reserved hints (t16.rs:306-311,
    t32_ctrl.rs:90-97) as NOPs in a single-core model.
  - SVC, YIELD, SEV, WFE, WFI.
  - The coprocessor encodings, named NOCP, raising NOCP as today.
  - **Stops at the next instruction** (today's `End::Sync`: MSR to PRIMASK, BASEPRI, BASEPRI_MAX, or FAULTMASK;
    CPSIE; SEV, WFE, WFI; SVC; lower/system.rs:135-304): no new exit. An emitter helper stores the advanced
    ITSTATE and the flags and calls `exit_raise(Raise::Exception(next_pc))`, which already ends a run with
    `RunEnd::Sync` (sim/src/exec/block.rs:184-185, 421-428), and which `CortexM` handles as today (lib.rs:228).
    SVC writes `Svc` and stops at the next instruction, as today, not at itself as `x.raise` does.

## Other authors' tests this feature makes wrong (R77.3)
The author prepares their edits uncommitted, and the lead commits them in the author's worktree:
the `SCOPE.len() + 16` count (translate/runs/mod.rs:229), the rows that expect YIELD to have no name
(runs/mod.rs:241-244), LDRT decoding as UNDEFINED (runs/cases.rs:149-162), and CPSIE as the engine test's
undescribed instruction (sim-engine/tests/unit/main.rs:254-257, which takes an encoding that stays UNDEFINED).

## Public API (the lead, R77.1)
The new variants of `Unpredictable` (unpredictable.rs:7), `CpsInItBlock` among them, and their M33 resolutions.
Nothing else: no new exit.

## Tests that decide "done"
- Each class's L1 vectors on the translator, as one-instruction blocks: all that pass on today's interpreter.
  At least one vector per described instruction, except those `WITHOUT_VECTORS` names with the unit test that
  stands in: CPS, YIELD, SEV, WFE, WFI, DMB, DSB, ISB, CSDB, SSBB, PSSBB, PLD, PLI, and feature 3's BKPT and NOP.
- The goal's two coverage tests: every decoded word named, and every described instruction drawn by the generator.
  The lockstep property's start state also draws Q, GE, `Exclusive`, the event register, CONTROL (SPSEL and nPRIV),
  IPSR (Thread and Handler mode), PRIMASK, BASEPRI, and FAULTMASK.
- Unit tests, by class:
  - A: saturation at both bounds with Q, the GE flags of each parallel form, SEL by GE, SMMULR's rounding;
  - B: STREX after an open, a cleared (CLREX), a matching, and a mismatched-address monitor; an unaligned STREX;
    LDRT on a fault;
  - C: each MRS and MSR register with and without privilege, in Thread and Handler mode (SPSEL without the stack
    swap in Handler mode); FAULTMASK at priority -1 for MSR and CPSID f; the BASEPRI_MAX comparison; CPS with
    neither I nor F; each stop at the next instruction, with its pc and ITSTATE; SVC's pc and ITSTATE; NOCP.
- The benchmarks on both executors, unchanged.

## Risks
- The parallel forms' emitters may be long (byte lanes without SIMD flags); the L1 vectors are their oracle, speed
  is no target here.
- The lockstep test's new start state may find differences in today's interpreter: each one goes to the lead as a
  question, with DDI0553's answer.

## Added and deleted
Added: the descriptions, emitters, effects, and costs above; the stop-at-the-next-instruction helper; the tests.
Deleted (R80): the LDRT arm of `described_by_todays_decoder` (lib.rs:290-296), which only kept LDRT out. Feature 5
deletes the interpreter, the old decoders, and the lowering.
