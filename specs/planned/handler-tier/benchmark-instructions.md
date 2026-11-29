# Feature 3: the instructions the benchmarks need

Status: agreed (the lead, under R77 and R78; the design read's 14 findings folded in, its two questions for the
human decided under R77.1 as L9 and L10; the [clean cuts](../../process/README.md#principles) add the deletion of the
description IR). Milestone: [handler-tier](README.md). The design is R76; feature 2's [translator core](translator.md)
is the base.

## Goal
Every instruction that CoreMark and the 19 Embench kernels contain, described and translated. Then the benchmarks
run on the translator with the same results as on today's interpreter, and they give the translator's first
numbers. `CortexM` keeps the interpreter as its default executor until feature 5.

Done when:
- the new instructions' L1 vectors pass on the translator as one-instruction blocks: all that pass on today's
  interpreter;
- each benchmark gives the same result on the translator as on the interpreter, under a `CortexM` with the same
  machine: the output, `r0`, the cycles at each trigger and at the end, and the core state and RAM at the end;
- the lockstep and slicing properties of feature 2 cover the new instructions;
- this note and the milestone file state the host instructions per guest cycle of each benchmark on the
  translator, compile included (no target, R76).

## Scope
The mnemonics of the benchmarks' `.text` sections (arm-none-eabi-objdump of the gate's ELFs, 2026-11-27; the
design read checked the operand forms): a superset of what they run, and the rows below. "Described" means every
T32 encoding of the instruction's DDI0553 section, each cited by section and page. The sixteen of feature 1 stay.
- **Data processing:** ADD, ADC, SUB, SBC, RSB, AND, ORR, ORN, EOR, BIC, MVN, MOV, CMP, CMN, TST, TEQ, in their
  immediate, register, and shifted-register forms, with the shifts ASR, LSL, LSR, ROR, RRX (by an immediate and by
  a register); ADD (SP plus register) [§C2.4.4 p.534], SUB (SP minus immediate) [§C2.4.237], SUB (SP minus register)
  [§C2.4.238], which ADD and SUB send there by SEE; ADDW and SUBW, ADR, MOVW, MOVT.
- **Multiply and divide:** MUL, MLA, MLS, UMULL, UMLAL, SMULL, SMLAL, UDIV, SDIV. A division by 0 gives 0, as today
  (lower/mul.rs:25): `CCR.DIV_0_TRP` is in the SCS, out of scope (README, out of scope).
- **Bits and extends:** CLZ, UBFX, SBFX, BFI, BFC, REV, REV16, REVSH, RBIT, UXTB, UXTH, SXTB, SXTH.
- **DSP extension** (behind the `dsp` option): SMULxy, SMLAxy (which sets Q [§C2.4.187 p.852]), UXTAB, UXTAH,
  SXTAB, SXTAH.
- **Loads and stores:** LDR, LDRB, LDRH, LDRSB, LDRSH, STR, STRB, STRH, in their immediate (offset, pre-, and
  post-indexed), register, and literal forms, `ldr.w pc, [Rn, Rm, lsl #n]` included; LDRD and STRD (offset, pre-
  and post-indexed, literal); LDM, LDMDB, STM (IA), STMDB, PUSH, POP.
- **Branches:** BLX (register), CBZ, CBNZ, TBB, TBH (their pc-based forms included); with B, BL, BX, and IT from
  feature 1.
- **Hints and others:** NOP, BKPT, UDF.

Feature 4 takes the rest: the saturating, parallel, and packing instructions, SEL, USAD8, the other DSP and long
multiplies, the exclusive and acquire-release accesses, the unprivileged loads and stores, PLD, the system
instructions, SVC, and the other hints.

## Public API (the lead, R77.1)
- **The `dsp` option (R78.1):** `Armv8mConfig { priority_bits, dsp: bool }`. The DSP extension is optional, and its
  encodings are UNDEFINED where it is absent [DDI0553 rB.z §C1.3.3 p.463 RPCJZ]; the M33 has it in the U585
  [100230 r1p0-08 §C.1 p.121; specs/hardware/cortex-m33/ref/u585-core-config.md:161-179]. `CortexM::new` sets it
  true. The interpreter keeps the DSP extension always present until feature 5.
