# Feature 9: early exits by patching

Status: agreed by the human (2026-11-30). Milestone: [vectors-and-speed](README.md). Backlog: `A-exact-event-stops`.

## Goal
Today every exit checks the budget (`mov ecx, cycles ; sub QWORD [r15 + budget], rcx ; js stop`, block.rs:404-411,
424-434), 8.8 % of the generated code in the bench window (overhead/README.md:115), and a run stops at the first
block boundary at or after its deadline, up to 48 instructions late (translator.md, "The block code and
exactness"). The human's design (the milestone's Decisions): a block checks the budget once at its entry against its
most expensive path; where the deadline falls inside the block, the engine patches a `jmp` at the boundary where it
falls to that boundary's exit stub, so the run stops exactly there. Done when a run stops at the instruction boundary
where its deadline falls, the exits check no budget, the speed check's counts drop, and `./x gate` passes.

## How
- **The block's costs:** every instruction charges a fixed cost, and a taken branch or a pc write the refill on top
  (costs.rs:7), so the cycles up to each boundary on the block's straight path and the cost of each exit are known
  when the block is compiled. `BlockOut` keeps, per block, each boundary's code offset and cycles, in Rust beside the
  cache entry, not in the code.
- **The entry:** `sub QWORD [r15 + budget], max ; js partial`, `max` the most expensive exit's cycles: the block is
  charged its worst case up front. An exit that costs less gives the rest back (`add QWORD [r15 + budget], max -
  cost`, one instruction, none on the most expensive exit). The exits lose their check: inside a block that fits, the
  budget can't run out.
- **`partial`** (cold): gives `max` back and leaves to the engine with a reason `Partial`.
- **The engine on `Partial`:** finds the boundary k where the deadline falls (the first whose cycles reach it), writes
  a 5-byte `jmp` to stub k over the code at boundary k (one `alter`), enters the block with the budget check skipped,
  and on the exit restores the bytes (a second `alter`). A run that ends there ends `BudgetSpent`, exactly at k.
- **Stub k** (cold, one per boundary, in the block's code): stores the flags the tracker holds in EFLAGS at k, the
  ITSTATE and pc of instruction k, charges the cycles up to k, and leaves with `Stop`.
- **Where a patch fits:** a `jmp rel32` overwrites 5 bytes. Where the code from boundary k to the next byte any jump
  lands on (an IT skip, a cold path's return) is shorter, the emitter pads boundary k with a multi-byte `nop` to 5
  bytes. The report counts the pads written and executed.
- **One cheaper charge on the way:** the charge loses its `mov ecx`, since `sub QWORD [mem], imm32` takes the
  cycles directly.

## Expected gain
Per executed block, today 3 instructions per exit; after, 2 at the entry and 0 or 1 at the exit, plus any executed
pads. On a block with one exit taken that is 3 against 2 or 3: at most a third of the 8.8 %, about 3 % of the
generated code, less the pads. The main gain is exactness, which firmware with interrupts can observe, and which
feature 10's longer blocks need.

## Public API
`Translator::run`'s doc (sim-engine/src/lib.rs:433, "until its budget is spent at a block boundary") becomes "at the
instruction boundary where its deadline falls"; `RunEnd` and the signatures stay. The crate interface `BlockOut`
gains the boundaries' records and the entry check; `ExitReason` gains `Partial`.

## Tests that decide "done"
- A run with a deadline at each boundary of blocks of the cap, an IT block, a block with a slow access, and a chained
  block stops exactly there, its state, memory, and cycles equal to stepping one instruction at a time.
- The slicing property (props) with deadlines at every instruction, not only at block boundaries.
- After a patched run, the block's bytes equal the unpatched code; the next full run of it chains as before.
- Every boundary of every emitter's code has 5 bytes before the next jump target (a byte test over the instances).
- The ISA vectors, the benchmarks' stored cycles, and slicing unchanged; the speed check's counts lower.

## Mechanisms
- Adds: the entry charge, the give-back, `partial` and `ExitReason::Partial`, the boundary records, the stubs, the
  pads, the patch and restore.
- Replaces: the per-exit check and `Cold::Stop`/`Cold::StopAt` (block.rs:468-473).

## Risks
- A stop inside a block costs two `alter`s (`mprotect` calls). Runs stop at each event once peripherals exist; the
  report measures a stop's cost against compiling a cut copy (the backlog's other option).
- An instruction that writes no code (NOP) shares its code offset with the next boundary; the engine patches that
  offset with the stub of the boundary k it computed, so the stop is still exact. A test covers it.
- The stubs grow each block's cold code; the report gives the compile cost per block.
