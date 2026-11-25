# Spike: one evaluator of the IR: handlers per form (threaded) and blocks, one backend

Study only; nothing merges. Worktree branch `worktree-agent-af469410213889d35`, based on `re-write` efec4b42a.
dynasm-rs 3.2.1, rustc 1.99.0, x86-64 Linux (Zen 4). Ir = callgrind instructions of the benchmark window (BKPT #1 to
BKPT #2, `--toggle-collect=*window*`), release profile, one thread, the gate build of tools/bench/build.py (key
e33c2fad7). The interpreter column is the same binary (`SIM_HT=interp`). Result files: `spikes/handlers-results/`
(TSVs, scripts, outputs, two disassembled handlers).

## Short answer
- **It works, exactly, and the split is small.** The ISA's one lowering takes a mode bit: off, it emits today's IR
  bit for bit (the interpreter and all 251 existing tests unchanged); on, parameter fields become holes
  (`Op::Param`) and registers are read and written by a run-time index (`Op::GetAt`, `Op::SetAt`). The form key is
  the holed IR itself, so sharing a handler is sound by construction: a field left as a constant only costs forms.
  The lowering change is about 110 changed lines in `lower/` (38 register call sites, 28 parameter sites) plus 46
  lines of helpers and 32 for the per-instruction entry; the IR gains 3 ops.
- **Few forms.** CoreMark uses 147 forms (2 151 instances), the 19 Embench kernels 64 to 225 each, all 20
  together 393. The whole T32 encoding space (every 16-bit and all 402 M 32-bit encodings) lowers to 1 019 forms
  outside IT blocks and 12 732 with all 15 IT conditions (783 per condition); no instance needed more than 11 parameters.
- **The handler tier runs at 10.5 to 24.8 Ir per guest cycle (21 to 30 per guest instruction), 12 to 16x fewer
  than today's interpreter (144 to 336 per cycle)**, with the budget checked per instruction, compile included, and
  the same final state, memory and guest cycles as the interpreter on all 20 benchmarks and the conformance suite.
  A handler compiles in about 19 k Ir (lazily at a form's first instance); a new instance costs about 3 k
  (lowering 1.9 k, record and map). All forms of a benchmark cost 1.2 to 4.3 M Ir; all 12 732 forms of the ISA at
  start-up would cost about 240 M Ir (19 M without the IT-block forms).
- **The block tier, same backend, parameters folded, gains only 15 to 36 % over the handlers** (8.9 to 19.8 Ir per
  cycle), because this backend keeps guest registers and flags in the state words and allocates nothing across
  instructions: the per-instruction dispatch (about 7 host instructions) and record loads are all it removes. A
  block costs 113 k Ir (CoreMark, lowering 19 k, compile 94 k), so it pays back after about **1 200 to 2 000
  executions** against the handlers (not 41 to 94 as against the interpreter).
- **For the human:** the handler tier is a first tier good enough that the next tier has to earn its place: a
  block tier is worth having only with what the handlers can't do (registers and flags kept in host registers across
  instructions, dead flag stores removed, regions), and its threshold moves from tens to about a thousand
  executions. See "Decisions for the human".

## What was built
- **IR** (`sim/src/ir.rs`): `Op::Param { dst, index, value }` (the `index`-th parameter, with this instance's value,
  so every evaluator but the handler tier reads it as a constant), `Op::GetAt`/`Op::SetAt` (a state word by run-time
  index), `Op::shape()` (the op with its value cleared), `Unit::build_with(params, ..)`, and `InstrBuilder::param`,
  `get_p`, `set_p`: with parameters off they emit `Const`, `Get`, `Set`, so `Unit::build` and the interpreter see
  today's IR. The interpreter and the conformance reference got the three ops (3 lines each).
- **ISA trait** (`sim/src/exec.rs`): `translate_instruction` (one instruction, built with parameters, without
  labels: what the handler tier compiles per form and records per instance) and `key_slots` (the state words the
  translation key reads besides the pc, with masks: ITSTATE 0xFF and EPSR.T 1 for Armv8-M, `Mode` 1 for the test ISA).
  `Slot` gained `'static`.
