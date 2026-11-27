# Spike: Armv8-M straight to x86-64, no IR, no interpreter tier

Study only; nothing merges. Worktree branch `worktree-agent-a5f76a5361298562b`, based on `re-write` ac3ca998a.
dynasm-rs 3.2.1, rustc 1.99.0, x86-64 Linux (Zen 4, BMI2). Ir = callgrind instructions of the benchmark window
(BKPT #1 to BKPT #2, `--toggle-collect=*window*`), release profile, one thread, the gate build of tools/bench/build.py
(key e33c2fad7, the handlers spike's). The interpreter column is the same binary (`SIM_DX=interp`). Result files:
`spikes/direct-results/` (scripts, per-variant Ir, counts, compile cost, exit costs, hot-loop listings).

## Short answer
- **It delivers.** Today's decoded `Instr` translated straight to x86-64, a block at its first execution, runs CoreMark
  and the 19 Embench kernels at **2.5 to 3.9 host instructions per guest cycle (3.2 to 6.0 per guest instruction),
  compile included**, against the interpreter's 133 to 301 (50 to 112 times fewer), the handler tier's 10.5 to 24.8
  and the legacy Cranelift JIT's 5.3. Without the compile in the window: 2.5 to 3.7 per cycle.
- **Exact.** Same stop, self-check, window and total guest cycles, r0, output, state digest and SRAM digest as the
  interpreter on all 20 benchmarks, and the same again in 60 sliced runs (3 seeds, slices of 1 to 4 000 cycles). No
  instruction of the 20 falls back to the interpreter except the three BKPT triggers (and 2 LDMs from flash).
- **Compile at first execution is cheap enough without an interpreter**: 14 to 28 k Ir per block, about 3 k per guest
  instruction (the legacy own backend 57 k per block, the handler tier 19 k per form); 0.3 to 1.1 % of the window,
  26 % on CoreMark (whose window is one pass). Against interpreting, a block pays back after about 8 executions.
- **The main choices, measured:** the static register map is worth 14 to 43 %; flags stored at every block end (a)
  beat flags kept in EFLAGS across blocks (b) on 19 of 20 rows by 6 to 55 %, because (b) must rebuild EFLAGS from the
  words at up to 95 % of its edges; the budget in a register gains nothing (0 to +3 %, as pinned.md found).
- **For the human:** the direct translator is a candidate to replace the IR, the handler tier and the interpreter as
  the executor; what it costs is a second description of every instruction's semantics (the x86 emitter) beside
  R75's descriptions, and the interpreter's other roles. See "Decisions for the human".

## What was built
`crates/sim-engine-direct` (study code, lints relaxed), an `Executor<Armv8m>`, run by `examples/dbench.rs` (hbench's
protocol: the window in its own function, digests, `SIM_DX_*` variants, `SIM_DX_SLICE` for random slices,
`SIM_DX_COUNT` counters, `SIM_DX_DUMP` code dumps, `SIM_DX_LOCKSTEP` one-instruction blocks compared with the
interpreter after each). The ISA crate exposes its decoder and costs to it (`sim_isa_armv8m::spike`: `decode_at`,
`spike_cost`, `spike_refill`; `Instr` and friends made `pub`); `sim` got three accessors (the deadline, writable state
words, a region's host pointer), the model one (`CortexM::executor`).

- **Front end**: today's decoder (`decode::decode` via `fetch`), no new decoder. A block is a straight run from
  (pc, ITSTATE) up to and including a branch or pc write (B, Bcc, BL, BX, BLX, CBZ, TBB/TBH, POP/LDM/LDR of pc, ADD/MOV
  pc), at most 48 instructions; IT blocks stay inside it (IT costs no code; each conditional instruction is a jump
  over its body). An instruction the translator doesn't handle ends the block before it; the interpreter runs that one
  instruction (counted).
- **Static register map**: guest r0-r7, SP, LR in rsi, rdi, r8, r9, r10, r11, rbx, rbp, r12, r13; r8-r12 and the
  rest of the state in the context's state words (`[r15 + off]`). r14 holds the SRAM's host address, rax, rcx, rdx are
  scratch. The map is loaded by the entry stub and stored by the exit stub, once per entry from Rust. There are no
  calls into Rust from generated code at all (below), so nothing is saved around calls.
- **Flags**: within a block N, Z, C, V map to SF, ZF, CF, OF, each tracked as in EFLAGS, in its word, in both, or a
  constant; C as normal or inverted in CF (after `sub`/`cmp`/`sbb` CF is NOT C). Conditions are a `jcc` (HI with C
  normal costs a `cmc`); a condition on a flag in its word is `cmp byte [w], 0`; a mixed one rebuilds EFLAGS from the
  words (`popfq`, 13 instructions). A backward liveness pass over the block skips dead flag writes: an ADDS whose
  flags die becomes `lea`. Instructions that write no Arm flags use forms that leave EFLAGS alone when live flags
  sit there (lea, mov, not, movzx, bswap, BMI2 shlx/shrx/sarx/rorx); logic ops have no such x86 form, so the live
  flags go to their words first (setcc). A memory access is a point where the run can leave (below), so the flags are
  live before every access: the access's check (`cmp`/`ja`) needs them in their words first. A scheduling pass sinks
  each flag-setting register-only instruction past the independent flag-neutral register-only instructions after it
  (never across an access, branch or IT block), so CMP and SUBS land next to their branch.
- **Block boundaries, variant (a)**: every exit stores the flags held only in EFLAGS (0 to 4 setcc), a block starts
  with all flags in their words. **Variant (b)**: every edge leaves all four in EFLAGS with C inverted (the entry stub
  loads them, each exit stub stores them on a stop); the budget check is wrapped in `pushfq`/`popfq` so the stop path
  has them; an edge whose flags aren't all in EFLAGS rebuilds them. "Free when the target overwrites every flag before
  reading one" doesn't hold: a stop at the target's entry needs the exact flags (state exact at block boundaries), so
  the stop path needs them saved either way; only replaying the last flag-setting instruction in the stop path would
  make it free (not built).
- **Budget**: `left - 1` in the context, charged and checked once per edge, `sub qword [r15+B], n; js stop` (the
  check of the target's entry, done by its predecessor; Rust checks before entering). The charge of an exit is the
  sum of the base costs of the block's instructions up to it, plus the refill on a taken branch or pc write: the
  interpreter's costs exactly. Variant: the budget in r13 (LR then lives in memory).
- **Chaining**: a direct exit is `jmp rel32` to an unchained stub, patched to the target block by Rust at its first
  use (or at compile time if the target exists, a loop to itself included). Indirect exits (BX, POP pc, TBB, ADD pc)
  probe a 64 k-entry direct-mapped table in the context keyed by the target pc (7 instructions on a hit); a miss
  exits to Rust, which compiles and fills it. EPSR.T 0 at an interworking branch exits to the interpreter (INVSTATE).
- **Memory**: the region check, not fixed host mappings: `lea ecx, [rax - 0x2000_0000]; cmp ecx, size - w; ja cold;
  mov dst, [r14 + rcx]` (4 instructions with the address `lea`; an aligned access folds the alignment in with `rorx`).
  The cold path checks the flash the same way and loads from its host address; anything else exits to the interpreter
  for that one instruction, which does the access or faults exactly (state exact at the instruction: the mapped
  registers are current, the flags in their words, the block's cycles before it charged). Literal loads (pc base) and
  LDRD literals are read at translation and become `mov reg, imm` (flash is read-only; a debugger write would need
  invalidation). Fixed host mappings would need the address space to own its RAM at a reserved host range (or a
  copy at every run boundary), and the check is only 2 instructions; not built.
- **Instructions**: data processing (all ops, immediate, shifted and register-shifted operands with their carry, RRX),
  ADR, MOVT, MUL/MLA/MLS, UMULL/SMULL/UMLAL/SMLAL, UDIV/SDIV (x86 traps avoided), CLZ, REV/REV16/REVSH, the extends,
  BFI/BFC, UBFX/SBFX, SMULxy/SMLAxy (Q on overflow), every load and store width and addressing mode, LDRD/STRD,
  LDM/STM/PUSH/POP, TBB/TBH, all branches, IT, NOP and barriers. Everything else (system, exclusives, saturation,
  parallel, the other DSP and long multiplies, RBIT, SVC, BKPT, WFI) takes the interpreter for one instruction; on the
  20 benchmarks that is only BKPT.

## Correctness
- All 20 benchmarks: the same stop, self-check, window and total cycles, r0, output digest, state digest and SRAM
  digest as the interpreter (`correct.sh`), for variants a and b, with and without scheduling and pushf.
- Slicing: 60 of 60 runs with random deadlines (seeds 1, 7, 12 345; slices of 1 to 4 000 cycles, about 2 400 per run)
  give the same final state as one interpreter run (`slicing.txt`).
- Guest instructions per window equal the handler spike's counts on every row (`counts.txt`).
- Lockstep (one-instruction blocks, each compared with the interpreter, memory every 4 096 steps) found three of the
  four bugs of the first version; cubic passes it whole.
- Not covered: the L1 vectors (not run, time), faults (none occur on the benchmarks; a fault is the interpreter's own
  step), MMIO (none in the CPU-only machine).

## Numbers

### Host instructions per guest cycle and per guest instruction (window; variant a with scheduling; `table-main.md`)
| Benchmark | guest cycles | guest instr. | interp /cycle | handlers /cycle (handlers.md) | direct /cycle | direct x-compile /cycle | direct /instr. | direct x-compile /instr. | compile share | interp / direct |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| coremark | 4.35 M | 2.79 M | 192.9 | 17.7 | 3.87 | 2.86 | 6.04 | 4.47 | 26.0 % | 50x |
| aha-mont64 | 3.96 M | 3.30 M | 301.1 | 22.4 | 2.70 | 2.68 | 3.23 | 3.21 | 0.6 % | 112x |
| crc32 | 4.70 M | 2.79 M | 154.3 | 13.2 | 2.64 | 2.63 | 4.45 | 4.44 | 0.3 % | 58x |
| cubic | 4.78 M | 3.68 M | 251.5 | 21.9 | 2.99 | 2.98 | 3.89 | 3.88 | 0.4 % | 84x |
| edn | 4.76 M | 2.81 M | 192.7 | 15.2 | 3.32 | 3.30 | 5.61 | 5.59 | 0.4 % | 58x |
| huffbench | 4.25 M | 2.60 M | 200.9 | 15.9 | 2.64 | 2.62 | 4.32 | 4.29 | 0.7 % | 76x |
| matmult-int | 5.75 M | 3.30 M | 179.1 | 14.4 | 2.89 | 2.88 | 5.04 | 5.03 | 0.3 % | 62x |
| minver | 4.59 M | 3.37 M | 236.9 | 22.2 | 3.05 | 3.04 | 4.15 | 4.13 | 0.4 % | 78x |
| nbody | 3.15 M | 2.47 M | 256.5 | 21.4 | 2.96 | 2.95 | 3.77 | 3.76 | 0.3 % | 87x |
| nettle-aes | 4.05 M | 2.96 M | 195.6 | 16.1 | 3.74 | 3.72 | 5.12 | 5.10 | 0.4 % | 52x |
| nettle-sha256 | 3.69 M | 2.67 M | 195.1 | 15.3 | 2.70 | 2.68 | 3.74 | 3.72 | 0.5 % | 72x |
| nsichneu | 4.62 M | 2.77 M | 204.0 | 15.2 | 3.11 | 3.09 | 5.19 | 5.16 | 0.5 % | 66x |
| picojpeg | 4.82 M | 3.34 M | 214.4 | 17.0 | 2.90 | 2.89 | 4.18 | 4.17 | 0.4 % | 74x |
| qrduino | 4.06 M | 2.98 M | 232.1 | 18.7 | 2.92 | 2.90 | 3.97 | 3.96 | 0.5 % | 80x |
| sglib-combined | 3.98 M | 2.36 M | 194.6 | 14.7 | 2.93 | 2.92 | 4.95 | 4.94 | 0.3 % | 66x |
| slre | 3.64 M | 2.29 M | 213.6 | 16.1 | 2.95 | 2.94 | 4.69 | 4.67 | 0.4 % | 72x |
| st | 4.09 M | 3.35 M | 276.4 | 24.8 | 3.19 | 3.17 | 3.90 | 3.88 | 0.5 % | 87x |
| statemate | 3.17 M | 1.52 M | 133.2 | 10.5 | 2.49 | 2.47 | 5.20 | 5.16 | 0.7 % | 53x |
| ud | 4.57 M | 2.97 M | 192.9 | 16.0 | 2.85 | 2.84 | 4.39 | 4.37 | 0.4 % | 68x |
| wikisort | 2.63 M | 1.76 M | 230.0 | 19.9 | 3.12 | 3.09 | 4.66 | 4.61 | 1.1 % | 74x |

- References: the legacy Cranelift JIT 5.3 Ir per cycle; Cranelift on wasm 5.1 to 29.5 (wasm.md); the handler tier
  10.5 to 24.8; the IR block tier of the handlers spike 8.9 to 19.8. The interpreter here (133 to 301 per cycle) is
  today's, 5 to 10 % below the handlers spike's base.
- "x-compile" subtracts the inclusive Ir of block compilation in the window. The rest of the window is generated code
  and Rust's run loop (the three triggers, the unchained and indirect misses).
- Wall clock (whole run after set-up, five rows, one sample each, `wall.txt`): 3 to 5 ms against the interpreter's
  55 to 166 ms.

### Variants (window Ir per guest cycle of a+sched, and each variant's change; `table-variants.md`)
| Benchmark | a + sched /cycle | flags b | flags b + pushf check | no scheduling | no register map | budget in r13 (LR in memory) | no flag liveness | R12 mapped instead of LR |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| coremark | 3.87 | +18 % | +10 % | -0.6 % | +17 % | +0.8 % | +0.1 % | +0.6 % |
| aha-mont64 | 2.70 | -4 % | -6 % | -0.0 % | +39 % | +1.5 % | +14.4 % | -2.1 % |
| crc32 | 2.64 | +30 % | +32 % | +1.4 % | +22 % | +0.0 % | -0.0 % | +0.0 % |
| cubic | 2.99 | +34 % | +30 % | +1.4 % | +26 % | +1.3 % | +2.4 % | -1.0 % |
| edn | 3.32 | +40 % | +31 % | +0.4 % | +18 % | +1.8 % | +1.7 % | -0.5 % |
| huffbench | 2.64 | +34 % | +8 % | -0.0 % | +21 % | +0.3 % | +0.4 % | -0.3 % |
| matmult-int | 2.89 | +55 % | +7 % | -0.0 % | +22 % | +2.3 % | +0.0 % | -0.2 % |
| minver | 3.05 | +50 % | +33 % | +0.3 % | +18 % | +0.2 % | +1.8 % | -1.6 % |
| nbody | 2.96 | +29 % | +25 % | +2.5 % | +28 % | +1.6 % | +2.3 % | -0.9 % |
| nettle-aes | 3.74 | +6 % | +9 % | +0.1 % | +25 % | +2.2 % | +0.1 % | -0.6 % |
| nettle-sha256 | 2.70 | +27 % | +12 % | -0.0 % | +43 % | +3.2 % | +0.8 % | -0.3 % |
| nsichneu | 3.11 | +11 % | +6 % | -0.0 % | +14 % | +0.0 % | -0.0 % | +0.0 % |
| picojpeg | 2.90 | +24 % | +9 % | +8.1 % | +25 % | +0.6 % | +1.1 % | -0.6 % |
| qrduino | 2.92 | +16 % | +14 % | +0.3 % | +25 % | +1.9 % | +4.5 % | +0.2 % |
| sglib-combined | 2.93 | +28 % | +8 % | +0.0 % | +18 % | +0.7 % | -0.1 % | -0.9 % |
| slre | 2.95 | +15 % | +4 % | -0.0 % | +19 % | +0.2 % | +0.6 % | -0.1 % |
| st | 3.19 | +30 % | +28 % | +0.1 % | +23 % | +0.9 % | +4.0 % | -0.9 % |
| statemate | 2.49 | +44 % | +25 % | -0.0 % | +21 % | +0.4 % | -0.0 % | +0.0 % |
| ud | 2.85 | +30 % | +16 % | +1.0 % | +20 % | +1.3 % | +2.5 % | +0.7 % |
| wikisort | 3.12 | +39 % | +13 % | +0.0 % | +20 % | +0.6 % | +1.9 % | +0.1 % |

- **Flags (a) vs (b)**: (b) rebuilds EFLAGS from the words (13 instructions) at up to 95 % of its edges
  (`counts.txt`: CoreMark 152 k rebuilds for 569 k direct edges, crc32 175 k for 352 k, matmult 528 k for 557 k,
  nsichneu almost none), because between the last flag
  write and the edge the flags went to their words: before every memory access, before a logic op, after MOVS #imm
  (constant flags). (a) rebuilds almost never (1 to 71 k, in mixed conditions). Wrapping the access check in
  `pushfq`/`popfq` instead of storing the flags ("b + pushf") narrows the gap but keeps (b) behind on 18 rows, and
  `popfq` is a slow instruction in cycles (Ir counts it as 1). Only aha-mont64 (64-bit arithmetic, flags crossing
  blocks in ADDS/ADC pairs) gains with (b). The 8.7 % ceiling of flags.md is not reachable with this contract.
- **Register map**: guest registers in host registers save 14 to 43 % against all state in memory (same code
  otherwise). Mapping R12 instead of LR moves it by -2 to +0.7 %; the hot loops that lose most still touch r8-r11 in
  memory (the matrix loop below: r9, r11).
- **Budget in a register**: no gain (0 to +3 %, which includes LR moving to memory); the in-memory `sub; js` is
  already 2 instructions (pinned.md: "no Ir gain").
- **Flag liveness**: dead-flag elimination matters little (0 to +14 %, +4.5 % at most beyond aha-mont64), because a
  memory access makes every flag live (its exit to the interpreter must see exact flags): the flags of a 16-bit ADDS
  followed by a load are stored even if a CMP overwrites them later.
- **Scheduling**: -0.6 to 8 % (picojpeg 8 %, the rest under 2.5 %).

### Compile cost (whole runs, inclusive Ir of `DirectExecutor::block`, variant a; `compile.txt`)
| | coremark | crc32 | cubic | nettle-aes |
|---|---:|---:|---:|---:|
| blocks compiled | 452 | 54 | 611 | 101 |
| guest instructions per block | 5.5 | 3.8 | 4.6 | 10.1 |
| compile per block (formation, emission, placement, chaining, map) | 18.0 k | 14.4 k | 15.2 k | 27.8 k |
| of it: emission (`Em::block`) | 11.1 k | 8.5 k | 9.0 k | 18.2 k |
| of it: decode and formation | 2.3 k | | 1.9 k | 4.4 k |
| compile per guest instruction | 3.3 k | 3.8 k | 3.3 k | 2.8 k |
| code bytes per guest instruction (with cold stubs) | 78 | 90 | 69 | 76 |

- References: the legacy own backend 57-59 k per block (backend alone); the handler tier 19 k per form, 3 k per
  instance; the IR block tier 113 k per block (handlers.md); Winch 1.6-2.6 M, Cranelift 6.9-7.6 M per unit (wasm.md).
- **Without an interpreter**: interpreting a block of 5.5 instructions costs about 1.7 k Ir per execution plus its
  unit's translation (4-6 k, startup.md); compiling it costs 18 k once, then about 25 per execution. Compiling at the
  first execution therefore costs at most about 11 k more than interpreting a block that runs once, and pays back
  after about 8 executions. startup.md's worst row (Zephyr hello: 582 translations, 63 % run once) would pay about
  370 x 11 k = 4 M Ir extra at start-up; its "+58 % for compile-first" was against a 57 k backend and a 70-execution
  break-even, which this translator removes.

### Exit and chaining costs (`exits.txt`, `hot-loops.txt`)
- **Block transition, chained (a)**: `sub qword [r15+B], n; js; jmp rel32` = 3 instructions, plus the setcc stores of
  the flags held only in EFLAGS (0 to 4; 4 after a CMP/SUBS at the block end). Blocks are short (4.7 guest
  instructions per transition on CoreMark), so the edge is about 1 Ir per guest instruction.
- **Indirect transition** (BX LR, POP pc, TBB): the same charge, a T test, and 7 instructions to probe the table.
- **Stop and restart** (a run that ends on its deadline and the next `run_until`, all of `CortexM::run_until`,
  `run`'s word copies, entry and exit stubs): 632 to 651 Ir per slice (crc32, coremark, matmult with 2 400 to 3 000
  slices).
- **Slow memory access** (outside SRAM and flash; here forced with `SIM_DX_NOSRAM`): 840 to 880 Ir each, through
  the interpreter step (its run 410, the block re-lookup with std's SipHash map 220, word copies). A direct call
  into the address space, as R73 plans for peripherals, would be about 30 to 50 plus the access.
- **First use of an edge**: one exit to Rust, the block compile, a 4-byte patch.

### Generated code of hot loops (`hot-loops.txt`, variant a; Intel syntax, hot path only)
crc32's inner loop, 6 guest instructions (the SUBS sunk below the EOR by the scheduler), 21 host instructions plus
the 3-instruction back edge:
```
eors r0, r0, r4          xor esi, r10d                          ; N, Z set (dead later, but live at the LDR)
uxtb r0, r0              movzx eax, sil ; mov esi, eax
                         sets [N] ; sete [Z]                    ; the LDR may leave: flags to their words
ldr r3, [r6, r0, lsl #2] lea eax, [rbx+rsi*4] ; lea ecx, [rax-0x20000000] ; cmp ecx, 0xbfffc ; ja cold
                         mov edx, [r14+rcx] ; mov r9d, edx
eor r4, r3, r4, lsr #8   mov edx, 8 ; shrx ecx, r10d, edx ; mov r10d, r9d ; xor r10d, ecx
subs r5, r5, #1          sub r11d, 1
                         sets [N] ; sete [Z] ; setae [C] ; seto [V]   ; (a): stored before the branch, once
bne loop                 jne taken
                         taken: sub qword [r15+0xa0], 9 ; js stop ; jmp loop   ; budget and chained back edge
```
CoreMark's matrix_mul_matrix inner loop (`ldrsh r11, [r3], #2; ldrh r9, [r2]; cmp r4, r3; smlabb r1, r11, r9, r1;
add r2, r2, r0, lsl #1; bne`), 6 guest instructions, about 34 host instructions: r9 and r11 live in memory (4 extra
moves), the CMP stays above the SMLABB (SMLA isn't in the scheduler's movable set), so its flags go to memory before
the `imul` and the BNE reads Z with `cmp byte [Z], 0`. Both point at the next gains: a per-block register map (or
a larger static one on arm64), SMLA in the scheduler, and a flag-preserving access check.

### Size (lines, `wc -l`, rustfmt-unformatted dynasm)
| Part | lines |
|---|---:|
| translator: formation, liveness, scheduling, flags, register map, memory, ALU, branches, stubs (`translate.rs`) | 2 221 |
| executor: context, run loop, chaining, interpreter fallback, lockstep, counters (`lib.rs`) | 408 |
| executable memory and patching (`arena.rs`) | 75 |
| runner (`examples/dbench.rs`) | 148 |
| ISA, sim and model accessors | 66 added, 117 changed (`pub(crate)` to `pub`) |

## Holes found
- **Semantics twice.** The emitter is a second, hand-written statement of each instruction's semantics beside R75's
  descriptions (and today's lowering); the spike's correctness rests on the lockstep and the benchmarks, not on the
  L1 vectors. The four bugs of the first version were in the machinery around the semantics (the entry stub
  overwriting its own argument, EPSR.T on an indirect miss, the flag rebuild clobbering the indirect target, a
  fallback edge to the block itself); the lockstep found three of them in minutes.
- **Exactness at memory accesses costs flags.** Any access can leave the block, so the flags must be exact there,
  and the x86 bounds check destroys them: every access with live flags in EFLAGS first stores them. A flag-preserving
  check (`lea`/`shrx`/`jrcxz`, 3 more instructions per access) or replaying the last flag-setting instruction in the
  cold path would remove that; neither was built (pushf/popf was, as variant b + pushf).
- **No calls into Rust from generated code**: every slow access, every untranslated instruction and every fault is an
  exit to Rust and an interpreter step (about 850 Ir). Fine for flash and SRAM; MMIO needs the direct call of R73.
- **The interpreter is still there**: for the instructions not translated (system, exclusives, DSP rest, SVC, BKPT,
  WFI), for the slow accesses and faults, and for EPSR.T 0. Dropping it means translating all of them and a slow-path
  call ABI (saving the caller-saved mapped registers: rsi, rdi, r8-r11 hold r0-r5).
- **Spike shortcuts**: RWX code memory, nothing freed or invalidated; literal pools folded at translation (flash is
  read-only); the region layout baked into the code (asserted); the indirect table never invalidated; x86-64 with
  BMI2 only.
- **Instruction-accurate timing is per block, exactly as the interpreter's sums**, but a run stops only at block
  boundaries (up to 48 instructions late); interrupts would see the same granularity.

## Not tried, and why
- Fixed host mappings for guest regions (address space owning its RAM in a reserved range): the check is 2
  instructions, and the address space's storage is a design change outside the spike.
- A flag-free bounds check, flag replay recipes, liveness hints across blocks (b's only route to the 8.7 %).
- A per-block or dynamic register allocation (r8-r12 in host registers where a block uses them).
- Calls into Rust for slow accesses; MMIO; faults beyond the interpreter step; the L1 vectors through
  single-instruction blocks (time).
- arm64, perf-counter cycles (the host was shared; Ir only, plus the wall-clock samples).

## Decisions for the human
1. **Executor direction**: the direct translator runs 3 to 6 host instructions per guest instruction, 4 to 8 times
   fewer than the handler tier (R74) and below the legacy JIT, compiles at first execution for about 3 k per guest
   instruction, and needs no interpreter tier for speed. Replace R74's handler tier (and the IR as the executor's
   input) by it? The cost is a second description of the semantics (R75's descriptions would become the reference and
   test oracle only, or the translator is generated from them, which this spike didn't try).
2. **Flags at block ends**: store them (a). Keeping them in EFLAGS across blocks (b) loses on 19 of 20 rows with
   exact state at block boundaries and accesses.
3. **Register map**: static, r0-r7, SP, LR (14 to 43 % gained); R12 for LR changes nothing. Is a per-block map
   worth its compile cost later?
4. **Budget**: in memory (no gain from a register).
5. **Memory**: region checks with the region base in a host register, slow paths as calls (not interpreter steps,
   850 Ir each); fixed host mappings only if the address space is redesigned to own its RAM.
6. **The interpreter's other roles** (L5 reference, the slow path, untranslated instructions): keep it as a
   test-time reference and a one-instruction fallback, or translate everything and drop it?
