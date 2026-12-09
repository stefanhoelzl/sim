# Feature 2: the translator core

Status: agreed (the design read's findings folded in; the human placed the Arm part in the ISA crate, chose
declared effects, and agreed the public API, 2026-11-27; the diff read's decisions A to D, the human's, folded into
the public API, 2026-11-27). Milestone: [handler-tier](README.md). The design is R76;
the evidence is [spikes/direct.md](spikes/direct.md) (`study/rebuild-direct` 8e76f13d7).

## Goal
The translator compiling a block of guest instructions into x86-64 at its first execution, and the emitters of
feature 1's sixteen instructions. Done when those instructions' L1 vectors pass on the translator, random programs
of them run in lockstep with today's interpreter (state, memory, and cycles), and runs split at random deadlines
give the same final state. `CortexM` keeps running the interpreter until feature 5.

## Where things live
- **`sim-engine` (new), generic:** executable memory (one memory file mapped twice, to write and to run, so no
  address is both; [two-maps.md](../vectors-and-speed/two-maps.md); no port, one implementation), the block cache,
  chaining, the entry and exit stubs' frame, the budget, the slow-path call ABI, and the only `unsafe` (one private
  module). It knows no Arm instruction.
- **`sim-isa-armv8m`, Arm-specific:** the `Emitter` (the register map, the flag tracking, conditions, IT), the block
  code (what feature 1's `step` did), the emitters, and the effects; crate-private, since only this crate writes
  against them.

## Public API (for the human, word for word)
Between the engine and an ISA (in `sim::exec`):
- `unsafe trait Translate: Isa` with `fn translate(&self, code: &impl Code, entry: BlockKey, out: &mut BlockOut) ->
  Result<(), Fault>`: the ISA writes a block's code into `out`; `BlockKey` is the pc and the ISA's key word (Armv8-M:
  ITSTATE and EPSR.T); `fn key(&self, state) -> BlockKey`, the key of a core state (a run's start, an indirect
  miss); `fn save_map(&self) -> &'static [MapReg]` and `fn load_map(&self) -> &'static [usize]`, the mapped host
  registers and the state word of each, in the same order. Its `# Safety` states the ABI the code keeps (the human,
  decision B); `sim-isa-armv8m` has its one `unsafe impl`, with a `// SAFETY:` comment, a named exception in the
  coding guidelines' "unsafe".
- `MapReg`, a host register a map may hold: `MapReg::new(HostReg) -> Option<MapReg>` (none of rax, rcx, rdx, rsp,
  r14, r15), its constants `RBX`, `RBP`, `RSI`, `RDI`, `R8` to `R13`, and `host()`.
- `BlockOut`: `new`, `finish`, `begin(pc, max: BlockCycles)` (the check of the budget), `boundary` (a record, from which
  `Translate::stopped` completes a state and `resumed` prepares one, the ITSTATE state word the one the code knows;
  early-exits.md), the assembler (dynasm `VecAssembler`), `exit_direct(target: u32, cycles: u32)` (the
  engine finds the target's block by the state's key), `exit_indirect(target: HostReg, cycles: u32)`,
  `exit_raise(kind: Raise, cycles: u32)` (`Raise::Exception(pc)`, or `Raise::Target(reg)` for a branch to T 0),
  `slow_load(Width, Align, FaultExit)`/`slow_store(..)` (the call into the address space: the address in eax, the
  result in eax, a store's value in edx), `word(index)`, `regions()`, `load_region(into, region)` (a region's
  host address at the stack's depth), `stage()` and `unstage(Stage)` (the stack's depth, its one owner;
  [budget-register.md](../lean-code/budget-register.md)), `cold_label()` and `bind_cold(ColdLabel)` (a cold path
  written at the depth of the code that made its label), the `CONTEXT` (rsp), `STATE`, and `BUDGET` (r15) constants;
  the types `Layout`, `RegionLayout`, `ExitReason` (with `TryFrom<u32>`, the error `InvalidExitReason`), `FaultExit`,
  `HostReg`, `Assembler`, `Stage`, `ColdLabel`, and `SLOW_FAULT`.
- `#[instruction]` additionally takes, in the instruction's impl, all three or none (feature 5 requires them):
  `fn emit(&self, x: &mut Emitter)`, `fn effects(&self) -> Effects` (plain Rust on its decoded arguments), and
  `fn cost(&self) -> CostClass` (per instance; `LDM` by its register count); `operation` is optional (feature 1's
  sixteen keep theirs until feature 5).
- `Isa::CostClass` (on the executor's `sim::Isa`) and the core model's table from class to cycles, which the engine
  gets when a core is built.
- `AddressSpace::host_regions(&mut self) -> impl Iterator<Item = HostRegion>`: each region's base, access, length,
  and host address with its provenance exposed, which the engine hands the generated code.
- The UNPREDICTABLE cases (the human, decision A): `sim_isa_armv8m::Unpredictable`, an enum of the cases the
  described instructions have, each variant citing DDI0553; `Resolution` (`UndefinedFirst`, UNDEFINSTR before the
  condition test; `UndefinedAfterCondition`; `Nop`; `Execute`, as the ISA describes it); `type Resolutions =
  fn(Unpredictable) -> Resolution`; `Armv8m::with_unpredictable(self, Resolutions) -> Self`, whose table the
  translator reads when it writes an instruction (before it, every case raises after the condition test). The core
  model's table: `sim_model_cortex_m::unpredictable::m33`, citing 100230 r1p0-08 Appendix C; `CortexM::new` sets it.
  No run ends as UNPREDICTABLE: `RunEnd` keeps feature 1's three ends.
- `sim_engine::Translator::new() -> io::Result<Translator<I>>`: an error without BMI2. One translator runs the cores
  of one ISA value (its costs, its cap, its resolutions); documented on `Translator`, not checked (decision C).
- Only for generated code and tests, `#[doc(hidden)]` (decision D): `sim::__private` (`Assemble`,
  `AssembleFlags`, `Assembler`: where `x86!` writes), `sim::desc::__private` (the lowering an `#[instruction]`
  generates), `sim_isa_armv8m::__private::with_block_cap(Armv8m, NonZeroUsize) -> Armv8m` (the cap seam), and
  `sim_engine::__private` (`Stats`, `with_arena(bytes)` for an arena of 512 KiB to below 2 GiB, `flush`, which forgets
  every block, `stats`, `code_range`, `require_bmi2`). `sim_engine::__private` serves the translator's profile too: `blocks` and
  `BlockInfo`, the block map ([overhead-profile.md](../vectors-and-speed/overhead-profile.md)).

## The Emitter (crate interface of `sim-isa-armv8m`)
What feature 2 built, for the sixteen instructions:
- **Registers:** `x.reg(r: Reg) -> Rd`: a mapped host register, a scratch loaded from the state for an unmapped one,
  or the constant `this_pc + 4` for R15; `x.target(d)`, where an instruction computes the value it writes, and
  `x.write(d, value)` (SP keeps bits 1:0 zero); `x.read_into(r, into)`; `x.scratch()`, at most three (rax, rcx, rdx),
  none kept across a memory access; `x.rdx()`, the implicit operand of `mulx`, which must be free; `x.free(r)`.
- **Flags:** `x.set_flags(kind, |s| ..)` is the only place where `x86!` may emit an instruction that may write the
  host flags (the macro keeps a list of the mnemonics that leave them alone and rejects every other one, a prefixed
  one too, elsewhere, checked by a compile test); `kind` is `Add`, `Sub`, or `Logic { carry: Carry }` with
  `Carry::{Unchanged, FromHost}`; `x.set_constant_flags(n, z, c)` for MOVS with an immediate; `x.carry()` and
  `x.carry_into(s)`; `x.flags_read() -> Flags` from the liveness pass. The state words of N, Z, C, V, Q, and GE are
  read and written as bytes, through `FlagWord` alone
  ([byte-flags.md](../vectors-and-speed/byte-flags.md)).
- **Conditions and IT:** `x.if_condition(cond, |x| ..)` with one join rule: both paths leave the flags in the same
  tracked form, else both store them first; IT's jump-over uses the same; `x.in_it_block()`, `x.set_itstate(u8)`.
  An emitter doesn't check its place in an IT block: the block code does, from the effects.
- **Memory:** `x.load(Align, addr: Rd) -> Rd` and `x.store(Align, addr: Rd, value: Rd)`, a word each: the inline fast
  path for the RAM, the flash's on a load's cold path, and the slow-path call for the rest;
  `x.load_multiple(base, count)`, `x.staged(k)`, `x.unstage()` (the words on a stack frame until the last access);
  `x.unless_aligned_pc_load(addr)`, the one UNPREDICTABLE case known only at run time.
- **Control:** `x.branch(target: u32)`, `x.branch_indirect(value: Rd, Interworking)`, `x.raise(Exception)`.
- **Effects** (`Effects`): the flags read and written (a conditional write is no kill), whether it accesses memory,
  writes the pc, or sets ITSTATE, its UNPREDICTABLE case (`case`) and its case anywhere in an IT block
  (`in_it_block`); a test compares each emitter's output with its effects.

Moved to feature 3, which needs them: `x.reg_mut`, byte and halfword accesses (`Width`, `Extend`), the flag kinds
`AddCarryIn` and `SubCarryIn` (ADC, SBC, RRX) and `Carry::Constant`, and `x.state(slot)` for Q, GE, and the other
slots.

## The block code and exactness
- A block runs from a `BlockKey` up to and including a branch or a pc write, at most `BLOCK_CAP` (48) instructions,
  a named constant: it bounds a block's compile work (results and guest cycles stay identical, since every instruction
  charges its own cycles); blocks mostly end at branches first (about 10 instructions on CoreMark). A run stops at the
  first instruction boundary at or after its deadline, also inside a block, and a run may start inside a cached one
  ([early-exits.md](../vectors-and-speed/early-exits.md)). A test seam sets
  the cap, so the L1 vectors run as one-instruction blocks; an IT block stays inside it, and a cap cut inside
  an IT block carries the ITSTATE in the next block's key. EPSR.T is part of the key: a block entered with T 0
  raises INVSTATE. An indirect exit is keyed by the pc alone: a pc write ends any IT block, and an interworking
  branch to T 0 raises before the lookup.
- An undescribed instruction ends the block and raises UNDEFINSTR after the condition test. An UNPREDICTABLE case
  is resolved by the core's table when the block code writes the instruction: an encoding the decoding rejects
  (`Unpredictable::Encoding`), an instance's own case, its case anywhere in an IT block, or a pc write in an IT
  block but as its last instruction; `UndefinedFirst` raises whatever the condition, `UndefinedAfterCondition` after
  the test, `Nop` takes the instruction's cycles (the exception's where it has no class), and `Execute` writes the
  instance (an `Encoding` has none: it raises after the test). A raise ends the block. A load of the pc from an
  unaligned address is known only at run time: unless the core executes it, the access is followed by a test of the
  address and a cold path that raises or goes on at the next instruction. `B` T1 with cond 14 or 15 (UDF's and
  SVC's encodings) decodes as UNDEFINED until those are described.
- **Commit after the last access:** an instruction does every access before its first register write (today's rule,
  lower/mem.rs:1-2), staging loaded values in the state words when scratch runs out (LDM). A fault leaves the
  registers and ITSTATE as before the instruction, the stores before it done, the pc at the instruction, and charges
  nothing for it.
- **Costs:** each exit charges the block's costs up to it, plus the refill on a taken branch or pc write
  (costs.rs:4-11): the block's start takes the cycles of its most expensive exit off the budget, and an exit gives back
  what it costs less; a raise writes the Exception slot and stops at its pc. Class and block cycles saturate at
  `i32::MAX` (`BlockCycles`).
- The state is exact at every block boundary, stop, and fault.

## The engine (crate interface)
- **Context:** loaded at each entry from the core being run: the regions' host addresses first (`host_regions`,
  provenance exposed), then the raw pointers to the state words and the address space, and the budget; the region
  layout the code was compiled for is checked on each `run`, a different one flushes the cache, and the run passes
  the layout to every block it compiles.