- **Lowering** (`sim-isa-armv8m/src/lower/`): `ir.get(slot(r))`/`ir.set(slot(r), v)` became `get_p`/`set_p` (38 sites);
  the parameter fields became `ir.p(..)`, or `shlp`, `andp`, `fieldp`, `rorp` and the like (28 sites, `ops.rs` +46
  lines). The test ISA's `Get`, `Set`, `Pc` and branch targets are parameters too, so the conformance suite runs
  `GetAt`, `SetAt` and `Param` through the handler tier.
- **Backend** (`sim-engine-handlers/src/backend.rs`, 1 147 lines with the stubs): IR ops to x86-64 with dynasm-rs.
  Pinned: rbx the state words, r12 the current record, r14 the context, r15 the budget left (R28). Temporaries: a
  linear scan per instruction over 8 registers (esi, edi, r8d-r11d, r13d, ebp), then stack slots; rax, rcx, rdx
  scratch. Constants fold (both operands constant, constant select and branch, constant loads from read-only regions);
  dead pure ops are dropped (round 2). Memory: the first region inline (alignment test, `lea`/`cmp`/`ja`, the
  region pointer from the context, the access), the other regions and the address space's own `read`/`write` in
  cold code, live caller-saved temporaries saved around the call. Exits per op: conditional branches to cold stubs
  that charge and dispatch; a fault after a charge restores r15. No allocation across instructions.
- **Handler tier** (`src/lib.rs`): a record per instance (handler address, two chain cells `next` and `taken`, cost,
  address, next pc, a `stable` flag, the masked key, up to 32 parameter words; 192 bytes). A handler checks the
  budget (`test r15, r15; jle`), runs its ops with parameters read from `[r12 + 64 + 4i]` and registers as
  `[rbx + idx*4]`, charges `[r12 + 24]`, and jumps to the next record's handler through the cell (5 instructions),
  or through the full dispatch (a table indexed by pc offset, the key slots compared, about 14) when the target is
  computed or the instance writes a key slot (IT blocks, BX). An empty cell returns to Rust once, which makes the
  record, fills the cell and re-enters. Forms are looked up by the holed IR (`HashMap<Vec<Op>, handler>`).
