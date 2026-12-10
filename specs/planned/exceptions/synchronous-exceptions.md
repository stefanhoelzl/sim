# Feature 3: synchronous exceptions

Status: drafted; the human agreed its scope, the cost of entry and return, and the Rust helper for the rare path
(2026-12-09); its design read's sixteen findings folded in, the human's three answers among them
([Changes after the design read](#changes-after-the-design-read)). Milestone: [exceptions](README.md), its sections
"Taking an exception" and "Oracle tests". Designed against feature 2's code (d9c369b29). The Armv8-M rules are in
[exception-model.md](../../hardware/cortex-m33/ref/exception-model.md), each cited there.

Oracle tests: d9c369b29 `tests/vectors/thumb/` `crates/sim-isa-armv8m/tests/isa/main.rs`
`crates/sim-engine/tests/cuts/` `crates/sim-model-cortex-m/tests/benchmarks/` `crates/sim-model-bench/tests/benchmarks/`
`bench/firmware/coremark-port/expected.txt` `bench/firmware/membench/expected.txt` `bench/firmware/irqbench/expected.txt`
`bench/firmware/code-in-ram/` `crates/sim-model-cortex-m/tests/unit/end_to_end.rs`

## Goal
A synchronous exception is taken, escalates, or locks the core up as Armv8-M says, and a return through EXC_RETURN goes
back, each at the exact instruction boundary, by two blocks the ISA emits, in generated code with no call into Rust on
the common path. Done when:
- SVC, UNDEFINED, NOCP, INVSTATE, UNALIGNED, a precise bus fault, a fetch fault, an execute-never fault, and a breakpoint
  without halting debug enter their handler, escalate to HardFault, or lock up as
  [exception-model.md](../../hardware/cortex-m33/ref/exception-model.md) sections 4, 5, 8, and 10 say; a return through
  EXC_RETURN from BX, POP, LDM, or LDR into the pc returns, or raises INVPC;
- the ISA vectors pass with the harness's change ([Oracle tests](#oracle-tests));
- `irqbench`'s SVC kernels and mix run in `./x bench` with the competitors' lines, and are faster in wall time than
  QEMU, QEMU `-icount`, and Renode by `./x bench-reference` on a quiet machine;
- a profiling run on `irqbench` ([profile-performance](../../../.claude/skills/profile-performance/SKILL.md)) is reported
  to the human, with the host instructions per SVC against the moving estimate ([irqbench.md](irqbench.md#the-target))
  and the runs that enter a stepping version at a return's pc;
- the 55 benchmarks' windows don't rise past 2 %, and `./x gate` passes.

Out: a fault while stacking or unstacking, its derived exception, and the stack-limit check (STKOF), which feature 5
builds (the human, 2026-12-09); until then such a fault stops the core with the interim `Stop::Derived`. Also out:
interrupts, the NVIC, SysTick, the SCB's registers, and PendSV ([Later](README.md#later-nvic-systick-and-interrupt-lines));
the FPU's lazy stacking (the core has no FPU); tail-chaining and late arrival, which only asynchronous exceptions need;
`A-bfhfnmign-resume`.

## The engine
- **Two blocks the ISA emits:** `Translate::translate` gives the exception block at a key the ISA reserves and a return
  block at an EXC_RETURN address, each compiled as any block at its first use after a flush, with its stepping version
  as any block (feature 2), and discarded with the others.
- **The exception exit:** a raising instruction stores the return address into a state field of its own (`ret`, below)
  and leaves by a new patchable exit, `Raise::Exception`, written as a chainable `jmp` as a direct exit is; the engine
  patches it to the exception block at its first use, as `patch_to` chains (lib.rs:640-643), so a later raise jumps
  there with no Rust. `key()` gives the exception block's key while the state's `exception` is set; every exit of the
  exception block that returns to Rust (Partial, Step, Fault, CodeChanged, Miss) leaves `ret` as it is.
- **Faults:** an access fault (`ExitReason::Fault`) and a fetch fault while translating go to `Translate::fault`, which
  writes the cause and `ret` (the faulting pc) into the state, and the run goes on at `key()`, the exception block.
- **The return:** a branch through the indirect table to an EXC_RETURN address misses once; the engine compiles the
  block at that pc, which `translate` gives as the return block; later branches hit the table. A return into an IT
  block, or to RETPSR.T 0, takes a real exit, as the README's "A real exit" says.
- **The rare path:** a block may call a Rust helper of the ISA, an associated function
  `fn rare(state: &mut Self::State, kind: u32)`, through a `BlockOut` call form beside the access's; it reaches only the
  state, through the pointer the code holds, so it aliases nothing (native.rs:549-558). `Translate`'s `# Safety` gains
  its rule. The engine's tests run under valgrind memcheck by hand, partial as the human accepts until `x memcheck`.
- **Stops:** the state exit (feature 1) asks `execution`; a core locked up, halted, or stopped by `Stop::Derived` ends
  the run.

## Armv8-M's blocks
- **The exception state** is fields of `Armv8mState`: `ret`, the return address of the exception being taken; the
  active and pending bits of HardFault, MemManage, BusFault, UsageFault, and SVCall; CFSR (UFSR, BFSR, MMFSR), HFSR, and
  BFAR (MMFAR waits for a source of DACCVIOL, the MPU); the priorities (SHPR, reset 0) and the fault enables (SHCSR, reset 0); VTOR from reset. The SCB later is
  their register view.
- **The exception block** reads the cause from `exception` and does `CreateException` and `HandleException`
  [DDI0553 rB.z §E2.1.78, §E2.1.195]. A fault disabled or not of a higher priority than the execution priority escalates
  to HardFault with HFSR.FORCED, and a HardFault that must escalate locks up (the rare path); with every enable 0 at
  reset, every fault escalates. Then `ExceptionEntry` [§E2.1.119]: `PushStack` [§E2.1.335], 8 words, SPREALIGN;
  `ExceptionTaken` [§E2.1.122]: LR = EXC_RETURN, the vector read as a data load at VTOR + 4n [§E2.1.426]
  (`A-vector-table-data-read`), `ActivateException` [§E2.1.16], the syndrome bit, the exclusive monitor cleared, the
  event register set, EPSR.T from the vector's bit 0, the jump to the handler through the indirect table. A store or the
  vector's load that faults sets `Stop::Derived` and stops the core, until feature 5. UNKNOWN registers keep their old
  values.
- **The return:** `BXWritePC` and `BranchReturn` test the prefix 0xFF before the T bit [§E2.1.33-34 p.1937], so BX, POP,
  LDM, and LDR into the pc, whose `Interworking::Bx` path (control.rs:32, memory.rs:279, :1608) writes EPSR.T from bit 0
  today (emitter.rs:558-563), reach the indirect table with T kept; the paths without interworking (`MOV`/`ADD pc`,
  arith.rs:620, data.rs:285, :473, control.rs:149) and a jump to a vector test the prefix and take the fetch's fault, as
  `FetchInstr` fetches before it tests T [§E2.1.137 p.1981]. The return block, at each EXC_RETURN value: in Thread mode
  that fetch's fault [§B3.22 p.118]; else `ExceptionReturn` [§E2.1.121], `ValidateExceptionReturn` with INVPC
  [§E2.1.420], `DeActivate` [§E2.1.91], `PopStack` [§E2.1.330], the jump back through the indirect table; a load that
  faults while unstacking sets `Stop::Derived`, until feature 5. EXC_RETURN values without the Security Extension:
  0xFFFF_FFB0, B8, BC ([tzen0.md](../../hardware/cortex-m33/ref/tzen0.md), read on the board).
- **The return address:** the next instruction for SVC, also escalated, with ITSTATE advanced (emitter.rs:597-603); the
  faulting one for every other exception, with ITSTATE as it was (:606-613) [§B3.18 p.105].
- **BKPT** emits its own code: halting debug enabled halts at its own pc, ITSTATE not advanced, by the state exit; else
  it raises DEBUGEVT by the exception exit [§B13.4.1 p.322].
- **Costs:** entry and return charge two new cost classes, `ExceptionEntry` and `ExceptionReturn`, 12 and 10 cycles in
  `costs::m4`, the Cortex-M4's [100166 r0p1 §3.9.2 p.3-48] (timing-notes.md section 5), until a hardware capture gives the
  M33's (`specs/hardware/capture-queue.md`); the raising instruction keeps its class `Exception` (1).

## Oracle tests
As the README's "Oracle tests" section agreed, as drafts the human agrees:
- The ISA vector harness installs a vector table of `BKPT` handlers in a region of the test chip's map that no vector's
  code, data, or faulting access uses, with halting debug on, and compares the cause, read from CFSR through the
  `testing` seam, with the vector's kind, the only outcome the board's results give (vectors README, "An outcome"); the
  IPSR, HFSR.FORCED, and the frame the escalation from reset gives are the author's tests, from §E2.1.78, §E2.1.195, and
  §E2.1.335, not the vectors'. A BKPT vector halts at its own pc, so DEBUGEVT is the author's test.
- `irqbench` joins `common.BENCHMARKS`; `reference.py` (:129, :167-168) leaves its Unicorn runs out of its keys and table.
- The other authors' tests that assert `Stop::Exception` (about 25 sites: sim-engine tests/unit/runs.rs,
  sim-model-cortex-m tests/unit/run.rs, sim-isa-armv8m tests/unit/*) assert the taken exception instead, as drafts.

## Mechanisms
Adds the exception and return blocks and their keys, the patchable exception exit, `ret`, the rare-path call form, the
exception state's fields, the two cost classes, and the interim `Stop::Derived`, which feature 5 deletes. Replaces and
deletes: `Stop::Exception` and `execution`'s arm for a raised exception; `Translate::breakpoint`, `Raise::Breakpoint`, and
`ExitReason::Breakpoint` (feature 1's interim); the raise exit's end of the run; the harness's `exception()` mapping on
`Stop::Exception`. The `exception` field stays as the cause the exception block reads.

## Public API
- Agreed word for word (the human, 2026-12-09). `sim_isa_armv8m::Stop` is `{ Halted, Lockup, Derived }`, `Derived` until
  feature 5, as the README's "Public API" has it
  without `Exception`.
- `CostClass` gains `ExceptionEntry` and `ExceptionReturn` (the human, 2026-12-09).
- `sim_isa_armv8m::Exception`, `Syndrome`, and `StatusRegister` become crate-private, the tests reaching them through the
  `testing` seam (the human, 2026-12-09).

Crate interfaces: `Translate` gains the rare-path helper and loses `breakpoint`; `Raise::Exception` becomes the patchable
exit; `BlockOut` gains the rare-path call form; `Layout` the helper's address.

## Tests that decide "done"
- The oracle tests, with the changes above.
- The author's own, from the pseudocode, each against [exception-model.md](../../hardware/cortex-m33/ref/exception-model.md):
  each exception kind's entry (frame, LR, IPSR, the syndrome bit, the vector's pc); escalation to HardFault, FORCED; a
  HardFault in HardFault locks up; a return from Handler mode, INVPC from the wrong one, an EXC_RETURN in Thread mode and
  through `MOV pc` as an address; SPREALIGN on an SP not 8-byte aligned; a vector with bit 0 clear; a raise in an IT
  block; DEBUGEVT; the cost classes charged; the exception block recompiled after a flush; a raise and a return with no
  exit to Rust (the engine's stats); a steady state of raises and returns that allocates nothing.
- `irqbench` in `./x bench`, `./x bench-reference` against the competitors, and the profiling run.

## Invariants not enforced by types
- `cause-raised`: the exception block runs only with a cause in the state's `exception`, so its rare path's cause asks
  for an exception: `key()` gives the block's key only then, and every exit that reaches it, a raise's, writes the cause
  first. No type carries it, since the cause is a word of the state the generated code writes, read by the code
  the ISA emits; a typed cause would need the state's layout to hold an enum the engine can't see. The author's tests
  of each cause are the check. It goes when an exception's cause is handed to the block as its key's own data.

## Risks
- The cost classes are the M4's until a capture.
- The ISA vectors' harness change is an oracle change; the board's results, the kinds, stay unchanged.
- A fault while stacking stops the core until feature 5.

## Changes by the author
- `sim` and `dynasmrt` build at opt-level 1 in the test and coverage builds, beside sim-engine's and sim-isa-armv8m's
  (Cargo.toml), in place of the harness's change agreed first (one engine per test), which can't keep the exception
  block, since each vector's fresh core flushes the cache: the vectors `undefined::second::t32` and `undefined::off::t32`
  take 0.13 to 0.17 s of CPU against 0.21 to 0.30 s, at a load of 12 to 15 (the human, 2026-12-09; the report).

- The gate counts as passed with its one failure recorded (the human, 2026-12-09): the coverage run's watchdog stops
  sim-vectors' `strd_immediate`, which takes 0.25 to 0.31 s of CPU in the coverage build before this feature and 0.21 to
  0.31 s after it, at the limit of 0.30 s; the backlog's `A-vectors-committed-coverage-time` takes it.

## Changes after the diff read
The departures the diff read accepted (2026-12-09), recorded here:
- While a cause is raised, the state's pc is its return address `ret`, so every exit of the exception block leaves the
  pc an exception's return needs; the INVPC path writes `ret` with its cause.
- TBB and TBH branch through `Interworking::Table`, whose targets lie below 0xE002_0002, so no prefix test is needed;
  BLX through `Interworking::Call` (BranchCall, no exception return [DDI0553 rB.z §C2.4.27 p.581]).
- `Exception::InvPc` marks a return's tail chain: only a return raises it.
- The rare path's `kind` is 0 for an entry and the EXC_RETURN value for a return that faults, decoded by its prefix.
- The frame's 8 stores and 8 loads are one range test against the memory's bound and a loop, not 8 accesses each.
- EXC_RETURN's reserved bits 23:7, bit 1, and FType are ignored, an UNPREDICTABLE case's choice
  ([tzen0.md](../../hardware/cortex-m33/ref/tzen0.md) section 2); MMFAR goes until a source writes it.

## Changes after the design read
The design read's sixteen findings (2026-12-09), folded in, and the human's answers: two cost classes, 12 and 10, cited;
the derived exceptions and the stack-limit check split into feature 4 (now 5); `Exception`, `Syndrome`, and `StatusRegister`
crate-private. The others: the prefix tested before T; the branches without interworking take the fetch fault; `ret` and
the patchable exception exit; the rare path's signature, safety, and memcheck; the harness's table, its rules, and
DEBUGEVT; the drafts of `Stop::Exception`'s sites; a return into an IT block by a real exit; the blocks' stepping
versions; BKPT halting at its own pc; the DebugMonitor bits gone; the items named; the allocation test.