- **BKPT (R78.2, L9):** a run end of its own, not an `Exception` (it has no exception number or syndrome,
  slots.rs:174-279): `RunEnd::Breakpoint { pc }` in `sim::exec`, and `Raise::Breakpoint(u32)` for `BlockOut`'s
  `exit_raise`. `CortexM` resolves it at the BKPT's address and writes the state as today's lowering does
  (lower/system.rs:299-311): with halting debug enabled `ExecutionState::Halted` with `Exception::None` [DDI0553
  rB.z §B13.4.4 p.334], else `Exception::DebugEvent` [§B13.4.1 p.322 RDVCR]. So `resume` and the stops behave as
  today (lib.rs:156-169, 223-241). The interpreter never ends a run with `Breakpoint`: its lowering decides until
  feature 5.
- **The machine on either executor (L10):** `sim_model_cortex_m::testing::cpu_only_on<E: Executor<Armv8m>>(elf,
  executor: E)`, with `cpu_only(elf)` kept as the interpreter's (testing.rs:38). The model crate gets a
  dev-dependency on `sim-engine` for the benchmark tests, and `examples/bench.rs` an `--executor translator`
  option for the speed numbers, behind the feature `translator` (off). The interpreter's run keeps the library's
  `cpu_only`, so the speed check measures the binary of before.

## The Emitter (crate interface)
Feature 2's interface, with the items its note moved here, and the changes the new instructions need:
- `x.reg_mut(r: RegNotPc)`, for the read-modify-write forms (BFI, the accumulating multiplies).
- **Accesses of any width:** `x.load(Width, Extend, Align, addr)` and `x.store(Width, Align, addr, value)` replace
  the word-only `x.load(Align, addr)` and `x.store(Align, addr, value)`. The bounds check becomes `len - width`
  (memory.rs:75-81). RAM accesses stay inline; flash loads stay on the cold path (memory.rs:94-100).
- **Multiple and dual accesses:** `x.load_multiple` gains a start offset (LDMDB) and a pc base (the literal
  forms). LDRD and STRD are two accesses, the first word staged (`x.staged`) until the last access, keeping commit
  after the last access (memory.rs:5).
- **Flags:** the kinds `AddCarryIn` and `SubCarryIn` (ADC, SBC; RRX exists, emit.rs:125-200) and
  `Carry::Constant(bool)`. A new scope `x.clobbers_flags(|x| ..)` is where `x86!` may emit an instruction that
  writes the host flags but no Arm flag (`lzcnt`, `div`, `idiv`, `test` and `jz` for CBZ, `ror` by `cl`). Before
  the closure it stores the live Arm flags, as before a memory access; the compile test gains a case.
- `x.state(slot)` for Q (SMLAxy) and the other slots an emitter reads or writes beyond the registers and flags.
- **The divides:** guards before `div` and `idiv`, which trap (#DE) where Arm gives a result: a divisor of 0 gives 0,
  and `0x8000_0000 / -1` gives `0x8000_0000` [§C2.4.177 p.841].
- **The shifters:** feature 2's `shifted` stays for a shift by an immediate without flags (BMI2's `shlx`,
  `shrx`, `sarx`, `rorx`). A shift by an immediate whose flags are read goes through the logic instructions' path:
  N and Z from the result, the shifter's carry bit stored into C with `bt` and `setc` (`Carry::Stored`), the one
  mechanism for an immediate shift's carry; feature 2's `shifted_flags` is deleted. A new `shifted_by_register`
  shifts by Rs[7:0] in the flag-clobbering scope: x86 masks its count to five bits and has no flag-free test of
  amounts of 32 or more, so the code tests the amount itself and follows the pseudocode there. At a masked count of
  0, x86 leaves its flags alone, so N and Z come from a `test`.