- **Stubs:** System V; the entry stub saves the callee-saved host registers and aligns `rsp` to 16; the slow-path
  call (cold path only) saves the caller-saved mapped registers (rsi, rdi, r8-r11 hold R0-R5), calls an
  `unsafe extern "C"` function (its `# Safety` the context it is entered with) that can't unwind, stores a fault in
  the context, and jumps to the fault exit.
- **Chaining:** a direct exit is a `jmp` patched to its target at first use, by one write of its displacement; an
  indirect exit probes a direct-mapped table in the context and exits to Rust on a miss. The arena is fixed, of 512 KiB
  to below 2 GiB, so a rel32 reaches across it and any block fits past the stubs; a full arena flushes the cache.

## Tests that decide "done"
- The sixteen instructions' L1 vectors on the translator, as one-instruction blocks: all that pass on today's
  interpreter pass.
- **Lockstep:** random programs of the sixteen instructions (a generator in the engine's `tests/props/`, reaching
  every emitter's branches, IT blocks, and faults), each block on the translator and the same instructions stepped on
  today's interpreter, the state, memory, and cycles compared after each block.
- **Slicing:** those programs split at random deadlines, the final state equal to one run.
- **Lockstep** also compares the misplaced instructions of an IT block (the Cortex-M33's resolutions are today's
  decoder's), and, where the translator raises at an undescribed halfword the interpreter runs, the states before
  the raise.
- Unit tests: chaining (patched, indirect, a miss), a stop at a boundary, a fault mid-block and mid-LDM, INVSTATE, a
  raise exit, the refill, a cap cut inside an IT block, the layout check, a full arena of the smallest size, the
  largest block within it, the arena's bounds, the BMI2 check, the flag liveness (`ADDS` with dead flags becomes
  `lea`), the effects against the emitters, the exact store sequence of `xchg` and the fast path, W^X; each
  resolution at run time (the M33's table and tables of one resolution), a load of the pc from an unaligned address
  under each, and each encoding a core model resolves decoding with its case.
- The compile test: `x86!` rejects a flag-writing mnemonic outside `set_flags`.
- The run loop allocates nothing; the coding guidelines' "Runtime hygiene" names the translated code as the hot path.
- `unsafe`: the engine's tests under valgrind's memcheck with `--smc-check=all`, by this feature's author and by
  every later feature that changes the unsafe module, reported.
- Speed: no target (the human); the gate's speed check stays on the interpreter until feature 5.

## Risks
- The flags' store before every memory access; a flag-preserving check is a later measurement.

## Invariants not enforced by types
- **`stub-labels-resolve`** (`sim-engine` lib.rs, `Translator::stubs`): the stubs' code finishes; its one label is
  defined by the stubs themselves. No type carries it: dynasm-rs reports an undefined label only when it finalizes.
  Exit: none needed; the stubs are fixed code. Tests: every engine test writes the stubs at its first run.
- **`block-fits-arena`** (`sim-engine` lib.rs, `Engine::place`): a block, or a block's stepping version, fits the
  arena emptied of every block. No type carries it: a block's size is known when it is written; the smallest arena,
  512 KiB, holds the largest block of the cap and its stepping version past the stubs and the routines, with room to
  spare. Exit: a cap in bytes, if an emitter ever writes far more. Tests:
  `a_block_of_the_cap_of_the_longest_emitter_fits_the_smallest_arena_past_the_stubs`,
  `the_longest_block_and_its_version_fit_the_smallest_arena`, `a_full_arena_flushes_the_cache`.
- **`exit-reason-word`** (`sim-engine` lib.rs, `Translator::enter`): the reason word the generated code leaves in
  the context is an `ExitReason`. No type carries it: the code writes a `u32`; only `BlockOut`'s exits and the
  stubs write it, each an `ExitReason as u32`. Exit: none needed while they are the only writers. Tests: every
  engine test ends its runs through each exit; `ExitReason::try_from` is tested on every word and a bad one.
- **`block-labels-resolve`** (`sim-engine` lib.rs, `Translator::block`): every label a block's code jumps to is
  defined in it, by the ISA's emitter or by the block's exits. No type carries it: dynasm-rs's dynamic labels are
  checked when the code is finalized. Exit: none needed while the emitters are the ISA's own code. Tests:
  `a_label_that_is_never_defined_fails_the_finish` (sim), the L1 vectors, and the lockstep test, which compile every
  emitter's paths.
- **`three-scratch`** (`sim-isa-armv8m` emitter.rs, `Emitter::scratch`): an emitter holds at most three scratch
  registers (rax, rcx, rdx) at once, and takes rdx for `mulx` (`Emitter::rdx`) only while it is free. No type
  carries it without a register allocator, which the static map is meant to avoid. Exit: an emitter that needs more
  stages values (as LDM does). Tests: `each_emitter_does_what_its_effects_say`
  writes every encoding's instances, the L1 vectors and the lockstep test run them.
- **`address-in-rax`** (`sim-isa-armv8m` translate/memory.rs, `Emitter::load`): a load's address is in rax, the
  first scratch register, where `Emitter::address` computes it before anything else of the instruction takes a
  scratch. No type carries it: the address is a plain `Rd`. Exit: a typed address only `Emitter::address` makes, if a
  second caller appears. Tests: `each_emitter_does_what_its_effects_say` writes every encoding's instances, the byte
  tests of vectors-and-speed feature 11 and the ISA vectors check the code.
- **`redecode-succeeds`** (`sim-macros` instruction.rs, the `EMIT` of each lowering): the word an instance holds
  decodes again when its code is written. No type carries it: the lowering decoded the same word to the instance, and
  an encoding's decode function is a pure function of the word; keeping the decoded value instead would need a box
  per instruction or a type per instruction in the block's list (specs/planned/vectors-and-speed/compile-buffers.md).
  Exit: none needed while decode functions are pure. Tests: `each_emitter_does_what_its_effects_say` writes every
  encoding's instances; the ISA vectors run them.
- **`cold-paths-bounded`** (`sim-isa-armv8m` memory.rs, `Emitter::push_cold`): a block's cold paths fit its fixed
  array of `COLDS_PER_INSTRUCTION` (14) per instruction of the cap. No type carries it: an emitter writes one cold
  path per word it accesses, known only as it writes. Exit: a larger bound if an emitter ever accesses more words.
  Tests: `each_instance_writes_at_most_the_bound_of_cold_paths`, which writes every encoding's instances and the
  longest load multiple.

- **`exit-within-max`** (`sim` exec/block.rs, `BlockOut::give_back`): no exit of a block costs more than the max the
  ISA gives `BlockOut::begin`. No type carries it: the ISA computes the max from the formed items before it emits, the
  emitters name each exit's cycles as they write it. Exit: the emitters' exits taking their cycles from one list the
  max is computed from, if another ISA repeats the rule. Tests:
  `no_exit_of_an_instance_costs_more_than_its_block_s_max`, which writes blocks of samples of every encoding under
  each kind of resolution and of cost.
- **`no-jump-into-a-patch`** (`sim-isa-armv8m` translate/mod.rs, the `unsafe impl Translate`): no jump lands inside the
  5 bytes of a boundary's code past the first, and those bytes lie in the block's code. No type carries it: a label's
  offset is known only when it is bound. It holds because a boundary is an instruction's start, a jump to a label takes
  at least 5 bytes, and one lands either on a boundary or past a jump of its own instruction. Exit: padding the code of
  an instruction that breaks it. Tests: `no_jump_lands_inside_the_patch_of_a_boundary`, over samples of every
  encoding, in and out of IT blocks, and `no_jump_lands_inside_the_patch_of_a_boundary_of_little_code`, over the native
  shifts and multiplications beside each other, short instructions, and instructions that jump.
- **`dropped-flag-unread`** (`sim-isa-armv8m` translate/flags/places.rs, `Loc::place`): a flag the code dropped, as no later
  instruction reads it, is never read, stored, or joined. No type carries it: the liveness pass finds the flags an
  instruction keeps from the instructions behind it, the emitters name the flags they read as they write
  ([less-code.md](../lean-code/less-code.md)). Exit: a tracker whose readers take a flag only through a token of the
  instruction's `Keep`, which names the flags it may read, so that a dropped flag has no reader; if a reader ever reads
  one outside it. Tests:
  `a_program_whose_flags_die_is_exact_at_each_stop_resume_and_fault`, over random programs against block cap 1;
  the `stops::flags` tests of each exclusive store at each target and of each conditional setter before each killer.
- **`flags-stored-at-a-changed-exit`** (`sim-isa-armv8m` translate/emitter.rs, `Emitter::code_changed`): where a store
  that changed translated code leaves, every flag is in its state word, so that the exit's word is ITSTATE alone and
  `Translate::stopped` completes ITSTATE alone. No type carries it: the flag tracking is per instruction at compile
  time; it holds since each access stores every flag before its call (`Emitter::before_access`), no instruction that
  accesses memory writes a flag after its access, and the two paths of a conditional access join with the flags stored
  where their places differ. Exit: an exit word that carries the flags' places, as before
  [stepping-version.md](../exceptions/stepping-version.md), if an instruction ever sets flags after an access. Tests:
  the `forms::code_change` tests of each store, `a_store_into_the_next_instruction_in_an_it_block_runs_the_new_one`,
  and `a_change_of_code_inside_a_version_takes_effect_at_the_next_instruction`, which translate every store that may
  change code, in and out of an IT block, in a block and a version.
- **`loc-byte-valid`** (`sim-isa-armv8m` translate/flags/places.rs, `Loc`): a `Loc` holds one of its six bytes: the five
  of `Loc::at` and `Loc::DROPPED` ([flag-places.md](../lean-compiler/flag-places.md)). No type carries it: an enum is a
  byte for free, but a byte becomes an enum again only by a match per flag, the cost the bytes remove, or by `unsafe`.
  The module upholds it: the byte is private, the constructors make only these, and `Places::forget_host` maps each to
  one of them; `Loc::known` gives `None` for any other. Exit: a safe conversion of the four bytes to enums that costs no
  match per flag. Tests: `a_place_is_known_and_no_other_byte_is`, `forgetting_eflags_drops_what_is_only_there`.
- **`scope-writes-taken-scratch`** (`sim-isa-armv8m` translate/flags.rs, `Emitter::save_carry`): a flag-clobbering
  scope's code reads and writes no scratch register but those its instruction took before the scope, so that the one the
  save of C takes, a free one, holds nothing the scope or the code after it reads
  ([flags-in-registers.md](../lean-code/flags-in-registers.md)). No type carries it: a body names its registers inside
  `x86!`, by number (eax, ecx, and edx of the divides and the shifts by a register) or through an `Rd` it captured, which
  may outlive its `free`; the scope's register set as an argument at its 52 sites would be a second record beside the
  emitter's own. Exit: that argument, if a body ever needs a register its instruction doesn't take. Tests:
  `a_carry_kept_across_a_clobbering_scope_is_exact_at_each_stop_resume_and_fault`, over random programs against block
  cap 1 with one encoding or more of each family of clobbering scopes between a setter and a reader of C; the unit tests
  of `translate::tests::carry`. The ISA vectors don't reach a save: a vector is one instruction before the block's end,
  where every flag is kept.
- **`no-boundary-in-a-stage`** (`sim-isa-armv8m` translate/memory.rs, `Emitter::load_multiple` and
  `Emitter::write_cold`): no boundary lies inside a stage: the ISA ends each stage it opens (`BlockOut::unstage`) in the
  same instruction, before the next boundary, where a stepping version leaves and is entered at the context's base;
  and a cold label is jumped to and bound only at the depth where it was made: the ISA jumps to a `ColdLabel` from the
  code that made it and binds it only through `BlockOut::bind_cold`. No type carries either: `BlockOut::stage` gives a
  `Stage` that only `unstage` takes, but Rust lets a value be dropped unused, and a boundary lies between two
  instructions, which `BlockOut` doesn't tell apart; `ColdLabel` is `Copy`, and its `label()` hands out the dynasm
  label, which any code can jump to or define. The rest of the depth is carried by `BlockOut`: the code writes it only
  through `stage` and `unstage`, `bind_cold` writes a cold path at its label's depth, and every exit drops the depth
  first ([budget-register.md](../lean-code/budget-register.md)). Exit: a stage taken as a closure over the emitter,
  and jumps to a cold label written by `BlockOut`, if a second ISA stages values or writes cold paths. Tests:
  `a_stop_at_each_boundary_between_loads_of_several_words_is_exact` (LDM, LDRD, and POP from the flash, the RAM, and
  the slow path, a stop and a resume at each boundary against cap 1),
  `a_stop_and_a_resume_after_a_stage_run_at_the_context_s_base`, and
  `the_accesses_inside_a_stage_reach_the_context_and_a_fault_there_drops_it`.

## Added and deleted
Added: `sim-engine`, `Translate` and `BlockOut` in `sim::exec`, the Emitter, the block code, the sixteen emitters
and effects, the tests. Kept: `Armv8m::reset` (reset.rs, plain Rust) and `it.rs` (`ItState`, `Cond`, which the block code uses), off
feature 5's deletion list. Deleted in
feature 5: the interpreter, the old decoders and lowering, `sim::ir`, and the description IR.
