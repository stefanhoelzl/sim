# Memory access: one path, measured, then a fast path

Status: planning, the concept of the [memory-access milestone](README.md), not measured. Built on the direct x86-64
translator (handler-tier (`specs/planned/handler-tier/README.md` at `983c36404`)). What earlier designs planned beyond it is in
[later.md](later.md).

## The concept
Every memory access takes one path: a master issues it, a route leads it to a target, and the target answers it. RAM,
flash, and a peripheral are models of the same interface. The translator knows no region, no memory, and no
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
- An access is an address, a width, a direction, and an instant: the world time at which it reaches its target.
- The translator reads instructions with `peek` ([Executable memory](#executable-memory)), not with an access: it
  reads when a block is translated, ahead of what the core runs and maybe once, so the read has no instant and no
  effect.
- An access carries its alignment rule (`Align::Natural` or `Align::Any`) from the instruction to the core's
  alignment function, not to the target.
- The master, the attributes (privilege, security, memory type), and the kind aren't part of an access, because
  no target reads them; each can become an accessor without a change to a peripheral.

## Time
The world clock, in ticks of 1 ps, is the one source of time; every other clock is derived from it, the core's cycles
included.
- The translated code counts the core's cycles in its budget. A block takes the cycles of its most expensive exit off
  the budget at its entry (`specs/planned/vectors-and-speed/early-exits.md` at `983c36404`), so the cycle at which an access's
  instruction starts is the cycle at which the budget is 0, `end`, less the budget, less a constant of the instruction
  ([instant.md](instant.md#why-the-cycle-is-right)).
- The engine keeps `end` in the context: the cycle of the run's entry plus the budget at entry. The deadline isn't
  enough: the engine clamps the budget at entry when the deadline is far (`crates/sim-engine/src/lib.rs:529`).
- The instant is the edge of that cycle, the cycle times the core clock's period: one multiplication for a period of
  whole ticks (6 250 ticks at 160 MHz). A period that is no whole number of ticks (48 MHz, 120 MHz) waits
  for backlog `A-clock-definitions`; until then the machine refuses such a core clock.
- A run split at any boundary gives every access the same instant.

## Alignment
A target sees only naturally aligned accesses, whatever the core or the master. How an unaligned access becomes one is
the core's: conceptually the first stage of the core's route, built as a function on the core's side of the path, which
another master wouldn't call.
- The instruction says whether it may access unaligned; if not, the access faults. On the M33, `CCR.UNALIGN_TRP` makes
  unaligned `LDR`, `STR`, and their halfword forms fault too
  ([instruction set](../../hardware/cortex-m33/ref/instruction-set.md)); the core doesn't model `CCR` today, and the
  rule takes it in when it does.
- An unaligned access to Device memory raises UNALIGNED on the M33
  ([instruction set](../../hardware/cortex-m33/ref/instruction-set.md)). Without an MPU, the memory type follows from
  Arm's default memory map, which is fixed.
- Every other unaligned access is split into naturally aligned ones, each looked up by itself. The M33 does it on its
  bus as "two or more aligned" transfers ([timing notes](../../hardware/cortex-m33/ref/timing-notes.md)); the pieces
  and their order are to verify.
- An aligned access pays one test.
- Execute-never is the core's too: Arm's default memory map marks regions the core doesn't fetch from, which the MPU can
  change later. The translator's read of such a region faults before the lookup.

## The SoC and its targets
An SoC is one memory domain, known when the simulator is built: accesses happen only inside it. Boards and
environments connect inputs and outputs and never enter the access path.
- RAM, flash, and a peripheral are models; RAM and flash keep no framework data.
- Every target is of one type: a description with its window and its functions. Models differ only in the
  description.
- The descriptions are constant data, which the instances of an SoC share; an instance is the SoC's state struct.
- The route from an address to a target is a search of the chip's windows.

```rust
struct Target<S> {                                    // a temporary crate interface
    base: u32,
    size: u32,
    peek: Option<fn(&S, u32, Width) -> Result<u32, BusFault>>,
    read: fn(&mut S, Access) -> Result<ReadResponse, BusFault>,
    write: fn(&mut S, Access, u32) -> Result<WriteResponse, BusFault>,
}
```

It is as simple as possible: a slice of them, no builder, no macro, and one trait, `Chip`, which names the slice and the
state struct as a type ([chip-type.md](chip-type.md)). The public API for building machines comes later.
- **Loading and inspecting:** the ELF loader and the harnesses (the bench runner's results, the ISA tests) reach the
  models through the SoC state struct's fields, with the models' own methods: no access, no master, no time. A
  debugger's read is a master's read ([Executable memory](#executable-memory)); a harness's is not.
- `CortexM::new` and `CortexM::address_space` take and give the SoC in place of the `AddressSpace`; they are a crate
  interface, as temporary as the description.

## The peripheral API
What a peripheral is written against is public API ([process](../../process/README.md#public-api)); the human agrees
it word for word. Agreed for feature 3:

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

- `Width` and `Instant` are public API through these signatures; `Width` is `#[non_exhaustive]`, so a 64-bit bus fits
  later.
- Reads and writes, not loads and stores: a load is an instruction; exception stacking and a DMA read without one.
- The types are opaque, so each grows without a change to a peripheral: an expiry or a latency on a response, a latency
  on a fault, a property of the access.
- A response that says nothing promises nothing: the framework calls the target at every access. An expiry is a
  contract, not a hint, since a wrong one gives stale values.
- Stages aren't built, but fit between the route and a target: a target sees an offset, not an address, can't tell who
  forwarded the access, and gets the instant at which the access reaches it.
- A peripheral picks the register with a `match` on the offset: about 6 host instructions for a dense one of 20
  registers, an estimate from one sample compiled in release.

## Executable memory
Built by feature 14 ([code-tracking.md](code-tracking.md)) as `Peek`, content read ahead: `ExecutableMemory` is
renamed, and whether code may run at an address is the ISA's, by region.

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
- The call site passes the address, a store's value, and the access word: width, direction, alignment, and the
  constant of its instant ([Time](#time)).
- The path without a shortcut stays available: it is the oracle for every fast path.
- The access is generic over the chip and the form: the lookup, the target's code, and the cold paths. Alignment, the
  tables, and the engine aren't; one test chip runs every region of the generic code, since llvm-cov counts a
  function's best instance (`FAILED_APPROACHES.md`, "llvm-cov counts the best single instantiation")
  ([chip-type.md](chip-type.md)). The translated code holds only the helpers' addresses.
- The answer to the translated code is a value, a fault, or "code changed" ([Code that changes](#code-that-changes)).
  A fault leaves the core's registers as before the instruction, as today; what the instruction wrote to memory
  before the fault stays written: the stores of an `STM` before it, and the pieces of a split access before it
  ([feature 4](helper.md#how-it-works)).
- The flags and ITSTATE go to their state words before each access, as today.

## Code that changes
Built by feature 14 ([code-tracking.md](code-tracking.md)) without marks: the core keeps one translated range per
target, and a write that a target with `peek` accepts into its range discards the code, whether or not its bytes
changed; the rule of the same bytes below is gone.

Code runs from any `ExecutableMemory`, RAM included. Which bytes were translated is the framework's knowledge, never a
model's.
- The framework marks, per target, each halfword a block was translated from; data beside the code has no mark.
- A write to a target with translated code, one flag per target, tests the marks the write covers, after the target's
  write; a write to any other target tests the flag alone. A write by the translated code and one by the core in Rust
  are seen at the same place. A write that leaves the bytes as they were has no effect on code.
- A write that changes marked bytes answers "code changed": the block ends after the running instruction, and the engine
  flushes the whole translation cache, with the mechanism of a full arena, before it runs the next one.
- The next instruction therefore runs the new code. The architecture guarantees that only after DSB and ISB; the
  instruction boundary is the earliest choice, and unlike a block's end it doesn't depend on where runs are sliced.
- An instruction of several stores (STM, PUSH) finishes all of them and its register writes first.
- Content a model changes without a write to it (a flash controller programming flash) isn't seen; a way for a model
  to say so comes with flash programming. In this milestone only RAM's content changes, and only by writes.
- A fast path later doesn't grant marked ranges, so writes there still reach the test.
- Invalidating single blocks in place of a flush needs a map from halfwords to blocks and the unlinking of the jumps
  into them; it waits for a benchmark that shows the need.

## What it deletes
Each with what replaces it:

| Deleted | Replaced by |
|---|---|
| the inline RAM and flash accesses, their region checks, and the cold path that tries the flash (`crates/sim-isa-armv8m/src/translate/memory.rs`) | the call of the helper |
| `slow_load`, `slow_store` | the helper |
| `RegionLayout`, `Layout.regions`, `BlockOut::regions`, `REGIONS` and the regions' host addresses in the context | nothing: the translator knows no region |
| the engine's `compiled_for` and its flush on another region layout | nothing |
| `Context.space` | the SoC behind the helper |
| `AddressSpace`, `AddressSpaceBuilder`, `HostRegion`, `host_regions` | the SoC's description and state struct, with RAM and flash models |
| `FaultKind::ReadOnly`, `FaultKind::NotExecutable` | `BusFault` and the core's execute-never check |
| the `Code` trait | `ExecutableMemory::peek` |
| the `memory::Access` enum (read-only or read-write) | nothing; its name goes to the public `Access` |

## The fast path
Feature 7 measures and proposes no design; the human decides the fast path from its report, and the features from 8 on
build it. Ideas for that discussion, none chosen:
- a target grants direct access to a range: the host memory behind it, read or write, and how long the grant holds (RAM
  without a limit, flash until it is programmed, a status flag until its next change, a FIFO's data register never);
- each access site checks the range its last target granted, with the instructions of today's RAM check;
- a page table from the address to the grant.
- register descriptions (the human, 2026-12-02): when it is wired, a peripheral describes its window by ranges of
  offsets: storage (an inline load, or an inline store through a write mask), read with a side effect, write with a
  side effect (both a call through `MemoryMapped`), or write ignored (an inline no-op). The view is the register
  state: the framework stores into it inline, and the peripheral reads it when it runs, so a storage range needs no
  notification. A register whose value changes with time is a read with a side effect. The peripheral may change its
  description, only inside its own call; a class table per page checked at run time needs no invalidation, a baked
  one does. RAM is storage, flash storage and write ignored. The oracle: every range a side effect, the same
  observations. Open: what "storage" promises (a reload register a scheduled event read already), words mixing
  storage and side-effect fields (bit masks), and the granule of pages several peripherals share. An earlier step
  towards it: an event per access, deferred or immediate, delivered when something reads the peripheral's state.

Prior art: SAFIREFUZZ (USENIX Security 2023) rehosts Cortex-M firmware near native speed, and has to make memory and
peripheral accesses cheap; feature 7's report reads it.

An access always needs a check, since most addresses are known only at run time. Today's is `lea`, `cmp`, `ja`, 15.8 %
of the generated code (overhead (`specs/planned/vectors-and-speed/overhead/README.md` at `983c36404`)), so about 5 accesses per 100 generated
instructions: each further instruction per access costs about 5 %, an estimate.

## Risks
- Without the fast path the window runs 2.3 to 26.8 times the host instructions, 11.3 times over all the benchmarks,
  measured with every access on the slow path ([feature 4](helper.md#speed)), so the milestone stays on its branch
  until the fast path is built.
- The fast path may not regain today's speed; the human decides on feature 7's numbers.

## Open
Each with the feature that settles it.
- Latency: a block's entry proves that its whole cost fits before the deadline, and a run stops at the exact
  instruction because costs are static. A latency charged at an access breaks both. Nothing delays an access
  in this milestone; the backlog's caches and fetch timing settle it.
- Against the Arm manual, in feature 4: the default memory map with its Device and execute-never regions, the pieces of
  a split and their order, and what an unaligned store leaves whose second piece faults.
- Expected, to verify with the MPU (backlog `A-mpu-enforce`): the split comes before the MPU's check, and the Device
  check after it, since the MPU can change the memory type.
- The layout of `Access` and the responses, in feature 3: an `Access` of over 16 bytes, or a result of over 16 bytes
  (a read with a 64-bit expiry), passes through memory instead of registers.
- How a call site encodes the constant of its instant in the access word: settled in feature 3, in bits 31:9 of the
  word, a block's cycles capped at 2^23 - 1 ([models.md](models.md#decisions)).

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
- Code runs from RAM. A write that changes translated bytes flushes the whole translation cache; the marks are per
  halfword, in place of the 16-byte granules of [later.md](later.md#decisions).
- RAM is a model like any other; the marks of translated code are the framework's. Why: which code is translated is
  the framework's knowledge, not a model's.
- A target sees only aligned accesses; the rule is the core's, built as a function and conceptually its first stage.
- The peripheral API of this file is agreed: reads and writes, not loads and stores. Why: a load is an instruction;
  buses, reference manuals, and other simulators' peripherals say read and write.
- What can be executed implements `ExecutableMemory` with `peek`, in place of an executable flag. Why: the translator's
  read is content, not a fetch; fetches can be treated and optimized apart.
- An access's instant is world time; the world clock is the source of every other clock, the core's included.
- `Width` is `#[non_exhaustive]`; `CortexM::new` and `CortexM::address_space` are a crate interface.
- Feature 7 is measurement only, with study code that isn't merged; the fast path is discussed on its results. A
  profiling mode that keeps such counts is backlog `B-profiling-mode`.
- 2 % of today's speed is a target for the fast path, not a condition. Why: an address known only at run time needs a
  check on every access.
- The milestone stays on its branch until the fast path is built.
- The memory benchmarks are our own, one per part (`membench-data`, `membench-code`, `membench-registers`): the
  patterns of open firmware (Zephyr, FreeRTOS, Embassy, HALs, large open embedded projects) compiled into
  self-contained benchmarks, like CoreMark; only `membench-registers` uses bench peripherals. Why: no recognized
  benchmark covers memory access on a microcontroller; a benchmark isn't a probe. Its parts are superseded by the next
  decision and feature 1's report: `membench-system`, `membench-arrays`, `membench-code`, `membench-registers`.
- Each part is one benchmark per kernel and one mix of the part's kernels in the study's proportions. Why: a kernel's
  cost and target show alone, and the mix keeps what only code run together shows.
- Probes, which isolate one mechanism, run only in spikes and in feature 7's study.
- The benchmarks also run on the competitors, compared only by `./x bench-reference`; QEMU gets a GPL device for them.
