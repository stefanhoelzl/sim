# The translator

Crates: `sim`, `sim-engine`, `sim-arch-armv8m`, `sim-macros`
Read first: [coding guidelines](coding-guidelines.md)

The translator compiles a block of guest instructions into x86-64 at its first execution, keeps it in an arena of
executable memory, chains it to the blocks it branches to, and runs it in place against the core's state and memory.
An architecture describes each instruction of its ISA once, with the code that translates it; the engine knows no
instruction. The split keeps one engine for every architecture, and the code exact: every state firmware can observe at
an instruction boundary is the one the architecture's manual defines.

```text
 sim-macros ──generates──► sim::desc ◄──describes── sim-arch-armv8m ──implements─► sim::exec
 #[instruction]            decode tables             descriptions, block code,      Translate, BlockOut,
 #[encoding], x86!         Instance                  Emitter                        enc
                                                                                         ▲
                                                     sim-engine ──runs a Translate───────┘
                                                     arena, cache, stubs, run loop
```

- `sim-macros` turns an ISA's descriptions into decode-table entries and one decode function per encoding, and `x86!`
  into assembly.
- `sim::desc` holds what an ISA author writes against and the decode tables computed at compile time.
- `sim::exec` holds the contract between an architecture and the engine: `Translate`, which an architecture implements,
  and `BlockOut`, which the architecture writes a block into; `enc` writes the shortest encodings of the forms the
  emitters use most.
- `sim-arch-armv8m` describes the Armv8-M instructions and writes their blocks with its `Emitter`.
- `sim-engine` holds the arena, the translation cache, the stubs, the code's stack with the context, and the run loop,
  and has the only `unsafe` of the engine, in one module.

## Concepts
- **Block**: the instructions from a key up to and including a branch, a write of the PC, or a raise, at most the
  architecture's cap (Armv8-M: `BLOCK_CAP`, 48); a block ends before an instruction whose fetch faults.
- **Key** (`BlockKey`): the PC and the architecture's key word, whatever else the block's code depends on. Armv8-M's
  word is ITSTATE in bits 7:0 and `EPSR.T` in bit 8.
- **Instance**: an instruction decoded for the translator (`Instance`), a `Copy` value of its word, its effects, its
  cost class, and the function that writes its code.
- **Effects**: what an instance does besides its registers, from its decoded arguments: the flags it reads and writes,
  and whether it accesses memory, writes the PC, or sets ITSTATE.