## The block code
- **TBB and TBH:** each is a load and an indirect branch, through feature 2's indirect exit.
- **CBZ and CBNZ:** a direct exit on each side. Inside an IT block the M33 raises UNDEFINSTR, unconditionally
  [100230 r1p0-08 §C.7 p.123], as today (decode/mod.rs:37-47): a new `Unpredictable` case resolved `UndefinedFirst`.
- **BLX (register) and the loads to the pc** (LDR, POP, LDM with the pc): an interworking branch, as BX in feature 2.
- **The post- and pre-indexed accesses** write their base after the access, keeping commit after the last access.
- **UDF:** raises UNDEFINSTR after its condition test [§C2.4.259 p.971], as today (lower/mod.rs:81).
- **The DSP instructions:** their effects carry a `dsp` mark, which `plan()` resolves (translate/mod.rs:162-191):
  with `dsp` false, UNDEFINSTR after the condition test, the same mechanism as an UNPREDICTABLE case resolved
  `UndefinedAfterCondition`, charging and ending the block the same way. No emitter reads the option.
- **BKPT:** its effects declare it unconditional and a block end (translate/mod.rs:206), so nothing after it is
  compiled; its emitter exits with `Raise::Breakpoint`.
- Every new UNPREDICTABLE encoding gets its named case in `Unpredictable`, and the M33 table its resolution from
  100230 r1p0-08 Appendix C. A case that appendix doesn't name raises UNDEFINSTR after the condition test, as in
  feature 2.

## Costs
Each new instruction's `cost` gives today's cost class (costs.rs, `lower::class`) for the same instance. The
benchmarks' cycles are the check.

## Tests that decide "done"
- The new instructions' L1 vectors on the translator, as one-instruction blocks: all that pass on today's
  interpreter pass. The test asserts at least one vector per described instruction, but BKPT and NOP, which the
  vector files have none of (exempted by name).
- **The benchmarks** (the `bench` class, `tests/benchmarks/`): each benchmark runs twice, under `cpu_only_on` with
  the interpreter and with the translator. The two runs compare the output, `r0`, the cycles of each trigger and of
  the end, the core state, and the RAM. The self-checks stay as they are. The interpreter's run keeps printing the
  cycles between the triggers.
- **Lockstep and slicing:** feature 2's generator draws the new instructions too: every emitter's branches, the IT
  forms, the faults, the DSP instructions, BKPT. Where the two executors differ by design, the test compares the
  state before the raise, as `before_undescribed` does (props/main.rs:326-334): the DSP instructions with `dsp`
  false, which the interpreter runs; and BKPT, whose `RunEnd::Breakpoint` matches the interpreter's halt or
  `DebugEvent` at the same pc.
- **Unit tests:**
  - the shifter: each kind at the amounts 0, 1, 31, 32, 33, and 255, by a register with Rs 0x100 and 0x120, ROR by
    64, with the carry and with N and Z at a count of 0;
  - the flag-clobbering scope, storing live flags;
  - the divide guards: by 0, and `0x8000_0000 / -1`;
  - the DSP instructions raising with `dsp` false;
  - BKPT resolving as a halt and as `DebugEvent`, running when its condition fails, and resuming;
  - the byte and halfword fast paths at the region edges;
  - LDRD and STRD faulting on their second word;
  - TBB and TBH with their tables in flash and in RAM;
  - the new UNPREDICTABLE cases.
- The effects test of feature 2 covers every new emitter.
- **Speed:** the host instructions per guest cycle per benchmark, counted with perf on the translator (`./x perf
  stat -e instructions:u` on `examples/bench.rs --executor translator`), compile included, and written in this note
  and the milestone file. The gate's speed check stays on the interpreter until feature 5.
- **`unsafe`:** if the engine's unsafe module changes, valgrind's memcheck with `--smc-check=all` on the engine's
  tests, the properties with 8 cases (L6), reported.

