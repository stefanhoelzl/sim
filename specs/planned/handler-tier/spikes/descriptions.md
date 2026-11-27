# Spike: instruction descriptions (`instruction!`, `#[derive(CoreState)]`, a const IR, compile-time decode tables)

Study only; nothing merges. Worktree branch `worktree-agent-a876c016f51c0d5d9`, based on `re-write` 286052508.
rustc 1.99.0, syn 2.0.119, x86-64 Linux. Source: DDI0553 rB.z (the cache's PDF, text exported to the scratch area,
not committed). Result files: `spikes/descriptions-results/` (TSVs, an IR dump).

## Short answer
- **The design works on real instructions.** Sixteen DDI0553 C2.4 instructions with every encoding (42: 22 16-bit,
  20 32-bit) are described as the design says: the struct, one `encoding` per Arm encoding with its pattern and a
  plain-Rust decode body, and an operation in Rust syntax that the macro turns into a `const` IR built by a
  `const fn`. All **1 109 stored L1 vectors** that decode to these encodings pass on a test-only evaluator of that
  IR, the same 1 109 as today's interpreter (`l1.tsv`).
- **The operations read almost line for line like the pseudocode.** Deviations are mechanical (`R[d] = x` is
  `set_r(self.d, x)`, `case` is an `if` chain, `MemU[a, 4] = x` is `set_mem_u(a, 4, x)`, no overloading), except
  where decoding reads core state: those lines move into the operation (below, "Holes").
- **Type checking does its job.** A Bool where a Word belongs, a wrong slot type, a missing field, a 31-bit
  pattern, `match`, and name typos are compile errors at the description's line (`tests/compile/fail/*.stderr`).
- **The IR is 5 to 20 times today's lowering per instance**, because nothing is specialized: ConditionPassed is
  84 of ADD (immediate)'s 129 nodes and is inlined into every operation; register numbers, setflags and the shift
  type are run-time arguments, so `mov r0, r1` executes 130 nodes where today's lowering emits 2 ops
  (`sizes.tsv`). This is the main design question the spike raises.
- **Compile time is small once the tables enumerate patterns.** Operations cost about 4 ms per instruction (dev
  profile); the decode tables for about 1 000 synthetic encodings take 5.6 to 8.4 s per build of their crate.
  The first table algorithm (every halfword against every pattern) took 30 s for 42 encodings; the builder needs
  526 nodes for LDM (capacity set to 2 048).
- **For the human:** where the condition check, ITAdvance and the other per-instruction framing live; whether
  shared functions are inlined, called, or IR primitives; whether some arguments are specialized; the
  UNPREDICTABLE policy; see "Decisions for the human".