- **Block tier**: `Isa::translate` (today's units, parameters as constants) compiled by the same
  `Emitter::instruction`, one label per instruction, intra-unit branches as jumps, exits through per-exit cells.
  Blocks are installed in the same records, so both tiers chain into each other (the spike runs one tier at a time:
  `Tier::Blocks` compiles every unit at its first execution).
- **Measurement**: `examples/hbench.rs` (the protocol of `bench.rs` without FIFOs, the window in its own function,
  digests, `SIM_HT_COUNT` counts guest instructions, `SIM_HT_FORMS` writes form hashes, `SIM_HT_DUMP` writes each
  form's code and IR), `examples/census.rs` (the whole encoding space, 8 threads).

Encoder: **dynasm-rs** (named in decisions.md for measurement). Its x64 mode has no relocations to absolute
addresses, so jumps to the shared stubs are hand-encoded rel32 (two 5-line helpers); it encodes dynamic registers
with a redundant REX prefix (size only). The backend spike's own encoder lives in a different IR's tree; iced-x86
was not tried (its assembler is heavier per instruction).

### Shape and parameter fields (Armv8-M)
- **Shape** (the lowering branches on them, so they stay Rust values): the instruction family and its op; the S bit;
  every register compared to PC or SP (rd, rn, rm, rt: a PC read becomes a pc parameter, an SP write aligns); the
  operand kind and whether an immediate has a carry-out; the shift kind and the amounts it special-cases (LSL #0,
  LSR #32, ASR clamped); the addressing mode (offset kind, index, writeback, PC base); access width and sign; the
  LDM/STM list length and where PC and SP sit in it; the multiply, DSP, extend, saturate and parallel variants; a
  branch's condition; ITSTATE's condition and whether in a block; CBZ or CBNZ; MRS/MSR's special register and mask;
  hints and exceptions.
- **Parameters** (`p`, `get_p`, `set_p`): register numbers as slot indices; data-processing immediates and their
  carry-out value; shift amounts, rotations, bit-field lsb, width and masks, saturation bounds; memory offsets and the
  exclusive immediate; MOVT's half; every value derived from the instruction's address (PC reads, literal base, branch
  targets, link value, a sync's next pc, an exception's own pc, TBB/TBH's base); ITSTATE's current and advanced
  values.
- **Left constant**: the system instructions' fields (system.rs, 2 sites changed), the DSP lane constants, LDM/STM
  offsets (from the position in the list, so shape anyway), the refill cost (an ISA constant).
- **Form key**: the `Vec<Op>` of the instruction built with parameters, each `Param`'s value cleared (`Op::shape`);
  cost and length go into the record. A parameter's index is the order of the `p` calls, which equal shape makes
  equal.

## Correctness
- Executor conformance suite (every case, one run and every-cycle slicing): passes on both tiers
  (`tests/conformance.rs`); mutating the handler's budget test (`jle` to `jl`) fails 5 cases.
- CoreMark and the 19 Embench kernels of the gate build: the same stop, self-check, window and total cycles, r0,
  output, state digest and SRAM digest as the interpreter on both tiers, 60 of 60 runs (`correct.txt`), before and
  after the dead-op pass. Both tiers count the same guest instructions per window (`count.txt`).
- Not covered: faults on the benchmarks (none occur; the suite covers them), MMIO (no peripheral regions in the
  CPU-only machine).

## Numbers

### Host instructions per guest cycle and per guest instruction (window, round 2; `table.txt`)
"blocks-x" subtracts the window's lowering and block compilation (large only on CoreMark: 16.7 M of 66 M; elsewhere
at most 2 %); the handler columns include their lowering and compile (at most 4 % of a window, CoreMark).

| Benchmark | guest cycles | guest instr. | interp /cycle | handlers /cycle | blocks-x /cycle | interp /instr. | handlers /instr. | blocks-x /instr. | Cranelift-x (wasm.md) /cycle |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| coremark | 4.35 M | 2.79 M | 211.9 | 17.7 | 11.4 | 330.8 | 27.6 | 17.7 | 8.2 |
| aha-mont64 | 3.96 M | 3.30 M | 336.3 | 22.4 | 17.2 | 402.6 | 26.8 | 20.6 | 10.1 |
| crc32 | 4.70 M | 2.79 M | 167.9 | 13.2 | 9.3 | 283.4 | 22.2 | 15.6 | 10.9 |
| cubic | 4.78 M | 3.68 M | 281.0 | 21.9 | 17.2 | 365.4 | 28.5 | 22.3 | 24.2 |
| edn | 4.76 M | 2.81 M | 209.7 | 15.2 | 11.2 | 354.8 | 25.6 | 18.9 | 6.3 |
| huffbench | 4.25 M | 2.60 M | 222.9 | 15.9 | 13.0 | 364.3 | 25.9 | 21.2 | 14.9 |
| matmult-int | 5.75 M | 3.30 M | 193.7 | 14.4 | 10.7 | 337.5 | 25.1 | 18.6 | 5.1 |
| minver | 4.59 M | 3.37 M | 265.7 | 22.2 | 17.9 | 361.8 | 30.2 | 24.3 | 29.5 |
| nbody | 3.15 M | 2.47 M | 286.9 | 21.4 | 16.6 | 365.7 | 27.3 | 21.2 | 21.9 |
| nettle-aes | 4.05 M | 2.96 M | 212.0 | 16.1 | 10.9 | 290.7 | 22.1 | 15.0 | 6.2 |
| nettle-sha256 | 3.69 M | 2.67 M | 214.1 | 15.3 | 10.4 | 296.7 | 21.2 | 14.4 | 6.5 |
| nsichneu | 4.62 M | 2.77 M | 225.2 | 15.2 | 12.2 | 375.8 | 25.4 | 20.4 | 11.5 |
| picojpeg | 4.82 M | 3.34 M | 237.0 | 17.0 | 12.4 | 342.1 | 24.6 | 18.0 | 11.4 |
| qrduino | 4.06 M | 2.98 M | 256.1 | 18.7 | 13.9 | 348.8 | 25.5 | 18.9 | 12.0 |
| sglib-combined | 3.98 M | 2.36 M | 214.7 | 14.7 | 11.5 | 362.6 | 24.8 | 19.5 | 10.5 |
| slre | 3.64 M | 2.29 M | 237.3 | 16.1 | 12.9 | 377.6 | 25.6 | 20.5 | 13.2 |
| st | 4.09 M | 3.35 M | 309.8 | 24.8 | 19.8 | 378.7 | 30.4 | 24.2 | 28.8 |
| statemate | 3.17 M | 1.52 M | 144.0 | 10.5 | 8.9 | 300.5 | 22.0 | 18.6 | 10.7 |
| ud | 4.57 M | 2.97 M | 212.5 | 16.0 | 12.1 | 326.7 | 24.5 | 18.6 | 12.7 |
| wikisort | 2.63 M | 1.76 M | 255.9 | 19.9 | 15.9 | 381.9 | 29.7 | 23.8 | 21.6 |

- References: the legacy Cranelift JIT 5.3 Ir per cycle; our earlier own backend about 9 per guest instruction with
  the frame of that time (startup.md section 2). Round 1 (before the dead-op pass, `r1/`): handlers 10.6 to 25.7 per
  cycle; the pass gains 0 to 5 % on the handlers.
- Where a handler's host instructions go (`add-sp-form.s`, `ADD SP, SP, #28`, 14 on the hot path): budget test 2,
  register by index 2 (`mov ecx, [r12+off]; mov esi, [rbx+rcx*4]`), the add with the immediate from the record 2,
  the SP alignment and store 3, charge 1, chained dispatch 5 (`mov rax, [r12+8]; test; je; mov r12, rax;
  jmp [rax]`). `ldrb-form-r1.s` (`LDRB rt, [rn, #imm]`): 18, of them 5 for the inline region check.
- Soft-float rows (cubic, minver, nbody, st, wikisort) are the worst for both tiers: their IT-block instructions write
  ITSTATE, so they never chain through a cell and take the full dispatch (table, two key compares) each time.

### Forms
| Set | forms | instances (records) | most parameters |
|---|---:|---:|---:|
| coremark | 147 | 2 151 | 10 |
| 19 Embench kernels, each | 64 to 225 | 198 to 2 597 | 8 to 11 |
| all 20 benchmarks together | 393 | | |
| whole encoding space, ITSTATE 0 (16-bit 357, 32-bit 787, 125 shared) | 1 019 | 402.7 M encodings | |
| whole encoding space, one IT condition (EQ, last in block) | 783 | | |
| whole encoding space, ITSTATE 0 and all 15 IT conditions (last in block) | 12 732 | | |
| EQ not last in block (ITSTATE 0x04, 0x0C) | 680, all among the 783 of EQ last | | |

(`forms.txt`, `census-*.txt`; the census hashes form keys the same way as the executor, and every one of the 393
benchmark forms is in the full census. The census uses the model's cost table: the refill is a constant of the IR, so a
branch's form depends on it; with another table 42 branch forms hashed differently. Positions other than the last in a
block add no forms, and 16-bit instructions in a block form fewer, as they set no flags.)

### Compile cost (whole runs, inclusive Ir; `cost.txt`)
| | coremark | cubic | crc32 | nettle-aes |
|---|---:|---:|---:|---:|
| handler: compile per form | 18.5 k | 19.4 k | 18.2 k | 19.9 k |
| handler: lowering per instance (`translate_instruction`) | 1.9 k | 1.7 k | 2.1 k | 2.0 k |
| handler: all forms of the run (lazy) | 2.7 M | 4.2 M | 1.2 M | 1.9 M |
| block: compile per block | 94 k | 45 k | 72 k | 166 k |
| block: lowering per unit (`translate`) | 19 k | 9 k | 13 k | 34 k |
| block: guest instructions per block | 9.8 | 4.9 | 6.4 | 17.9 |
| block: compile per guest instruction | 9.6 k | 9.3 k | 11.2 k | 9.3 k |

- A new instance also pays its record and map insert, about 1 k (coremark: 1.5 M map insert and rehash for 2 151).
- At start-up, all 12 732 forms would cost about 240 M Ir at 19 k each (not run: the per-form cost is flat, the
  census gives the count); all 1 019 forms outside IT blocks 19 M.
- References: our earlier backend 57-59 k per block (backend alone, legacy IR); the interpreter's program build 4-6 k
  per unit; Winch 1.6-2.6 M, Cranelift 6.9-7.6 M per unit (wasm.md).
- Code size on these four rows: 18 to 59 kB of handlers and stubs (mean 262 bytes per form on crc32, median 176, cold paths
  included); blocks 46 to 435 kB.

### Break-even
- Interpreter to handlers: a new instance costs about 3 k Ir plus its form's 19 k once (coremark: 14.6 instances per
  form, so about 4.3 k per instance); it saves about 300 Ir per execution against the interpreter (330 to 28 per
  instruction). It pays back after about 14 executions, and the interpreter's own translation (about 2 k per
  instruction, 19 k per unit) is spent anyway, so in effect from the first or second execution: there is no reason
  for an interpreter before the handlers.
- Handlers to blocks, N = (lowering + compile per block) / (guest instructions per block x (handler - block Ir per
  instruction)):

| Benchmark | cost per block | instructions per block | saving per instruction | break-even executions |
|---|---:|---:|---:|---:|
| coremark | 113 k | 9.8 | 9.9 | about 1 200 |
| crc32 | 85 k | 6.4 | 6.6 | about 2 000 |
| cubic | 54 k | 4.9 | 6.2 | about 1 800 |
| nettle-aes | 200 k | 17.9 | 7.1 | about 1 600 |

(Taking each block as run to its end; early exits make it later.)

### Size (code lines, `wc -l`, rustfmt)
| Part | lines |
|---|---:|
| backend: emitter, allocation, folding, dead ops, memory paths, exits (both tiers) | about 1 040 |
| backend: stubs (entry, exit, full dispatch, cell misses, budget, fault) and jump helpers | about 105 |
| handler tier: records, forms, run loop, helpers, measurement hooks (`lib.rs`), shared with the block tier | 547, of it about 25 block-only |
| block tier beyond the shared parts: `Mode::Block` in the emitter, `compile_block`, cells | about 90 |
| executable memory | 70 |
| lowering change (`sim-isa-armv8m`) | about 110 changed + 46 helpers + 32 entry |
| IR and trait change (`sim`) | 120 IR + 15 trait + 22 test ISA + 23 accessors |

## Holes found
- **The block tier needs what the handlers lack, or it doesn't pay.** With guest registers and flags in the state
  words, a block saves only the dispatch and the record loads (15 to 36 %). The pinned spike's measurements (guest
  state traffic 22 to 29 % of generated code, more than half flag stores) say where a block tier's real gain is:
  keeping registers and flags in host registers across a unit, dead flag stores across instructions, regions. None of
  that was built. With it, the break-even against handlers would drop, but the handler tier sets the bar, not the
  interpreter.
