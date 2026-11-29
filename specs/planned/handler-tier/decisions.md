# Decisions of the handler-tier milestone

R74 to R82, numbered in the project's former sequence. R1 to R73, R79, and R80 are in `specs/decisions.md` at commit
`e827e9bc2`; the ones that still hold live in the docs they govern ([process](../../process/README.md#decisions)).

## Current state (read this first after a compaction)
- Features 1 to 6 are done and on re-write. Left: the milestone's mutation run (`./x mutants --base b9ac2b3f5`, the
  sim group with its downstream test packages, `--jobs 4`), started detached with its log in
  target/mutants-run.log; its survivors are checked against the 19 equivalent mutants of feature 6's diff read
  (each with its sentence), any other one is a missing test. Then the lead merges the milestone into main once the
  human approves it (process README, "A milestone").

## Decisions
- R74 (human, 2026-11-25): one evaluator of the IR. The human wants no two mechanisms that evaluate the IR (an
  interpreter and a JIT). The handlers spike (spikes/handlers.md, study/rebuild-handlers 6eed38243): the ISA's one
  lowering emits parameter holes for the fields it doesn't branch on (register numbers, immediates) and register
  access by a run-time index; the form key is the holed IR; our own backend compiles a handler per form at its first
  use (about 19 k Ir, 3 k per instance), and the handlers run as threaded code. 393 forms cover the 20 benchmarks
  (1 019 the whole T32 space outside IT blocks); 10.5 to 24.8 host instructions per guest cycle against the
  interpreter's 144 to 336, exact on all 20 benchmarks and the conformance suite with slicing. Decided:
  1. The handler tier replaces the interpreter, which is deleted; the backend is the only evaluator of the IR, and
     the conformance suite's reference evaluator stays the test oracle.
  2. For now only the handler tier; a block tier may come later, and only with register and flag allocation across
     instructions and regions (the spike's block tier without them gained 15 to 36 % at 113 k Ir per block, a
     break-even of 1 200 to 2 000 executions against the handlers; FAILED_APPROACHES.md).
  3. The parameter contract between ISA and backend (holes, register access by index, one instruction's form and
     its values, the key's slots) is the direction; its API is agreed in the milestone's design note.
  4. The encoder stays dynasm-rs (x86-64 and aarch64); our own encoder is measured only if a block tier makes
     compile cost matter.
  5. Feature 9 of cortex-m-core (the interpreter's speed) is dropped: its note, its row, and its author's worktree
     are deleted; the interpreter it would have sped up goes.

- R75 (human, 2026-11-26): instructions are described once, following DDI0553, and the backend compiles one handler
  per instruction. Arm publishes no machine-readable M-profile specification (the research of 2026-11-26: only the
  DDI0553 PDF, whose notice forbids reproduction; the A-profile packages are proprietary or carry no pseudocode), so
  the descriptions are our hand translation of the pseudocode, exported locally and never committed, citing section
  and page. The descriptions spike (spikes/descriptions.md, study/rebuild-descriptions ad6d845f7): sixteen
  instructions, 42 encodings, all 1 109 L1 vectors of them pass; IR 5 to 20 times today's lowering without
  specialization. Decided in the discussion that followed:
  1. Core state and options are declaration structs with `#[derive(CoreState)]` and `#[derive(Options)]`; the pc is
     slot R15 holding the current instruction's address, and a read of R15 gives it plus 4 (`R[]`).
  2. An instruction is a struct of its arguments with an `#[instruction(isa, cost)]` impl: an `#[ir] fn operation(&self,
     isa)` and `#[encoding(pattern)]` decode functions in plain Rust on numbers returning `Ok(Self { .. })`,
     `Err(Decode::Undefined)`, or `Err(Decode::Unpredictable)`; decoding never reads core state.
  3. `#[ir]` is the one way to write IR: Rust syntax (if/else and if expressions, let with tuples, operators, calls,
     constant-bound for) translated into a const IR; state as `isa.state.x`, options as constants of the core, memory
     ops. Roots (operations, step, reset) are typed `Ir<Context, In, Out>`; helpers are inlined const fns.
  4. Helpers exist exactly where DDI0553 defines a shared function with logic beyond one op, as `#[ir]` methods of the
     ISA; a single op is written as the op; context-free IR waits for memory views.
  5. The ISA's `step` (T bit, condition test, the operation, ITAdvance) and `reset` (TakeReset) are `#[ir]` methods
     of the `Isa` trait; the condition test is in the step, with the out-of-IT-block case first.
  6. Unpredictable: the ISA reports it, the core model resolves it, after the step's condition test (§E2.1.229).
  7. Shared functions are inlined; no specialization; no translation key; decode tables are computed at compile time
     in the ISA crate (16-bit one table, 32-bit tables of tables, the most specific pattern wins), decode results
     cached by instruction bytes.

- R76 (human, 2026-11-27): the execution design re-opened from a clean sheet, during feature 2's design read: no
  generic IR; Armv8-M translated directly to x86-64 with as few host instructions per guest instruction as possible,
  the guest's registers mapped statically to host registers, and x86's flags reused for Arm's. Decided:
  1. Of handler-tier feature 1 (ac3ca998a), the decode half stays: the instruction struct, `#[encoding]` with its
     patterns and plain-Rust decode functions, and the decode tables computed at compile time. The IR half goes:
     `#[ir]`, the description IR, `step` and the helpers as IR, and the reference evaluator. Each instruction gets an
     emitter in x86 assembly (`x86!`, a thin wrapper over dynasm-rs) in its `#[instruction]` impl, a Rust function
     given the block's context (the register map, whether its flags are read, whether C is inverted, IT); what
     `step` did becomes the translator's block code; helpers are Rust functions emitting x86 sequences.
  2. The translator is the only executor; a block is compiled at its first execution, with no interpreter tier.
  3. Only x86-64 hosts for now; aarch64 is deferred.
  4. Firmware-observable behavior is identical to hardware; the core state needs to be exact only at block
     boundaries (a run stops at the first block boundary at or after its deadline).
  The budget's width (32 or 16 bits is enough) frees no register on x86-64; in memory it costs the same two
  instructions as in a register (pinned.md) and frees one for guest state.
  The direct spike (spikes/direct.md, study/rebuild-direct 8e76f13d7): today's decoded `Instr` to x86-64 with
  dynasm-rs, compiled at first execution; CoreMark and the 19 Embench kernels at 2.5 to 3.9 host instructions per
  guest cycle, compile included (interpreter 133 to 301, handler tier 10.5 to 24.8, legacy JIT 5.3), exact against
  the interpreter on all 20 and on 60 runs split at random deadlines; 14 to 28 k host instructions to compile a
  block. Decided on its results (human, "go ahead"):
  5. Flags are stored at every block end (variant a; EFLAGS across blocks lost on 19 of 20 rows by 6 to 55 %, partly
     because the spike's slow paths needed them in memory: re-measured once slow paths are calls).
  6. A static register map: R0-R7, SP, LR in host registers across blocks; a per-block map only if a profile points
     there.
  7. The cycle budget in memory (a register gained 0 to 3 %).
  8. Slow memory paths are calls from generated code into the address space, not interpreter steps; guest memory
     isn't mapped at fixed host addresses.
  9. Every instruction is translated, with no interpreter fallback; the interpreter stays only as the benchmarks'
     comparison until the switch deletes it; the oracle for instructions is the L1 vectors.

- R77 (human, 2026-11-27): the lead runs features 2 to 5 of the translator milestone without the human's
  supervision, with standing permission to decide, each recorded here with its reason for the human's later review:
  1. public API additions that follow R76 and the design reads; a change to a design decision waits for the human;
  2. findings that change a mechanism, when the fix follows DDI0553, the M33 TRM, or the measured spikes; reversing a
     decision of the human's waits;
  3. edits, made by the lead in the author's worktree, of a test another author wrote, only where a decision of the
     human's or a later feature makes its expected outcome wrong; never the L1 vectors or other oracle data;
  4. new compile-time checks and cargo-deny skip entries a feature needs, each with its reason.
  Anything else is parked: recorded under "Open", the work depending on it skipped, independent work continued.
  Feature 4's classes run one after another (parallel workspaces are the human's call). Merging into main stays the
  human's.

- R78 (human, 2026-11-27, decided ahead for features 3 to 5):
  1. Options now: Armv8-M gets a `dsp` option, read at translation; the DSP instructions (SMULBB, SMLABB, UXTAB,
     UXTAH in the benchmarks, the rest with feature 4) raise UNDEFINSTR when it is false; the Cortex-M33 sets it.
  2. BKPT: its effects declare it unconditional, so the block code emits no condition test for it; it ends the run
     with a breakpoint raise kind that the core model resolves (halt, as today).
  3. Feature 5 deletes the lockstep property test with the interpreter; afterwards the oracles are the L1 vectors, the
     benchmarks' self-checks and cycles, and slicing.
  4. Feature 4's classes run as parallel subagents (one author per class, each its own feature and worktree) where
     they don't depend on each other.

- R81 (human, 2026-11-29): the core state becomes a typed `#[repr(C)]` struct with a named field per register
  (the translator's offsets from `offset_of!`), replacing `CoreState<S>`, the `Slot` trait, and `Armv8mSlot`, as
  the milestone's goal states. Its own feature 6, after the switch; feature 5 keeps the slots.

- R82 (human, 2026-11-29): R77's standing permissions cover feature 6 too. Its mechanical edits of other
  authors' tests (a register's name, no assertion changed) are drafted by the author uncommitted and committed by
  the lead, the diff read checking that no assertion changed or weakened.

## Lead decisions under R77
(Each with its reason, for the human's review.)
- L1 (feature 2, decision A): the five feature 1 CASES rows of encodings the core model now resolves (LDR T4 and
  STR T4 writing back the transfer register; LDM T1, POP, PUSH of no register) removed by the lead, the human
  approving; the author's test checks they decode with their named case.
- L2 (feature 2, R77.3): CASES rows LDM T2 and STMDB T1 of one register removed by the lead, the human approving
  (the classifier blocked the edit); the M33 transfers the single register [100230 r1p0-08 §C.4 p.122], a
  OneRegister case resolved as execute.
- L3 (feature 2, R77.1): the API extras the diff read found (`with_block_cap`, the engine's `Stats`, `with_arena`,
  `code_range`, `require_bmi2`) under `#[doc(hidden)] __private`; `AddressSpace::host_regions` in place of
  `regions_mut`; `Armv8m::with_unpredictable` and the table types public, since the core model builds them.
- L4 (feature 2, R77.2): `x86!` checks flag-writing mnemonics by an allow-list of flag-keeping ones, prefixes
  included; a deny-list missed `lock xadd` and `ucomiss`.
- L5 (feature 2, R77.4): the arena between 1 MiB and 2 GiB, else `InvalidInput` (rel32 jumps; the largest block
  takes under 1/8 of 1 MiB); `Translator::new` fails without BMI2.
- L6 (feature 2): valgrind on the engine's property tests with 8 cases, not 256 (256 ran past 34 min on the first
  test under `--smc-check=all`); the lib and unit binaries in full; 0 errors in each.
- L7 (feature 3, R77.1): `Armv8mConfig::dsp` (R78.1), resolved by an effects mark in `plan()` as UNDEFINSTR after
  the condition test, one mechanism with the UNPREDICTABLE cases (design read 5); the scope taken from the
  benchmarks' `.text` mnemonics, every encoding of each.
- L8 (feature 3, under R76): feature 1's four conformance cases that needed cost, `charge`, or `Sync` stay out;
  they run on the reference evaluator R76 drops; the engine's tests and the slicing property cover the budget and
  the stops.
- L9 (feature 3, R77.1, design read 4b): BKPT ends a run as `RunEnd::Breakpoint { pc }` (`Raise::Breakpoint` in
  `BlockOut`), not as an `Exception` variant, since it has no exception number or syndrome; `CortexM` writes the
  halt or `DebugEvent` into the state, as today's lowering does.
- L10 (feature 3, R77.1, design read 7): `testing::cpu_only_on<E: Executor<Armv8m>>(elf, executor)` beside
  `cpu_only`, a dev-dependency of the model crate on `sim-engine`, and `examples/bench.rs --executor translator`,
  for the benchmark comparison and the first numbers.
- L11 (feature 3, R77.3): the lead committed edits of feature 1's and 2's tests (5f064ac3e in the author's
  worktree): the `dsp` field, `RunEnd::Breakpoint` in their matches, CPSIE for REV as the undescribed instruction,
  CBZ and CBNZ among the misplaced ones. Also the lockstep property drawing `dsp`, and the benchmarks run on both
  executors: these two extend the tests the note requires rather than fix a wrong outcome, a reading of R77.3 for
  the human's review.
- L12 (feature 3, R77.1; its first half replaced by R80): `operation` optional in `#[instruction]`, as feature 2's agreed API states
  (`InstructionEntry::operation() -> Option<Ir>`; the reference evaluator raises UNDEFINED without one), so the new
  instructions get no description-IR operation that feature 5 deletes; `Unpredictable::CompareBranchInItBlock` and
  `ExitReason::Breakpoint` named.
- L13 (feature 3, R77.1, design read 7 follow-up): the translator run of `examples/bench.rs` behind a cargo feature
  off by default, so the gate's speed check measures the interpreter's binary as before. Linking the translator
  into the runner raised the interpreter's count 9 % (coremark 847.3M to 923.6M, a build effect, not a slowdown);
  a new baseline would have recorded that as the interpreter's speed. Feature 5 writes the baseline anew anyway.
- L14 (feature 3, R77.3): the lead committed feature 1's 32-bit tables test running its linear match per first
  halfword over the patterns that can match it (996d85e10): with 105 instructions it ran past nextest's 10 s under
  coverage; the comparison is unchanged.
- L15 (feature 3, R77.2, diff read 4): LDRD (literal) from a pc not a multiple of 4 is the named case
  `UnalignedLdrdLiteral`, which the M33 table resolves as Execute: 100230 names no outcome, and the L1 vectors
  (Unicorn, QEMU) and today's interpreter execute it; capture-queue item 15 asks the real M33.
- L16 (feature 3, diff read 6): the unprivileged loads and stores (LDRT and the others) stay undescribed, UNDEFINSTR,
  until feature 4, rather than running as LDR.
- L17 (feature 4, R78.4): one author writes the three classes in order, not three in parallel: the design read
  found them sharing places that are edits, not appends (`COUNT`, the `described` and `Hint::Nop` arms,
  `WITHOUT_VECTORS`, the lockstep `DSP` list, the flag helpers), so parallel authors would conflict in each.
- L18 (feature 4, R77.2): MRS and MSR treat GE only with the DSP extension [DDI0553 §C2.4.125 p.756, §C2.4.126
  p.762]; today's interpreter ignores `dsp`, so the lockstep test compares with GE masked out where `dsp` is false.
- L19 (feature 4, R77.1, design read 1): no `exit_sync`; a stop at the next instruction is `exit_raise` with the
  next pc, which already ends a run with `RunEnd::Sync`.
- L20 (feature 4, phase 1): accepted deviations: "Reserved hint" a description of its own [DDI0553 §C2.2.9.4
  p.486, §C2.3.4.1 p.511, §C2.3.7.13 p.521], without L1 vectors; L18 through the generator (GE 0 and no
  GE-writing MSR without `dsp`), since masking can't cover an MRS reading GE; MRS and MSR read the `dsp` option
  through a crate-internal accessor, the only emitter-side reader, since GE is the one part of a Main Extension
  instruction the DSP extension changes. The lead committed the edits of other authors' tests (4e13ded6d).
- L21 (feature 4, R77.2): STREX and STLEX check alignment, then the monitor, then store, a fault being a write
  [DDI0553 §E2.1.125 p.1976], where today's lowering loads first (lower/mem.rs:198-215); the lockstep test
  compares the state before an exclusive store where the two executors differ there, as today's interpreter's
  known difference, which feature 5's deletion of the lockstep test removes.
- L22 (feature 4, diff read 1 and 3): the L21 lockstep exception narrowed to the two known differences (a read
  fault, not unaligned, against the translator's write fault or failed store), since the lead's ec9792a26 excused
  every difference at an exclusive store; an unaligned exclusive store counts as equal with the same pc, address,
  and state, the access kinds being the translator's store's and the interpreter's load's; MSR writing GE without the DSP extension [DDI0553 §C2.4.126 p.762] a
  named UNPREDICTABLE case, resolved as Execute (GE untouched) in the M33 table, which 100230 doesn't name and the
  M33, having the extension, never reaches.
- L23 (feature 5, R77.1, R80): the `Executor` trait goes with the interpreter: one executor needs no trait.
  `CortexM` holds a `Translator<Armv8m>`, which `CortexM::new` takes (its creation can fail: no BMI2, or the
  arena's mapping), and `testing::cpu_only` returns a `CpuOnlyError` of an ELF or a host error. `sim::Isa`, left
  with only `Slot`, folds into `Translate`.
- L24 (feature 5, R77.2): the 32-bit LDM, LDMDB, STM, and STMDB check their list as 100230 r1p0-08 §C.4 p.122
  states: SP in a list, or the pc in a store's, raises UNDEFINSTR, and a list of no register is a NOP at either
  width (the earlier reading, that the TRM leaves 32-bit empty lists out, was wrong); found by the hand-worked tests
  ported to the translator (370661aa1).
- L25 (feature 6, R77.1 as R82 extends it): `Armv8mState` keeps today's slot order with `pc` as its last field, so
  every other field keeps its offset and the generated code its 1-byte displacements; the speed check then measures
  the struct change alone.

## Open
None.