## The description IR, deleted
Nothing but tests uses it, so this feature deletes it rather than carrying it to feature 5: `#[ir]` and `operation`
in `#[instruction]`, `sim::desc`'s IR half (`Ir`, the builder, the nodes, `step` and `reset` as IR), the reference
evaluator (`sim::conformance`'s described part), the described test ISA, feature 1's ported conformance cases, the
sixteen instructions' operations, and the L1 run on the reference evaluator, with the tests whose subject they are.
The decode half stays: `#[instruction]`, `#[encoding]`, the decode tables, `Decoded`, `Reg`, `RegNotPc`, and the
tables test; `Armv8m::reset` stays plain Rust. The interpreter, the old decoders, and the lowering stay as the
oracle of the benchmarks and the lockstep test until the switch. Feature 1's four conformance cases that needed
cost, `charge`, or `Sync` go with the rest (L8). The translator's budget, charges, and stops at a deadline are
tested by feature 2's engine tests and the slicing property; a stop at the next instruction (`RunEnd::Sync`) has no
translator test until feature 4 brings the instructions that make one.

## Risks
- The shifter and the divides are where x86 and Arm differ most (shift counts, carries, #DE); feature 2's shifter
  (emit.rs:92-200) covers only the immediate forms. The L1 vectors and the benchmarks' cycles and state are their
  oracles.
- The flags' store before every memory access and every flag-clobbering scope (flags.rs:156); a flag-preserving
  form is a later measurement.
- The scope is about 60 instructions; the author writes them in classes, and the lockstep test runs each class as
  it lands.

## Added and deleted
Added: the descriptions, emitters, effects, and costs of the instructions above; `Armv8mConfig::dsp`;
`RunEnd::Breakpoint`, `Raise::Breakpoint`, and their resolution in `CortexM`; `testing::cpu_only_on`; the
`--executor` option of `examples/bench.rs`; the new `Unpredictable` cases; the flag-clobbering scope; the divide
guards; the benchmarks on the translator; the tests. Replaced: the word-only `x.load` and `x.store` by the
width-taking ones; `shifted_flags` by the logic instructions' path with `Carry::Stored`; `load_multiple`'s
signature (a `Base`). Beside `shifted`: `shifted_by_register`. Deleted: the
description IR, as above.

## Deviations
What the code does beyond this note, decided while it was written or by the diff read:
- **Immediate and register shifters side by side** (above): the immediate one keeps the flag-free BMI2 forms; the
  register one runs in the flag-clobbering scope, since x86 has no flag-free test of amounts of 32 or more.
- **A logic instruction or a register shift without S** computes in the flag-clobbering scope (`cmp`, `test`, the
  logic operation itself), not with flag-free forms; the live flags are stored first.
- **`Carry::Stored`**, a flag kind beside `Constant(bool)`: the shifter's carry of a logic instruction or MOVS,
  stored with `bt` and `setc` before the operation sets N and Z.
- **UDF ends its block** (`Mark::EndsBlock`), so the flags are stored before its raise and nothing after it is
  compiled. Effects carry one `Mark` (`Dsp`, `Unconditional`, `EndsBlock`) rather than three booleans.
- **BKPT and NOP have no L1 vectors**: the L1 test exempts them from "at least one vector per described
  instruction"; their unit tests and the benchmarks cover them.
- **LDRD and STRD with writeback into a transfer register** are the case `BaseIsTransfer`, which the M33 executes
  [100230 r1p0-08 §C.11 p.126-127], so a loaded base takes the loaded value, a stored base is stored with its initial
  value and then written back. Today's decoder raises UNDEFINSTR there.
- **LDRD (literal) at an address that isn't a multiple of 4** [DDI0553 rB.z §C2.4.86 p.686] is the case
  `UnalignedLdrdLiteral`, known when the block is translated. 100230 doesn't name it; the M33 table executes it
  as described, as today's interpreter and the L1 vectors of Unicorn and QEMU do (one of its CONSTRAINED
  UNPREDICTABLE behaviors), the real M33's behavior queued in specs/hardware/capture-queue.md. A unit test resolves
  it as UNDEFINSTR through a table of its own, so both resolutions are tested.
- **The unprivileged loads and stores** (LDRT and the others, SEE LDRT [DDI0553 rB.z §C2.4.78 p.667]) decode as
  UNDEFINED until feature 4 describes them, as the memory hints do, rather than as their offset forms.
- **A register the decoding rejects as SP or the pc** is checked and converted in one step, `not_sp_or_pc` (or
  `not_pc` where SP is allowed), so no decoding converts a register it has checked before.
- **RdHi = RdLo of a long multiply** is the named case `SameRdLoRdHi`, UNDEFINSTR after the condition test
  [100230 r1p0-08 §C.11 p.127]; the register forms of the loads with Rn 15 decode as the literal forms, the more
  specific instruction.
- **CMP and CMN of a register and ADD (SP plus register)** have their own code (`alu::compare`, `add_second`).

## Measured
Host instructions per guest cycle of each benchmark on the translator, two ways (AMD Ryzen 7 7840U, rustc 1.99.0).

In the bench window, the lead's `./x bench` with the adapter pointed at the translator: the emulation thread's
instructions between the benchmark's two triggers, so compiles before the first trigger and process start are out; QEMU
and Unicorn from bench/reference/reference.json (2026-11-25, this machine), each divided by our guest cycles; the
interpreter measured the same way. 3.22 to 4.26 on the translator, against QEMU's 5.26 to 24.73, Unicorn's 10.47 to
92.31, and the interpreter's 134.7 to 300.9: 38 to 89 times fewer than the interpreter.

| Benchmark | Translator | QEMU | Unicorn | Interpreter |
|---|---|---|---|---|
| coremark | 3.61 | 9.05 | 28.54 | 192.7 |
| aha-mont64 | 3.39 | 5.26 | 10.47 | 300.9 |
| crc32 | 3.81 | 13.41 | 35.01 | 155.4 |
| cubic | 3.84 | 13.19 | 29.32 | 254.1 |
| edn | 4.26 | 6.82 | 22.98 | 192.7 |
| huffbench | 3.22 | 12.00 | 33.31 | 202.3 |
| matmult-int | 3.76 | 5.90 | 48.67 | 179.1 |
| minver | 3.65 | 15.25 | 35.44 | 240.7 |
| nbody | 3.70 | 11.01 | 26.38 | 258.6 |
| nettle-aes | 4.03 | 10.72 | 23.71 | 195.5 |
| nettle-sha256 | 3.31 | 5.76 | 35.07 | 195.3 |
| nsichneu | 3.79 | 24.73 | 19.21 | 204.7 |
| picojpeg | 3.72 | 8.44 | 54.82 | 215.3 |
| qrduino | 3.56 | 15.29 | 28.47 | 232.8 |
| sglib-combined | 3.92 | 12.61 | 45.14 | 195.4 |
| slre | 4.12 | 12.39 | 46.17 | 214.5 |
| st | 3.72 | 9.54 | 21.50 | 279.5 |
| statemate | 3.51 | 9.32 | 92.31 | 134.7 |
| ud | 3.55 | 8.41 | 34.81 | 194.0 |
| wikisort | 4.25 | 11.85 | 54.76 | 232.3 |

The whole process, process start, ELF load, and every compile included: `./x perf stat -e instructions:u` of
`examples/bench.rs --executor translator`, built with `--features translator`, over the run's guest cycles in all,
the interpreter the same way for comparison (2026-11-27). 4.00 to 6.66 on the translator, 135 to 301 on the
interpreter.

| Benchmark | Translator | Interpreter |
|---|---|---|
| coremark | 5.83 | 194 |
| aha-mont64 | 4.06 | 301 |
| crc32 | 4.14 | 155 |
| cubic | 6.03 | 255 |
| edn | 4.93 | 193 |
| huffbench | 4.00 | 202 |
| matmult-int | 4.12 | 179 |
| minver | 4.67 | 241 |
| nbody | 4.48 | 259 |
| nettle-aes | 5.03 | 196 |
| nettle-sha256 | 4.84 | 196 |
| nsichneu | 6.66 | 209 |
| picojpeg | 4.94 | 216 |
| qrduino | 5.93 | 234 |
| sglib-combined | 5.23 | 196 |
| slre | 5.20 | 215 |
| st | 4.79 | 280 |
| statemate | 4.54 | 135 |
| ud | 4.21 | 194 |
| wikisort | 5.37 | 232 |
