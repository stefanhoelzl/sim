# Memory access: one path, measured, then a fast path

Status: planning, the concept of the [memory-access milestone](README.md), not measured. Built on the direct x86-64
translator ([handler-tier](../handler-tier/README.md)). What earlier designs planned beyond it is in
[later.md](later.md).

## The concept
Every memory access takes one path: a master issues it, a route leads it to a target, and the target answers it. RAM,
flash, and a peripheral are targets of the same interface. The translator knows no region, no memory, and no
peripheral: for every load and store it emits the address and one call.

```text
 load, store ──► helper ─┐
 core in Rust ───────────┴──► align ──► lookup ──► target: read, write ──► value or fault
 translator ──────────────► execute-never ──► lookup ──► target: peek ──► bytes or fault
```

The path comes first, with no shortcut, and is slow. The human decides the fast path from its measurements. A fast
path is one that any target can use, not a property of RAM and flash, and it changes cost, never an observation: the
path without it stays as its oracle.

## The access
- An access is an address, a width, a direction, and an instant: the cycle of its instruction.
- The translator reads instructions with `peek` ([Executable memory](#executable-memory)), not with an access: it
  reads when a block is translated, ahead of what the core runs and maybe once, so the read has no instant and no
  effect.
- An access carries its alignment rule (`Align::Natural` or `Align::Any`) from the instruction to the core's
  alignment function, not to the target.
- The master, the attributes (privilege, security, memory type), and the kind aren't part of an access, because
  no target reads them; each can become an accessor without a change to a peripheral.

## Alignment
A target sees only naturally aligned accesses, whatever the core or the master. How an unaligned access becomes one is
the core's: conceptually the first stage of the core's route, built as a function on the core's side of the path, which
another master wouldn't call.
- The instruction says whether it may access unaligned; if not, the access faults.
- An unaligned access to Device memory raises UNALIGNED on the M33
  ([instruction set](../../hardware/cortex-m33/ref/instruction-set.md)). Without an MPU, the memory type follows from
  Arm's default memory map, which is fixed.
- Every other unaligned access is split into naturally aligned ones, the largest pieces in address order, as the M33
  does on its bus ([timing notes](../../hardware/cortex-m33/ref/timing-notes.md)). Each piece is looked up by itself.
- An aligned access pays one test.
- Execute-never is the core's too: Arm's default memory map marks regions the core doesn't fetch from, which the MPU can
  change later. The translator's read of such a region faults before the lookup.

## The SoC and its targets
An SoC is one memory domain, known when the simulator is built: accesses happen only inside it. Boards and
environments connect inputs and outputs and never enter the access path.
- Every target is of one type: a description with its window and its two functions. RAM, flash, and a peripheral
  differ only in the description.
- The descriptions are constant data, which the instances of an SoC share; an instance is the SoC's state struct.
- The route from an address to a target is a search of the descriptions.

```rust
struct Target<S> {                                    // a temporary crate interface
    base: u32,
    size: u32,
    peek: Option<fn(&S, u32, Width) -> Result<u32, BusFault>>,
    read: fn(&mut S, Access) -> Result<ReadResponse, BusFault>,
    write: fn(&mut S, Access, u32) -> Result<WriteResponse, BusFault>,
}
```

It is as simple as possible: a slice of them, no builder, no macro, no trait. The public API for building machines comes
later.

## The peripheral API
What a peripheral is written against is public API ([process](../../process/README.md#public-api)); the human agrees
it word for word. Agreed for feature 2:

```rust
pub trait MemoryMapped {
    fn read(&mut self, access: Access) -> Result<ReadResponse, BusFault>;
    fn write(&mut self, access: Access, value: u32) -> Result<WriteResponse, BusFault>;
}

impl Access {                                         // Copy, private fields
    pub fn new(offset: u32, width: Width, at: Instant) -> Self;
    pub fn offset(&self) -> u32;                      // within the target's window
    pub fn width(&self) -> Width;
    pub fn instant(&self) -> Instant;                 // when the access reaches the target
}
impl ReadResponse { pub fn new(value: u32) -> Self; } // Copy, From<u32>, private fields
impl WriteResponse { pub fn new() -> Self; }          // Copy, Default, private fields
impl BusFault { pub fn new() -> Self; }               // Copy, Default, Error, private fields
```

- Reads and writes, not loads and stores: a load is an instruction; exception stacking and a DMA read without one.
- The types are opaque, so each grows without a change to a peripheral: an expiry or a latency on a response, a latency
  on a fault, a property of the access.
- A response that says nothing promises nothing: the framework calls the target at every access. An expiry is a
  contract, not a hint, since a wrong one gives stale values.
- Stages aren't built, but fit between the route and a target: a target sees an offset, not an address, can't tell who
  forwarded the access, and gets the instant at which the access reaches it.
- A peripheral picks the register with a `match` on the offset: about 6 host instructions for a dense one of 20
  registers (counted in the generated assembly).

## Executable memory
What can be executed implements a second trait, beside `MemoryMapped`: RAM and flash implement both, a peripheral only
`MemoryMapped`. Agreed:

```rust
pub trait ExecutableMemory {
    fn peek(&self, offset: u32, width: Width) -> Result<u32, BusFault>;
}
```

- `peek` gives content, not a fetch: `&self` without an instant, so the types say that it has no effect and doesn't
  depend on time. Only interior mutability can break that.
- A fetch as an event (a cache lookup, prefetch, wait states) is a matter of the run, in the order the core executes,
  with the stages' own state; a cache must not see `peek`, or its hits would depend on when blocks were translated. It
  is [later](later.md#deferred).
- A target without `ExecutableMemory` in a region the core may execute from answers a bus fault.
- A debugger's read isn't a `peek`: it is a read by another master, with the effects the chip has
  ([targets](../targets.md), O9), on that master's route.
- Later, executable memory can serve the translator better: its bytes directly, or which of them may change.
- A cache that holds data other than its memory's (stale code after flash programming) needs `peek` through the stage;
  a design question of the caches.

## The helper
- One helper replaces `slow_load` and `slow_store`, which call the address space today
  (`crates/sim-engine/src/native.rs:315`, `crates/sim-engine/src/native.rs:329`). It serves every target and every
  fault.
- The call site passes the address, a store's value, and the access word: width, direction, alignment, and what the
  helper needs to compute the instant.
- The path without a shortcut stays available: it is the oracle for every fast path.
- **The instant:** a block takes the cycles of its most expensive exit off the budget at its entry
  ([early-exits.md](../vectors-and-speed/early-exits.md)), so the instant is a function of the deadline, the budget,
  and a constant of the instruction. A run split at any boundary gives every access the same instant.
- The helper is generic over the SoC; the translated code holds only its address.
- The answer is a value, a fault, or "code changed" ([Code that changes](#code-that-changes)). A fault leaves the
  state as before the instruction, as today.
- The flags and ITSTATE go to their state words before each access, as today.

## Code that changes
RAM is executable memory, as flash is. What RAM adds is that a write can change bytes
that a block was translated from.
- The framework marks each halfword a block was translated from; data beside the code has no mark.
- Every write passes the helper, which tests the marks the write covers: a write by the translated code and one
  by the core in Rust are seen at the same place. A write that leaves the bytes as they were has no effect on code.
- A write that changes marked bytes answers "code changed": the block ends after the running instruction, and the engine
  flushes the whole translation cache, with the mechanism of a full arena, before it runs the next one.
- The next instruction therefore runs the new code. The architecture guarantees that only after DSB and ISB; the
  instruction boundary is the earliest choice, and unlike a block's end it doesn't depend on where runs are sliced.
- An instruction of several stores (STM, PUSH) finishes all of them and its register writes first.
- Invalidating single blocks in place of a flush needs a map from halfwords to blocks and the unlinking of the jumps
  into them; it waits for a workload that shows the need.

## What it deletes
The inline RAM and flash accesses with their region checks, the cold path that tries the flash, `RegionLayout`, the
regions in the context, and `slow_load` and `slow_store`.

## The fast path
Feature 5 measures and proposes no design; the human decides the fast path from its report, and the features from 6 on
build it. Ideas for that discussion, none chosen:
- a target grants direct access to a range: the host memory behind it, read or write, and how long the grant holds (RAM
  without a limit, flash until it is programmed, a status flag until its next change, a FIFO's data register never);
- each access site checks the range its last target granted, with the instructions of today's RAM check;
- a page table from the address to the grant.

An access always needs a check, since most addresses are known only at run time. Today's is `lea`, `cmp`, `ja`, 15.8 %
of the generated code ([overhead](../vectors-and-speed/overhead/README.md)), so about 5 accesses per 100 generated
instructions: each further instruction per access costs about 5 %, an estimate.

## Risks
- Without the fast path the translator is an estimated 2 to 4 times slower, so the milestone stays on its branch until
  the fast path is built.
- The fast path may not regain today's speed; the human decides on feature 5's numbers.

## Open
- Latency: a block's entry proves that its whole cost fits before the deadline, and a run stops at the exact
  instruction because costs are static. A latency charged at an access breaks both. Nothing delays an access
  in this milestone.
- To verify against the Arm manual in feature 2: the default memory map with its execute-never regions, the order of a
  split's pieces, and what an unaligned store leaves whose second piece faults.
- Expected, to verify with the MPU: the split comes before the MPU's check, and the Device check after it, since the
  MPU can change the memory type.
- The layout of `Access` and the responses: an `Access` of over 16 bytes, or a result of over 16 bytes (a read with a
  64-bit expiry), passes through memory instead of registers.
- How a call site encodes the constant of its instant in the access word.

## Decisions
The human's, each with its reason where one was given.
- Load, store, and fetch take one path: a master, a route, a target.
- A machine is SoCs (one memory domain each, known at build time), boards (an SoC and components connected by inputs
  and outputs, without memory access between them), and an environment (boards connected to each other, to the host, or
  to tests, built at run time).
- Building a machine builds a description, which is then instantiated; its interface in this milestone is temporary and
  as simple as possible, the public one comes later.
- The responses of a target are types of their own. Why: expiry and other hints for caching a value can be added.
- Only the SoC level is built in this milestone.
- The first version has no shortcut at all, RAM and flash included. Why: a shortcut must not be special to RAM and
  flash; the fast path built on this version is one every peripheral can use.
- No expiry at the beginning.
- No stage is implemented; the API for memory-mapped peripherals allows adding stages later.
- Code runs from RAM, answered by the RAM as a target. A write that changes translated bytes flushes the whole
  translation cache; the marks are per halfword, in place of the 16-byte granules of [later.md](later.md#decisions).
- A target sees only aligned accesses; the rule is the core's, built as a function and conceptually its first stage.
- The peripheral API of this file is agreed: reads and writes, not loads and stores. Why: a load is an instruction;
  buses, reference manuals, and other simulators' peripherals say read and write.
- What can be executed implements `ExecutableMemory` with `peek`, in place of an executable flag. Why: the translator's
  read is content, not a fetch; fetches can be treated and optimized apart.
- Feature 5 is measurement only; the fast path is discussed on its results.
- 2 % of today's speed is a target for the fast path, not a condition. Why: an address known only at run time needs a
  check on every access.
- The milestone stays on its branch until the fast path is built.
- The memory workloads ([workloads.md](workloads.md)) also run on the competitors; QEMU gets a GPL device for them.
