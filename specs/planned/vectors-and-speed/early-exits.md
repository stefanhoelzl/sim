# Feature 9: early exits by patching

Status: agreed by the human (2026-11-30); the design read's eleven findings folded in, its two questions decided by
the human, who builds patching without a spike against a cut copy. On feature 13. Milestone:
[vectors-and-speed](README.md). Backlog: `A-exact-event-stops`.

## Goal
Today every exit checks the budget (`mov ecx, cycles ; sub QWORD [r15 + budget], rcx ; js stop`, block.rs `charge`,
`exit_direct`), 8.8 % of the generated code in the bench window (overhead/README.md:115), and a run stops at the first
block boundary at or after its deadline, up to 48 instructions late (translator.md:92-95). The human's design (the
milestone's Decisions): a block checks the budget once at its entry against its most expensive path; where the
deadline falls inside it, the engine patches a `jmp` to that boundary's exit stub. Done when a run stops at the first
instruction boundary at or after its deadline, the exits check no budget, cycles and the speed check's counts drop or
the human accepts them, and `./x gate` passes.

## How
- **Costs** are static (the read confirmed it): a failed condition costs its class, a taken branch the refill on top
  (costs.rs:10-11), and only faults leave before the last instruction.
- **`max`,** the most expensive exit's cycles with the cold raises (memory.rs:345, emitter.rs:517), is computed by the
  ISA from the formed items before it emits (mod.rs:330-348) and passed to `BlockOut`. That no exit costs more is an
  invariant with an entry and a test over every instance. Its type holds at most `i32::MAX`, since `sub QWORD [m],
  imm32` sign-extends; class and block cycles saturate there, and `RefillTooLarge` rejects a refill above it.
- **The entry:** `sub QWORD [r15 + budget], max ; js partial`. An exit that costs less gives back `max - cost` (one
  `add`); a fault gives back `max` less the cycles before it.
- **`partial`** (cold) gives `max` back and leaves with `ExitReason::Partial`; a `#[cold]` function handles it
  (FAILED_APPROACHES.md:282-284). A budget already spent stops with no patch. Where no boundary reaches the deadline
  (it falls in the last instruction or the refill), the engine enters past the check without a patch. An exit that
  reaches Rust to be chained or filled stops there too when the budget is spent, before the target is compiled (else
  an unfetchable target would fault in place of the stop).
- **The patched run:** the engine charges `max`, writes a 5-byte `jmp` to stub k at the first boundary whose cycles
  reach the deadline, enters past the check, and restores the bytes at the exit. Stub k gives back `max - c_k` like
  any exit.
- **Stub k** stores the flags the tracker holds in EFLAGS at k, always the ITSTATE (`it_word` can be unknown after a
  join, emitter.rs:584-596), and the pc. The ISA writes it, from a snapshot of the tracker taken as each instruction
  begins (`Emitter::begin`, emitter.rs:189).
- **Flags nobody computed** (the human): liveness drops the flags that a later instruction overwrites before an
  access, an exit, or an IT-block instruction, so at 7.6 % of the compiled boundaries they are nowhere. There, with
  j the earliest instruction whose flags are stale at k, the record's code offset is b_j, and stub k writes the
  instructions j to k-1 again with every flag live, from the snapshot at j, then stores and leaves. The span holds
  no access, pc write, or IT-block instruction but possibly its first, the last of an IT block (a CMPEQ), written
  with its condition test, so the stub has no cold path and no exit; a run executes it once, since the patch leaves
  the block before j. Normal runs keep their code. An invariant with an entry; the cap-1 test covers it.
- **Boundary records** (code offset, cycles, stub) live in one store of the engine, reserved up front and cleared on a
  flush, so compiling still allocates nothing.
- **The patch is safe without pads:** no jump lands inside (b_k, b_k + 5): an IT skip lands on the next boundary, a
  cold path returns inside its own instruction, and every jump to a label is a rel32 of 5 bytes or more. An invariant
  with an entry; its test compares the jump targets' offsets, recorded by a test seam, with the boundaries (no x86
  decoder, the human).

## Expected gain
At most 2.9 % of the generated code's instructions (3 per executed exit become 2 at the entry and 0 or 1 at the exit).
The give-back is a second read-modify-write of the budget word, a dependency through memory across blocks, so fewer
instructions may not be fewer cycles (FAILED_APPROACHES.md:387-390): cycles are measured A/B too. The main gain is
exactness.

## Public API
`Translator::run`'s doc says "at the first instruction boundary at or after its deadline"; the signatures stay.
`Armv8m::new`'s doc names `i32::MAX` where its `RefillTooLarge` sentence says "a `u32`" (the human). Crate
interface: `BlockOut` takes `max` and the boundary records, the ISA writes the stubs, `ExitReason` gains `Partial`.

## Tests that decide "done"
- A deadline at each boundary of blocks of the cap, an IT block, a block with a slow access or a fault, a NOP, and a
  chained block: pc, state, memory, and cycles equal a `with_block_cap(1)` run to the same deadline.
- The slicing property compares each cut's pc and time with the cap-1 run; "now >= deadline" alone passes a late stop.
- After a patched run the block's bytes equal the unpatched code, and it chains as before.
- The two invariants' tests; the ISA vectors, stored cycles, and no-allocation tests unchanged.
- **Other authors' tests** that rely on the late stop: `first_block` (runs/mod.rs:124-127, 66 call sites),
  sim-engine tests/unit/main.rs:177-191, the doc examples (sim-engine lib.rs:27-36, sim-isa-armv8m lib.rs:16-24). The
  author drafts them uncommitted, each new value derived from the cycle costs; the lead commits them, and the diff
  read checks each value (the human, 2026-11-30).

## Mechanisms
Adds the entry charge, the give-back, `Partial`, the records, the stubs, and the patch; replaces the per-exit check,
`Cold::Stop`, and `Cold::StopAt` (block.rs:326-330, 537-544). Texts that follow: translator.md:92-95 and :113-114,
`ExitReason::Stop`'s doc (block.rs:181), memory-access/concept.md:166-167.

## Risks
- A stop costs two writes of the arena and the `CPUID` of each entry after them (two-maps.md), no system call.
- A run resumed inside a block compiles a block keyed there, up to one per instruction of a hot block. The report
  gives the blocks compiled per stop, a stop's measured cost (against compiling a block, the cut copy's cost), and the
  compile cost with the stubs.