- **Boundary**: the place between two instructions of a block.
- **Context**: the engine's words the code reads and writes, over the code's stack: the budget, the exit's PC and
  reason, the indirect table, the memories' host addresses, and, on a chip that lists an interceptor, the limits of the
  accesses ([access site](access-site.md#the-limits-of-a-chip-that-lists-an-interceptor)).
- **Budget**: the cycles left before the run's deadline, less one, less the max of the block that runs.
- **Max**: the cycles of a block's most expensive exit.
- **Exit**: where a block's code leaves: to another block, or to the engine with an `ExitReason`.
- **Stepping version**: a block's second translation, which checks the deadline at each boundary
  (`Translate::translate_stepping`); a run whose deadline falls inside a block goes on in it.

## How it works
### The run
```text
 run ──► key of the state ──► cache ──miss──► Translate::translate ──► BlockOut::finish ──► arena
  ▲                            │ hit
  │                            ▼
  └── ExitReason ◄── entry stub ──► block ──► chained blocks ──► exit stub
```

A run asks the architecture for the key of the core's state (`Translate::key`) and looks it up in the translation cache.
On a miss, the architecture writes the block's code into the engine's one `BlockOut`, and the engine places the bytes in
the arena and records them in the cache. The entry stub enters the block from Rust; the block runs, and its exits jump
to the next blocks without Rust, until one exit needs Rust: a chain not yet patched, a miss of the indirect table, a
fault, a raise the architecture decides in Rust, a block whose max doesn't fit the budget, or the deadline. The exit
stub returns to Rust with the exit's reason, and the run goes on or ends.

### Descriptions and decoding
An architecture describes an instruction of its ISA as a struct of its decoded arguments with an
`#[instruction(isa = I)]` impl. The impl holds one `#[encoding(pattern)]` decode function per encoding, in plain Rust,
and the instruction's translation: `emit`, `effects`, and `cost`. `#[instruction]` makes the instruction's entry of the
decode tables and one lowering per encoding. A lowering decodes a word to an `Instance`, whose function decodes the word
again where it writes the code, into a value on the stack. A `const` computes the decode tables from the ISA's
instruction list; in every entry the most specific pattern wins. The rustdoc of `sim::desc` describes the language, and
that of `sim_arch_armv8m::descriptions` the Armv8-M descriptions.

### A block, written
The architecture writes a block in three passes over a fixed array of the cap:

1. **Form**: fetch and decode each instruction, decide its plan, and note its effects, its cost, and its ITSTATE. A word
   no description matches raises UNDEFINSTR after its condition test. The core model's table resolves an UNPREDICTABLE
   case as the architecture writes the block (`Armv8m::with_unpredictable`).
2. **Liveness**: a backward pass gives each instruction the flags it writes that a later one reads. Every flag lives
   before an instruction that may leave the block: an access, a PC write, a raise, or any instruction inside an IT
   block.
3. **Emit**: the block's check of the budget against its max (`BlockOut::begin`), then each instruction's code through
   the `Emitter`, then the block's exit.

An IT block stays inside a block; a block cut at the cap inside an IT block carries ITSTATE in the next block's key. A
block entered with `EPSR.T` 0 raises INVSTATE.

### The code's registers
| Register | Holds |
|---|---|
| rsp (`BlockOut::CONTEXT`) | the context's base, less the stack's depth |
| r14 (`BlockOut::STATE`) | the address of the core's state |
| r15 (`BlockOut::BUDGET`) | the budget |
| `rax`, `rcx`, `rdx` | scratch, none kept across an access or an exit |
| `rsi`, `rdi`, r8 to r13, `rbx`, `rbp` | the architecture's map (`Translate::save_map`), Armv8-M's R0 to R7, SP, and LR |

The entry stub saves the callee-saved host registers, loads the map's registers from the state and the budget from the
context, and moves rsp to the context's base, the top of the code's stack. The exit stub stores the budget and the
map's registers and restores the host's stack. Armv8-M's R8 to R12 live in their state words, and a read of R15 is the
constant of the instruction's address plus 4.

The stack's depth has one owner, `BlockOut`. Only `BlockOut::stage` and `BlockOut::unstage` move rsp, for a stage of
64 bytes where a load of several words keeps its values until its last access; a call's pushes count in the same depth.
A context access is at its offset plus the depth. A `ColdLabel` carries the depth of the code that made it, and
`BlockOut::bind_cold` writes its cold path at that depth. Every exit drops the depth first, so the code leaves at the
context's base.

### The budget
A block's first code takes its max off the budget, `sub r15, max ; js partial`. Each exit gives back what it costs
less than the max, one `add`; a fault gives back the max less the cycles before its instruction. No exit checks the
budget. Where the max doesn't fit, the block's partial exit gives it all back, and the engine goes on in the block's
stepping version, which leaves at the first boundary the deadline reaches. So a run stops at the first instruction
boundary at or after its deadline.

Costs are static: an instruction charges its cost class's cycles, a failed condition too, and a taken branch or a
write of the PC adds the refill. The max counts a raise where it costs more than the instructions after it (Armv8-M: a
load of the PC from an unaligned address, a write of SP below its limit). Block cycles saturate at `BlockCycles::MAX`,
2^23 - 1, since an access passes them in its access word and the code changes the budget by a sign-extended 32-bit
immediate.

### Exits and chaining
| Exit | Code | The engine |
|---|---|---|
| direct | a 5-byte `NOP`, then a jump to the unchained exit | writes `jmp rel32` to the target's block over the `NOP` at the first use (`Unchained`) |
| indirect | a probe of the indirect table, by the PC alone | fills the table's entry on a miss (`Miss`) |
| raise of an exception | the exception in the state, then a direct exit to the state's key | chains it as a direct exit |
| branch the table can't take | the target in the context | goes on with the block of the state (`Lookup`) |
| change of the core's state | the state written, the PC where the core goes on in the context | asks `Translate::execution` what the core does there, which first takes an exception that's due ([interrupts](interrupts.md#taking-an-asynchronous-exception)) (`State`) |
| fault | the max less the cycles before the instruction given back | hands the fault to `Translate::fault` (`Fault`) |
| partial | the max given back | compiles the stepping version and patches the check's `NOP` to it (`Partial`) |
| step | at a stepping version's boundary | ends the run, its budget spent (`Step`) |
| end or ask | from the cold copy of an instruction whose access ended the run or asked for the engine ([the early end](agenda.md#the-early-end)) | asks `Translate::execution`, and ends the run where the access did (`Ended`) |
| change of code | after an access that changed translated code, by a jump the access patches over its instruction's end ([the patched exit](access-site.md#the-patched-exit)) | completes the state with `Translate::stopped`; the key check flushes the cache (`CodeChanged`) |

The indirect table holds 4 096 entries of a PC and a host address. Its key is the PC alone: a PC write ends any IT
block, and a branch that changes the instruction set state to `EPSR.T` 0 raises before the lookup (`Raise::Target`). The
arena is below 2 GiB, so a chained jump's rel32 reaches any block from any other.

### The host flags
Besides `BlockOut`'s own code, only a scope of the architecture writes an instruction that changes the host flags:
`x86!` and the encoder (`enc`) write such an instruction only into an `AssembleFlags`, which the architecture gives to
its flag setter and its flag-clobbering scope; anywhere else it's a compile error (`x86_flags_outside_set_flags`,
`enc_flags_outside_a_flag_scope`). The architecture tracks where each flag is and drops what no later instruction reads;
the rustdoc of [`translate::flags`](../../crates/sim-arch-armv8m/src/translate/flags.rs) describes how.

### Compiling allocates nothing
Once the translator is warm, compiling a block allocates nothing, as the rest of a run doesn't
([coding guidelines](coding-guidelines.md#runtime-hygiene)):

- an `Instance` is a `Copy` value, which a block's item keeps, with no box per instruction;
- the architecture keeps a block's lists (its items, its cold paths) in fixed arrays the cap bounds;
- `BlockOut` reserves room for its code bytes, labels, and exits for a block of the largest size, and keeps them
  from block to block (`BlockOut::clear`);
- the translation cache reserves a slot for each 64-byte line of the arena, the most blocks it holds, and the table of
  the stepping versions' boundaries one per 48 bytes, and a version whose boundaries don't fit flushes the arena first.

### Exactness
- An instruction makes every access before its first register write. A load of several words stages them on the stack
  until its last access. A fault so leaves the registers and ITSTATE as before the instruction, the stores before it
  done, the PC at the instruction, and its cycles uncharged.
- Before an access, the flags and ITSTATE go to their state words, and the access keeps the map's registers. The
  access serves plain bytes in the code and calls the engine's helper for the rest ([the access site](access-site.md)).
- Every exit leaves the state exact, but for the map's registers, which the exit stub stores.
- An access that changes translated code leaves at the next instruction, every flag in its state word; the boundary's
  word holds ITSTATE alone, from which `Translate::stopped` completes the state.

## Guarantees
- A run stops at the first instruction boundary at or after its deadline, with the state, the memory, and the cycles of
  the run at block cap 1, where every instruction is a block.
- No address of the generated code is writable and executable at once.
- Compiling and running allocate nothing once the translator is warm.

## Invariants not enforced by types
The access site's are in [access-site](access-site.md#invariants-not-enforced-by-types). The invariants of one crate
are in its rustdoc: `stub-labels-resolve` in [`sim-engine`'s stubs](../../crates/sim-engine/src/stubs.rs); `nop-exit` in
[`sim-engine`'s arena](../../crates/sim-engine/src/arena.rs); `code-discarded` in
[`sim-engine`'s unsafe module](../../crates/sim-engine/src/native.rs); `three-scratch`, `address-in-rax`, `cold-paths-bounded`,
`dropped-flag-unread`, `flags-stored-at-a-changed-exit`, `loc-byte-valid`, and `scope-writes-taken-scratch` in
[`sim-arch-armv8m`'s block code](../../crates/sim-arch-armv8m/src/translate/mod.rs).

- **`block-fits-arena`** (`sim-engine` lib.rs, `Engine::place`): a block, or a block's stepping version, fits the arena
  emptied of every block. No type carries it: the engine learns a block's size once the architecture writes it; the
  smallest arena, 512 KiB, holds the largest block of the cap with its stepping version past the stubs and the routines
  on a chip with one read-write memory; more memories take a larger one, such as a translator's own of 64 MiB. Exit: a
  cap in bytes, if an emitter ever writes far more. Tests:
  `a_block_of_the_cap_of_the_longest_emitter_fits_the_smallest_arena_past_the_stubs`,
  `the_longest_block_and_its_version_fit_the_smallest_arena`, `a_full_arena_flushes_the_cache`.
- **`exit-reason-word`** (`sim-engine` lib.rs, `Engine::execute`): the reason word the code leaves in the context is
  an `ExitReason`. No type carries it: the code writes a `u32`; only `BlockOut`'s exits and the stubs write it, each an
  `ExitReason as u32`. Exit: none needed while they're the only writers. Tests: every engine test ends its runs
  through each exit; `an_exit_reason_word_names_its_reason`.
- **`block-labels-resolve`** (`sim-engine` lib.rs, `Engine::place`): the block's code defines every label it jumps to,
  by the architecture's emitter or by the block's exits. No type carries it: `dynasm-rs` checks its dynamic labels when
  it finalizes the code. Exit: none needed while the emitters are the architecture's own code. Tests:
  `a_label_that_is_never_defined_fails_the_finish` (`sim`), the ISA vectors, and the cut properties, which compile every
  emitter's paths.
- **`redecode-succeeds`** (`sim-macros` instruction.rs, the `EMIT` of each lowering): the word an instance holds decodes
  again where the architecture writes its code. No type carries it: the lowering decoded the same word to the instance,
  and the decode function of an encoding is a pure function of the word; keeping the decoded value would need a box per
  instruction, or a type per instruction in a block's list. Exit: none needed while decode functions are pure. Tests:
  the `effects` test of each encoding writes its instances; the ISA vectors run them.
- **`exit-within-max`** (`sim` exec/block.rs, `BlockOut::less_than_max`): no exit of a block costs more than the max the
  architecture gives `BlockOut::begin`. No type carries it: the architecture computes the max from the formed items
  before it emits, and the emitters name each exit's cycles as they write it. Exit: the emitters' exits taking their
  cycles from one list, the one the max comes from, if another architecture repeats the rule. Tests: the
  `exits_within_max` test of each encoding, which writes blocks and stepping versions of its samples under each kind of
  resolution and of cost; `no_exit_of_invstate_costs_more_than_its_block_s_max`.
- **`no-jump-into-a-patch`** (`sim-arch-armv8m` translate/mod.rs, the `unsafe impl Translate`): no jump lands inside the
  5 bytes past the end of an instruction whose access may change translated code, where the access patches a jump to its
  exit, and those bytes lie in the block's code. No type carries it: the assembler knows a label's offset only once the
  code binds it. It holds because a jump lands on an instruction's start or past a jump of its own instruction, every
  jump to a label takes 5 bytes or more, and the block's exit follows the last instruction. Exit: padding the code of an
  instruction that breaks it. Tests: the `no_jump_into_a_patch` test of each encoding, in and out of IT blocks;
  `no_jump_lands_inside_the_patch_of_a_boundary_of_little_code`, over the native shifts and multiplications and the
  short encodings beside each other and beside instructions that jump;
  `the_patch_check_sees_the_jump_targets_of_the_samples`.
- **`no-boundary-in-a-stage`** (`sim-arch-armv8m` translate/memory.rs, `Emitter::load_multiple` and
  `Emitter::write_cold`): no boundary lies inside a stage: the architecture closes each stage it opens
  (`BlockOut::unstage`) in the same instruction, before the next boundary, where a stepping version leaves, and where
  the engine enters it, at the context's base; and the architecture jumps to a cold label and binds it only at the depth
  of the code that made it: the architecture jumps to a `ColdLabel` from the code that made it, and binds it only
  through `BlockOut::bind_cold`. No type carries either: `BlockOut::stage` gives a `Stage` that only `BlockOut::unstage`
  takes, but Rust lets code drop a value unused, and `BlockOut` doesn't tell boundaries apart; `ColdLabel` is `Copy`,
  and its `label()` hands out the `dynasm` label, which any code can jump to or define. `BlockOut` carries the rest of
  the depth. Exit: a stage taken as a closure over the emitter, and jumps to a cold label that `BlockOut` writes, if a
  second architecture stages values or writes cold paths. Tests:
  `a_stop_at_each_boundary_between_loads_of_several_words_is_exact`,
  `a_stop_and_a_resume_after_a_stage_run_at_the_context_s_base`, and
  `the_accesses_inside_a_stage_reach_the_context_and_a_fault_there_drops_it`.

## Limits
- The host is Linux x86-64 with BMI2 and SSE4.1: `Translator::new` refuses a host without one of them, and another host
  fails to compile with a message that names the mapping it needs. A port adds one implementation of the code's memory in
  [native.rs](../../crates/sim-engine/src/native.rs).
- One translator runs the cores of one value of the architecture and one chip type: its blocks hold the costs, the cap,
  and the resolutions of the first core it runs. Nothing checks a core of another value of the architecture.
- An arena holds 512 KiB to below 2 GiB, 64 MiB by default; a full arena flushes every block.

## Decisions
- The engine knows no instruction; the architecture writes each block through `Translate`. Why: one engine for every
  architecture, and the unsafe code generation in one module of the engine and one `unsafe impl` per architecture.
- An instruction declares its effects in plain Rust beside its `emit`, and a test compares the two. Why: the block code
  plans liveness and the UNPREDICTABLE cases before it writes any code.
- A static map of guest registers to host registers. Why: no register allocator.
- A block holds at most 48 instructions. Why: the cap bounds a block's compile work and its fixed arrays; results and
  cycles don't depend on it, since each instruction charges its own cycles.
- A block checks the budget once, against its most expensive exit, and each exit gives back the difference. Why: no
  exit checks the budget.
- The budget lives in r15, and the code reaches the context through rsp. Why: a register removes the chain of
  read-modify-writes through one memory word across all blocks.
- A direct exit is a `NOP` patched to a `jmp` at its first use. Why: one write of the arena chains it, and the site
  holds no branch the host ran before.
- The core model's table resolves the UNPREDICTABLE cases as the architecture writes the block. Why: the core model, not
  the architecture, says what its implementation does, and the code holds only the resolution.
- An instance decodes its word again where the architecture writes its code. Why: compiling allocates nothing, and a
  block's list holds one type.