## What was built
- **Runtime, `crates/sim-desc`** (a new crate, not `sim::ir`: the description IR has if/else and variables inside
  an instruction, which `sim::ir` doesn't): value types `Word`, `Bool`, `Bits<N>`, `Reg`, typed `Slot<T>`, the
  `Field` trait (a decoded field's record word and its operation type); `ir.rs`: `Node` (op, width, three `u16`
  operands), a fixed-capacity `Builder` (2 048 nodes, `const fn`s only), typed handles `V<T>` and `Var<T>`, and one
  generic `const fn` per op and operator (`add<T: Arith>`, `eq<T: Ty>`, `set<T>(Slot<T>, V<T>)`, `get_r`, `mem_u`,
  `if_begin`/`else_begin`/`end_if`, `var_*`, `set_next_pc`, `undefined`, `unpredictable`); `decode.rs`: `Pattern`,
  `Encoding` (name, pattern, decode fn pointer), `Record` (operation and up to 8 argument words), `Decoded`
  (`Ok`, `Unpredictable`, `Undefined`, `See(name)`), and the table builders.
- **Macros, `crates/sim-desc-macros`** (syn 2, quote): `#[derive(CoreState)]` makes `Armv8m::APSR_N: Slot<Bool>`
  per field, the array field `r: [Word; 15]` as one slot range (`CoreSlots::REGISTERS`), `SLOTS`, and a module
  `armv8m_slots` to `use`. `instruction!` parses the struct, the encodings (binary literals are fixed bits, their
  width from their digits; `name[width]` fields; 16 or 32 bits checked; field names become `u32` locals), and the
  operation, and emits the decode functions, `OPERATION: Operation` (the builder run in a `const`, shrunk to its
  length), `ENCODINGS`, and `record()`. `pseudocode!` translates shared functions the same way into
  `const fn f(b: &mut Builder, x: V<Word>, ..) -> (V<Word>, V<Bool>)`.
- **Translation** (`translate.rs`): each expression becomes one `let` per op (the builder is borrowed by every call,
  so calls can't nest), spanned at its source. Supported: `let` (identifier, `mut`, tuple), assignment to a
  `let mut` (an IR variable), `if`/`else` as statement and as value (a select when both branches are call-free
  expressions, else variables), `for i in a..b` with literal bounds (the loop runs at compile time: unrolled),
  operators, calls and method calls (the receiver becomes the first argument: `result.bit(31)` is `bit(result,
  31)`), `self.field` (an `Arg` node), integer and bool literals (typed by inference), SCREAMING_CASE constants
  (slots) passed through, `Type::Variant` as a constant of that type, a tail or final `return`. Anything else is an
  error at its span.
- **Descriptions, `crates/sim-desc-armv8m`**: the state struct, the decoded field types (`SetFlags`, `SRType`,
  `Carry`, `Imm<N>`), the shared functions (`shared.rs`: decode-side `t32_expand_imm(_c)`, `decode_imm_shift`,
  `sign_extend`; operation-side `in_it_block`, `last_in_it_block`, `it_advance`, `current_cond`, `condition_holds`,
  `condition_passed(_with)`, `applies`, `add_with_carry`, `pc`, `r`, `sp`, `lsl_c`, `lsr_c`, `asr_c`, `ror_c`,
  `rrx_c`, `shift_c`, `shift`, `branch_to`, `branch_call`, `load_write_pc`), and the instructions: ADD (immediate)
  T1-T4, ADD (SP plus immediate) T1-T4, CMN (immediate) T1, CMP (immediate) T1-T2, ADD (register) T1-T3, MOV
  (immediate) T1-T3, MOV (register) T1-T3 (with the aliases LSL, LSR, ASR (immediate)), MUL T1-T2, LDR (immediate)
  T1-T4 (POP single), STR (immediate) T1-T4 (PUSH single), LDM T1-T3 (POP), STMDB T1-T2 (PUSH), B T1-T4, BL T1, BX
  T1, IT T1. `tables.rs`: the tables as `static`s computed at compile time, and ITAdvance as IR.
- **Checks** (`tests/spike/`): `eval.rs`, the evaluator (one pass over the nodes, an `If` skips its branch in one
  step, counts executed nodes; test-only); `l1.rs`, every stored vector decoded through the tables, run on the
  evaluator and on today's ISA and interpreter; `sizes.rs`; `tables.rs`, the tables against a linear match over all
  patterns (all 65 536 halfwords; all 6 144 first halfwords with every 61st second halfword, all of them for every
  769th, so that the test stays within nextest's 10 s; every 7th and every 97th in a run before the commit).
  `tests/compile/`: eight trybuild cases. `crates/sim-desc/examples/synth.rs`: the synthetic-pattern crate
  generator for the extrapolation.

### What the evaluator adds around an operation (the framing no instruction owns)
The pseudocode's execution loop does three things the operations don't, and the spike's evaluator does them in
Rust: ITAdvance after every instruction but IT (its IR comes from `it_advance`, the evaluator tests the name "IT");
a decode-time UNDEFINED or UNPREDICTABLE is UNDEFINSTR, but a NOP when its condition fails [DDI0553 rB.z §E2.1.229
p.2020, lines 78-84]; and `stkof.json` is skipped as in today's L1 runner (stack limits stored, not checked).

## Correctness
| | vectors | descriptions | today's interpreter |
|---|---:|---:|---:|
| decoding to a described encoding | 1 109 | 1 109 pass | 1 109 pass |
| no encoding, or SEE of an undescribed one | 11 891 | not run | - |

Method: `./x cargo test -p sim-desc-armv8m --test spike`; per encoding in `l1.tsv`, with the nodes executed per
vector (ITAdvance included). One divergence was found and fixed on the way: MOV (register) T2's check "LSL #0 in an
IT block is UNPREDICTABLE" first sat before the condition test; a vector whose condition fails expects a NOP, which
puts the check after it (E2.1.229 above). The tables match the linear match on every halfword checked, with no
ties.

## Numbers

### Reading against the pseudocode (operation lines; `instructions/*.rs`)
Statement lines without comments and braces; DDI0553's count without comments, blank lines and the stack limit
blocks the spike leaves out.

| instruction | DDI0553 | spike | deviations |
|---|---:|---:|---|
| ADD (immediate) | 9 | 8 | `EncodingSpecificOperations()` implicit; `R[n]` is `get_r(n)` (decode excludes 15); `'0'` is `false`; `IsZeroBit(r)` is `r == 0` |
| ADD (SP plus immediate) | 9 | 8 | as above; `RSPCheck[d]` is `set_r` (limit not checked) |
| CMN, CMP (immediate) | 7 | 6 | `NOT(imm32)` is `!self.imm32` |
| ADD (register) | 13 | 13 | + T2's decode-time IT check (2 lines, moved); `R[m]`, `R[n]` are `r()` (15 possible: a run-time test) |
| MOV (immediate) | 8 | 8 | + the carry: `T32ExpandImm_C(.., APSR.C)` in decode reads state, so decode passes `Carry` and the operation picks APSR.C |
| MOV (register) | 11 | 13 | + T1's and T2's decode-time IT checks; T2's needs the inference "only T2 gives OutsideItBlock with LSL #0" |
| MUL | 9 | 6 | SInt products collapse to one 32-bit `*` (the pseudocode's own comment) |
| LDR (immediate) | 15 | 14 | `R[n]` read once into `base`; + T3/T4's IT check; ViolatesSPLim block left out |
| STR (immediate) | 10 | 7 | ViolatesSPLim block left out |
| LDM | 24 | 23 | `for i = 0 to 14` is `for i in 0..15`; `BitCount(registers)` precomputed in decode (field `count`); SPLIM left out |
| STMDB | 9 | 8 | as LDM |
| B | 3 | 5 | `CurrentCond()` for T2/T4 is the field `current`; T1/T3's `InITBlock()` UNPREDICTABLE moved here |
| BL | 4 | 5 | + the IT check; `ThisInstrAddr()[31:1]:'1'` is `this_instr_addr() \| 1` |
| BX | 6 | 4 | BranchReturn's normal case only (no EXC_RETURN, FNC_RETURN, BTI) |
| IT | 2 | 3 | + `InITBlock()` UNPREDICTABLE moved here; `firstcond:mask` is shift-or |

Decode bodies read like DDI0553's decode lines minus `HaveMainExt()` and the SEE lines whose target is described
(the more specific pattern wins in the table); a SEE of an undescribed instruction is `return See("ADR")`. Shared
functions: AddWithCarry is rewritten for 32-bit words (the pseudocode sums unbounded integers); Shift_C's `case` is
an `if` chain; ConditionPassed() and ConditionPassed(cond) need two names.

### IR size against today's lowering (`sizes.tsv`)
Nodes of the operation (static), nodes the evaluator executes for one instance (zero flags, ITSTATE 0, without
ITAdvance), and the ops of today's lowering of the same instruction (the unit's first instruction, ITSTATE 0).

| instance | encoding | nodes | executed | today's ops |
|---|---|---:|---:|---:|
| adds r0, r1, #1 | ADD (immediate) T1 | 129 | 103 | 18 |
| add.w r0, r1, #256 | ADD (immediate) T3 | 129 | 92 | 11 |
| adds r0, r1, r2 | ADD (register) T1 | 280 | 151 | 18 |
| mov r0, r1 | MOV (register) T1 | 266 | 130 | 2 |
| lsls r0, r1, #2 | MOV (register) T2 | 266 | 156 | 15 |
| movs r0, #5 | MOV (immediate) T1 | 126 | 96 | 8 |
| cmp r0, #5 | CMP (immediate) T1 | 113 | 87 | 23 |
| muls r0, r1, r0 | MUL T1 | 116 | 90 | 10 |
| ldr r0, [r1, #4] | LDR (immediate) T1 | 145 | 95 | 5 |
| str r0, [sp, #4] | STR (immediate) T2 | 103 | 75 | 5 |
| ldr.w r0, [r1], #4 | LDR (immediate) T4 | 145 | 97 | 6 |
| push {r4-r7, lr} | STMDB T2 | 328 | 202 | 26 |
| pop {r4-r7, pc} | LDM T3 | 526 | 260 | 33 |
| beq .+8 | B T1 | 119 | 45 | 8 |
| b .+8 | B T2 | 119 | 89 | 4 |
| bl .+4 | BL T1 | 116 | 88 | 6 |
| bx lr | BX T1 | 111 | 83 | 9 |
| it eq | IT T1 | 16 | 14 | 2 |

Where it goes: ConditionPassed() inlined is 84 nodes (CurrentCond from ITSTATE, then ConditionHolds' 8-way chain;
58 of them execute outside an IT block, 36 for EQ); Shift_C inlined is 97 (all five shift types, the type being an argument); AddWithCarry 12; ITAdvance 24. Today's
lowering specializes everything the decoder knows (registers, S, shift type and amount) and keys on ITSTATE, so
outside an IT block it emits no condition check at all. About a third of the nodes are constants and branch
markers (column "ops" of `sizes.tsv`). A dump of ADD (immediate) and B is in `ir-dump.txt`.

### Compile time (`compile.tsv`; dev profile, `CARGO_INCREMENTAL=0`, after `touch`, two runs)
| build | wall |
|---|---:|
| the ISA crate, 16 instructions, no tables | 1.0 s |
| + tables v1 (65 536 halfwords x every pattern; 6 144 first halfwords x every pattern) | 31 to 33 s |
| + tables v2 (each pattern enumerates the entries it matches) | 2.9 to 3.1 s |
| 176 instructions (10 renamed copies added, 462 encodings), tables v2 of the 42 | 3.5 to 3.8 s |
| synthetic tables, 497 encodings | 2.6 to 2.7 s |
| synthetic tables, 975 to 993 encodings (three seeds) | 5.6 to 8.4 s |
| clean build of the ISA crate with proc-macro2, quote, syn 2 and the three crates | 3.9 s |

- Operations: 160 more instructions cost 0.6 s: about **4 ms per instruction**, so about 1.5 to 2 s for a full
  ISA of 350 to 500 instructions. Unused `const`s are evaluated too (checked with a panicking one), so nothing is
  saved by not referencing an operation.
- Tables: const evaluation runs about 0.1 M pattern checks per second, so v1's work (65 536 x E) doesn't scale;
  v2's work is the patterns' coverage. The synthetic patterns split the space like a decoder tree (the 16-bit
  space by its top five bits, the 32-bit space by the three wide prefixes and mostly first-halfword bits, one in
  ten with a more specific pattern inside, a SEE); real T32 has holes and fewer second-halfword bits per group, so
  this is an upper estimate. **About 6 to 8 s per build of the tables' crate for the full ISA**: a build script is
  not needed, but the tables should sit in a crate of their own so that editing an instruction doesn't rerun them
  (the ISA crate rebuilds on every edit).
- Builder capacity: LDM needs **526 nodes** (15 unrolled iterations of a run-time test, two loads each); 512 was
  too small, the spike uses 2 048 (a `Node` is 16 bytes, a builder 32 KB of const-eval memory). Table memory: 128
  KB for the 16-bit table; the 32-bit pool is 1.4 KB here and 94 to 187 KB for the synthetic ISA; the spike's `Plan`
  static also keeps the groups' bitsets (256 KB), which a real one would drop.

### Compile-fail messages (`tests/compile/fail/*.stderr`)
| broken description | message |
|---|---|
| `set_r(self.d, result.bit(31))` | E0308 mismatched types: expected `V<Word>`, found `V<Bool>` (note: `set_r(.., value: V<Word>)`) |
| `set(APSR_N, result)` | E0308 mismatched types: expected `V<Bool>`, found `V<Word>` (note: `set<T>(.., slot: Slot<T>, value: V<T>)`) |
| decode body without `imm32` | E0063 missing field `imm32` in initializer of `AddImm` |
| a 31-bit pattern | `the pattern of T1 has 31 bits; an encoding has 16 or 32` (at the encoding's name) |
| `match` in an operation | ``match` isn't supported in an operation; write an `if`/`else` chain`` |
| `Rm` for `Rn` in a decode body | E0425 cannot find value `Rm` in this scope (with a misleading hint: the slot constant `R`) |
| `self.immm32` | ``AddImm` has no field `immm32`` |
| `reslt` for `result` | `unknown name `reslt` in an operation` |

Every error points at the right line. Two blemishes: on stable Rust a proc macro can't join spans, so a type error
in `result.bit(31)` underlines `result` only; and when the macro stops with an error, the description's imports
show up as unused-import warnings.

### Size (lines with rustfmt, `wc -l`)
| part | lines |
|---|---:|
| macros (`sim-desc-macros`: translate 750, instruction 330, state 91, lib 39) | 1 210 |
| runtime (`sim-desc`: ir 567, decode 456, ty 163, lib 36) | 1 222 |
| descriptions: 16 instructions, 42 encodings (`instructions/`) | 633 |
| shared functions (`shared.rs`), state and field types (`lib.rs`), tables | 402 |
| evaluator and checks (`tests/spike/`), compile cases, synthetic generator | 1 095 |

About 40 lines per instruction, all encodings and the operation included.

## Holes found
- **Per-instruction framing has no home.** ITAdvance runs after every instruction but IT, a decode-time UNDEFINED
  needs the condition test (NOP when it fails), EPSR.T = 0 raises INVSTATE before decoding, and exception entry
  follows a raise: none of these is an instruction's operation, and the spike did them in the evaluator (keying
  on the operation's name for IT). The design needs an ISA-level step description (prologue and epilogue as IR, and
  a per-instruction attribute such as "IT doesn't advance ITSTATE").
- **The condition test costs most of every handler.** The pseudocode puts `if ConditionPassed()` into each
  operation; without a translation key ITSTATE is a run-time value, so each instruction carries 84 nodes of
  condition logic and executes 58 of them outside an IT block (AL is the last case of the chain), 36 for EQ or
  NE. Options: an IR op `condition_passed` the backend implements once (a table on ITSTATE and NZCV), the
  condition in the framing, or ITSTATE back in a key (which the design drops).
- **No specialization makes the IR branchy.** Every decoded field is a run-time argument, so a description's
  `if self.d == 15`, `if self.setflags.applies()`, Shift_C's chain on `shift_t`, and LDM's 15 tests of
  `registers` stay in the IR; each instance always takes the same direction. The handlers spike's form key kept
  exactly these fields constant. A middle way to decide: specialize on fields the description marks (shift type,
  setflags, the `d == 15` class), one handler per instruction and value of those fields.
- **Shared functions are inlined.** There is no call in the IR; ConditionPassed, Shift_C, AddWithCarry are copied
  into every caller. A call node to a shared operation, or a few IR primitives (condition, add-with-carry, shift),
  would cut the IR by half to two thirds.
- **State-dependent decode lines move into the operation, case by case.** `setflags = !InITBlock()` (an argument
  value), `cond = CurrentCond()` for B T2/T4 (a `current` field), `T32ExpandImm_C(.., APSR.C)` (a `Carry` field),
  and the IT-block UNPREDICTABLE checks (in the operation). MOV (register) T2's check needed an inference about which
  encoding produced the arguments; an operation can't tell its encodings apart. Either the encoding becomes an
  implicit argument, or such checks get a per-encoding hook.
- **UNPREDICTABLE placement is a policy the pseudocode doesn't give.** The spike follows today's decoder (the M33
  raises UNDEFINSTR): decode-time ones return `Unpredictable`; the IT-block rules for branches and pc writes are
  checked before the condition (the TRM's "whatever the condition", today's `UndefinedInIt`), LSL #0 in IT after it.
  Each check's side of the condition is a decision per check, and nothing in the macro makes it visible.
- **A read of R15 is a run-time test.** `R[n]` with `n` possibly 15 is `r(n)` (`if n == 15 { pc() } else {
  get_r(n) }`); where decoding excludes 15 the author writes `get_r(n)`. Nothing checks that choice: a wrong
  `get_r` shows up only at run time (the evaluator's contract check). A type split, `Reg` (0 to 14) and `RegOrPc`,
  made in the decode body, would make it a compile error.
- **Record layout.** One word per field, at most 8 (the widest here: ADD (register), 6); derived values the
  pseudocode computes in the operation sometimes belong in the record (LDM's `BitCount`), sometimes the decode
  can't compute them (the carry). The instance's address and length are beside the arguments.
- **Mutable variables are non-SSA** (`Var`, `VarSet`, `VarGet`): `let mut address` in LDM, the values of `if`
  expressions. The backend needs a variable-to-SSA step or treats them as stack slots.
- **`select` evaluates both sides**; the macro uses it only for call-free branches, so `r(n)` (whose else branch is
  `get_r(n)`) stays an `If`. A pure-function notion would allow more.
- **SEE lines and ties.** A described SEE target makes the line redundant (the more specific pattern wins); CMN
  (immediate) against ADD (SP plus immediate) T3, which overlap at `Rn == 1101, S == 1, Rd == 1111`, are resolved by
  fixed-bit count (16 against 15) as DDI0553 resolves them. Neither the spike's encodings nor the synthetic ones
  have ties; the tables count them, so a compile-time assertion can forbid them.
- **The state struct** needs `#[expect(dead_code)]` and `Debug` by hand: a derive can't add attributes to its
  struct. An attribute macro (`#[core_state]`) would.
- Not described: the stack limit checks (RSPCheck, ViolatesSPLim), BranchReturn's EXC_RETURN and FNC_RETURN, BTI,
  the low-overhead-branch state, exception entry.

## Not tried, and why
- Executing the descriptions on the handler tier or the backend: out of scope (the evaluator is a test).
- A build script for the tables: not needed after the algorithm change (6 to 8 s for the synthetic full ISA).
- Release-profile compile times and incremental rebuilds: the dev clean build is what a description edit costs.
- FP, MVE, exceptions, register-shifted operands, the whole IT-block legality table.
- syn 3 (the lockfile's thiserror uses it): the spike used syn 2, whose API the author knew; it adds a second syn.
- Specialization, IR calls, IR primitives for the condition: they are the decisions below, not measured.

## Decisions for the human
1. **Adopt the description form?** It reads like the pseudocode, type-checks with useful messages, decodes through
   compile-time tables, and is exact on every stored vector it covers.
2. **Where does the condition test live?** In every operation, as in the pseudocode (84 nodes per handler, run-time
   ITSTATE), in the ISA's per-instruction framing, as one IR op the backend implements once, or back in a key.
3. **Shared functions: inline, IR call, or IR primitives?** Inlining makes ConditionPassed and Shift_C most of each
   handler.
4. **Specialize on marked fields?** No specialization costs 5 to 20 times today's IR per instance; specializing on
   a few marked fields (shift type, setflags, the pc-register class) multiplies handlers by small factors instead.
5. **An ISA-level step description** for ITAdvance, the condition test of a decode-time UNDEFINED, EPSR.T, and
   exception entry: agree on its shape in the milestone's design note.
6. **UNPREDICTABLE policy:** keep today's (UNDEFINSTR; each IT-block check placed before or after the condition as
   the TRM says), written per check in the operation, or a declared rule the macro applies?
7. **Register types:** split `Reg` and `RegOrPc` so that reading R15 without the pc rule doesn't compile?
8. **Tables:** const evaluation in a crate of their own (6 to 8 s per build for about 1 000 encodings), or a build
   script that writes them as code?