- **IT blocks defeat the cells.** An instruction that writes a key slot (ITSTATE in every IT-block instruction,
  EPSR.T in BX and POP {pc}) gets no chain cells, because its successor's key isn't known statically to the generic
  executor; it takes the full dispatch every time. Armv8-M knows the next ITSTATE statically (it is a parameter);
  an ISA hook for "the next key" would give these instructions cells too. Soft-float code pays for this most.
- **Compile per form is high for one instruction (19 k)**: each handler carries its own budget stub jump, chain
  exits, cold memory paths and helper calls; dynasm's `VecAssembler` with dynamic labels and the emitter's small
  allocations per op add to it. Lazily it is 1.2 to 4.3 M per benchmark; at start-up it is the census count times 19 k.
- **The form key is the holed IR, so anything the lowering decides from a field shows up in the key**: sound, but
  some forms split only on a value the lowering folds into the IR shape (`Shift::Lsl(0)` returns early, `Lsr(32)` is a
  constant 0, `Asr` clamps to 31, an immediate's carry-out present or not). A field left constant (MSR/MRS special
  registers, the system instructions, LDM/STM offsets from the list position) multiplies forms, never breaks them.
- **Register numbers are compared in the lowering** (to PC and SP): those comparisons are shape, so `ADD SP, ..`,
  `ADD rd, PC, ..` and `ADD rd, rn, ..` are separate forms; a parameter can't stand for "PC or not".
- **LDM/STM**: the register list is shape (its length and where PC and SP are in it), the registers themselves are
  parameters, so `PUSH {r4, lr}` and `PUSH {r5, lr}` share a form, `PUSH {r4-r7, lr}` is another.
- **The record is per key**: a pc reached under two ITSTATEs has two records; the pc table holds the last one, the
  other goes through Rust (none on the 20 benchmarks).
- **Spike shortcuts**: RWX code memory, nothing freed, the region layout frozen at the first run (asserted), no code
  invalidation (flash is read-only, as in the interpreter's cache), the memory fast path is plain RAM only (MMIO would
  take the helper), constant loads from flash fold in blocks (a debugger write to flash would need invalidation).
- **The interpreter's other roles** (startup.md): single step and slicing are exact in the handler tier (budget per
  instruction); the region former's trigger would need a counter in the dispatch path (not built); the interpreter
  as the L5 reference is gone if the handler tier replaces it: the reference has to be the conformance suite's step
  function and the outside oracles (Unicorn, QEMU), or the interpreter kept as a test-only evaluator.

## Not tried, and why
- Tier-up wired together (a counter in the taken and full dispatch paths, a threshold, blocks installed in the
  record): the break-even is computed from measured costs instead; installing a block in the record is how the block
  tier already runs.
- Start-up compile of every form: the per-form cost is flat (18 to 20 k on four benchmarks), so the census count
  times it is the estimate.
- Register allocation across instructions, flags in host registers, dead flag stores, regions in the block tier;
  an inline-cached next key for IT blocks; an ISA hook for the next key.
- iced-x86's encoder; the backend spike's own encoder (another IR's tree).
- Wall clock: the host was busy (3 callgrind runs and the census in parallel); whole native runs took 24 to 45 ms
  per benchmark on the handlers against 86 to 331 ms on the interpreter (`correct.txt`, including set-up).
- arm64, FP (the IR has none yet), MMIO.

## Decisions for the human
1. Replace the interpreter by the handler tier? It is exact, 12 to 16x faster than the interpreter on every
   benchmark, compiles lazily for about 3 k per instance plus 19 k per form, and makes the backend the only
   evaluator of the IR. The interpreter would stay only as a test-time reference, or go (the reference then is the
   conformance suite's step function and the outside oracles).
2. Keep a block tier, and on what terms? As built (same backend, parameters folded, no allocation across
   instructions) it gains 15 to 36 % and pays back after about 1 200 to 2 000 executions. It is worth building only
   together with cross-instruction register and flag allocation (the pinned and flags spikes' gains), and its
   threshold should be set against the handlers (about a thousand), not the interpreter (tens).
3. The parameter switch in the lowering (`p`, `get_p`, `set_p`, a mode bit in the builder, a per-instruction
   entry and the key slots in the ISA trait): accept it as the contract between ISA and backend? Its rule is
   simple: a field the lowering branches on stays a Rust value, a field it only emits becomes `p(..)`.
4. The encoder: dynasm-rs worked for both tiers with two small workarounds (no extern relocations in x64 mode,
   redundant REX prefixes); keep it for the backend, or measure our own encoder against it on compile cost (19 k per
   one-instruction handler is more than its share of the earlier 57 k per block)?
