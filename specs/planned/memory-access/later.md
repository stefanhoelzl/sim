# Later than the access path: stages, shapes, and expiry

Status: evidence, not a design of the [memory-access milestone](README.md), whose concept is [concept.md](concept.md).
A part of this file enters a design when a measurement shows that a feature needs it
([principles](../../architecture/principles.md#measured-not-assumed)). Where this file says "this milestone", it means
the milestone's earlier scope. It was written for the direct x86-64 translator (R76,
handler-tier (`specs/planned/handler-tier/README.md` at `983c36404`)); the numbers come from the spikes in [spikes/](spikes/), which ran on
earlier engines: [mmio.md](spikes/mmio.md), [irq.md](spikes/irq.md), and [e2-slowpath.md](spikes/e2-slowpath.md).
[pipeline.md](pipeline.md), [now.md](now.md), [advance.md](advance.md), [dependencies.md](dependencies.md), and
[model-api.md](model-api.md) are evidence in the same way; they predate the direct translator and assume an IR and an
interpreter. The ideas before R76 were numbered 1 to 11 and the review's holes H1 to H12;
[where they went](#where-the-earlier-ideas-went) maps each to this file.

## The concept
Every memory access takes one path: a master issues it, a route of stages carries it, and a target answers it. The
core's loads, stores, and fetches take that path, and so do the accesses the core model makes in Rust. Translation
resolves each part of an access as early as the part is known, and checks at run time only what can change there.

A register is flip-flops: a read is wiring from state, with no logic running, and logic runs only at events (a clock
edge, a write, a request). So in the simulator, a peripheral's registers are memory with time attached, and model
code runs only at events. An access to a peripheral never ends a block. A block ends only at a fault, at an exception
the core takes, at the deadline, or at a write to the code it runs.

```text
 master ──► route: stage ──► stage ──► ... ──► target
 read   ──► inline: load the word from the target's host page, compare its expiry with now
 write  ──► inline when it only stores into the page; else the helper call
 fetch  ──► at translation, through the fetch route; the code's granules become dependencies
 helper ──► one call convention into Rust; the answer says: value, stall, posted, fault, or interrupt due
 time   ──► the deadline is the agenda's minimum; the budget only notices elapsed time
```

## The access
- An access is an address, a width, a kind (read, write, or fetch), the master, and the attributes.
- **The address** comes with what translation knows of it: a constant, a base the site saw last, or nothing.
- **The attributes** are a type the ISA or the SoC defines, for example Arm's privilege, security state, memory type,
  and exclusive access, or RISC-V's privilege mode. The framework only compares and hashes them, so that translation
  can bake them or key on them; only the stages the same machine supplies read them.

## Routes and stages
- A route is machine data, fixed when the machine is built: the stages from one master to one target, in order. On
  the U585 the core's code bus passes SAU, MPU, ICACHE, then FLASH or SRAM; the system bus passes SAU, MPU, the bus
  matrix, the clock gate, the firewall, and the APB bridge ([chip.md](../../facts/chip.md)).
- A stage can check an access (a fault), delay it (a latency), answer it in place of the target (a cache), or change
  it (a remap, or the APB bridge copying a byte to every lane).
- A stage tells translation what it contributes to an access: nothing, a static latency, a fault, or a call on every
  access. A stage's contribution can depend on its configuration fields; translation bakes them, and a write to one
  re-resolves the units that baked it ([dependencies.md](dependencies.md)).
- The stages of this milestone keep no history: fixed wait states and the lane rule. Stages with history (caches, a
  read buffer, prefetch) plug into the same interface later; see [Deferred](#deferred).

## Targets and shapes
Each access gets one of the five shapes of [pipeline.md](pipeline.md) (direct, inline, guarded, call,
generic). Every shape is exact; the shape changes cost, never an observation.

| Target | Read | Write |
|---|---|---|
| a peripheral word | inline: the load and the expiry compare | inline when it only stores; else the helper |
| RAM | direct | direct; a granule test where translated code lies |
| flash | direct | the helper (the flash controller's model decides) |

An access is direct only while no stage on its route keeps history; a stage's static latency is charged to the
instruction either way.

## Inline reads
- Each peripheral's register block is a host page laid out like the guest's, holding the current value of every
  word. A shadow page beside it holds each word's expiry, the instant until which the value holds.
- A read is a load from the page plus a compare of the word's expiry with now: about 9 host instructions behind a
  site guard, against about 213 for a call (mmio spike, "Memoization").
- A word past its expiry takes the helper call, which advances the model and serves the word again.
- **The inline formula:** a word whose value is a function of time (a counter) gets an expression the read evaluates
  inline, for example linear in now. The expressions are designed later.
- **Now** inside a block is a fixed formula of the run's deadline, the budget, and the instruction's static cycle
  offset in the block: the block takes the cycles of its most expensive exit off the budget at its entry and gives the
  rest back only at its exits, so until then the budget holds its value at the block's entry less a constant of the
  block. The context holds the deadline beside the budget for this.

## Inline writes
- A write is inline when it only stores into the register page and has no effect: a store with the word's write mask,
  no handler, and no read of state that decides the mask (H8: fields locked while enabled take the helper).
- A storage-only write is an x86 emitter, like an instruction's (R76): a load, an `and` and `or` with the mask, a
  store, and the expiry of the words that depend on it. The mmio spike measured 254 host instructions for a storage
  write through a call, against a target of 10.
- Every other write takes the helper call.

## Finding the page
- GCC keeps a peripheral's base in a register, so the compiled images have no hot constant-address site (mmio spike,
  "Surprises"). Each access site has a guard (S-6): one compare of the address's page with the page the site saw
  last, then the inline access.
- The translator's regions (8 in the context) don't hold every peripheral: MMIO pages go through a page table.
- Several peripherals share a 4 KiB page on the U585, in 1 KiB slots (H11): the page table's granule is the slot.

## Latency
- An instruction's cycles are its cost class's cycles from the core model's table plus the stalls of its own
  accesses. The table holds the cost at zero wait states.
- A static latency (a fixed wait state, for example SRAM `WSC`) is a constant translation adds to the instruction's
  charge; its configuration field is baked.
- A latency known only at run time is the helper's stall answer: the helper lowers the budget, so every later now in
  the block is later by it, and the earlier instructions keep theirs.
- Fetches cost no wait states in this milestone: their latency comes from the flash read buffer, prefetch, and the
  ICACHE, which keep history ([Deferred](#deferred)).

## Code that changes
- Code may run from any readable memory, RAM included. A fetch from a region the route doesn't allow to execute
  faults as the ISA says.
- Translated code registers the code granules it came from as a dependency ([dependencies.md](dependencies.md)).
  A granule is 16 bytes, a framework constant: it changes host cost, never an observation, so it is no machine
  option. Why 16: the store test costs the same at any granule; a false invalidation needs data within 16 bytes of
  code; one granule is one U585 flash quad-word.
- A store's direct shape tests the granule's byte only on pages that hold translated code; translating code on a page
  re-resolves the stores that baked "no code here".
- A write into a granule invalidates the units on it. A unit that is running ends at its next instruction boundary;
  the architecture guarantees the new code only after DSB and ISB, so the earliest boundary is a deterministic choice.
- Flash programming invalidates through the flash controller's model; a bank swap or a remap is a configuration field
  the units baked.

## The helper call
One call convention for every call from translated code into Rust: the access helper, the model's handlers, and the
core's helpers.
- **The signature:** `unsafe extern "sysv64" fn(ctx: *mut Context, a: u32, b: u32, word: u32) -> u64`, the
  arguments in rdi, rsi, rdx, and rcx.
- **The call site:** `a` in eax, `b` in edx, `mov ecx, word`, `call rel32` to the helper's stub in the arena, and one
  test of the answer's high half.
- **The stub:** one per helper, written once beside the entry and exit stubs. It saves the caller-saved mapped
  registers that are live, aligns the stack, moves the context to rdi and eax to esi, calls the helper, restores the
  registers, and returns.
- **The word:** the access width, direction, alignment, and the instruction's cycle offset in the block, so the
  helper computes the exact now.
- **The answer:** `value | kind << 32 | latency << 40`. The kinds:
  - value: the result, the block continues;
  - stall: the helper subtracted the latency from the budget, so every later now in the block is later by it;
  - posted: a write the model takes later, the block continues;
  - fault: the existing fault exit, the state as before the instruction;
  - interrupt due: the cold path charges the block up to and including the instruction and takes the existing stop
    exit with the next pc, or enters the exception (see below).
- One access helper replaces `slow_load` and `slow_store` (`crates/sim/src/exec/block.rs:443-483`): the direction is
  a bit of the word, and a load ignores `b`.
- **Evidence:** this is the E2 spike's hand-emitted variant E2d. The mechanism costs 15 host instructions per call
  beside the handler, and the answer test 3 on the hot path (e2-slowpath.md sections 2 and "The common path with
  all cases present").

## Flags and registers on the cold path
The guest's compiler already decides which flags and registers are live; the translator uses that instead of saving
everything.
- **Flags:** today every access, the RAM fast path included, stores the flags and ITSTATE to their state words first
  (`crates/sim-isa-armv8m/src/translate/memory.rs:66-71`), because the region check's `cmp` clobbers EFLAGS. A
  flag-free check keeps EFLAGS: `lea ecx, [rax - base]`, `shrx ecx, ecx, log2(len)`, which is zero inside the region,
  and `jrcxz` to the access. The regions are then powers of two, with guard bytes past the end for a word at the last
  bytes. The flags and ITSTATE go to the state words only on the cold path, and come back after the call only if
  they're live after the instruction. A fault still leaves exact flags: the fault handler stacks xPSR, which firmware
  reads.
- **Registers:** the translator sees the whole block, so a mapped guest register that the block writes again before
  it reads it is dead at the call, and the stub doesn't save it. This assumes nothing about the guest's ABI, so
  hand-written assembly stays exact.
- **The static map fits AAPCS:** R0 to R3, the guest's scratch registers and the most likely to be dead at an access,
  are in caller-saved host registers; R6, R7, SP, and LR, which live long, are in callee-saved ones and need no save.

## Interrupts, the deadline, and the budget
- The models are deterministic, so the instant of the next interrupt is known. The run's deadline is the agenda's
  minimum ([advance.md](advance.md#what-ends-a-run-the-agenda)).
- Only these move it earlier, and each tests for "interrupt due":
  - an access to a model, through the helper's answer;
  - the core's own instructions CPSIE, `MSR` to PRIMASK, BASEPRI, or FAULTMASK, and the exception return, through
    a core helper;
  - an input from the host, which arrives only between runs.
- An access whose shape access resolution proved silent can't move it, so its inline path tests nothing; that holds
  for RAM and flash reads, not for a flash write or an access a firewall answers with an event.
- **The budget** only notices elapsed time: loops without an access (`while (!flag) {}` on a flag only an ISR sets, a
  delay loop, `b .`) let time reach the deadline with nothing else to see it. The check is at each block's entry,
  2 host instructions (`sub` of the block's most expensive exit from the budget, `js`), and an exit that costs less
  gives the rest back (`add`).
- **Exact stops:** a block's entry tests whether the deadline falls inside the block; only then the engine patches a jump
  to its stop routine in at the boundary where it falls, and the run stops at the exact instruction
  (`specs/planned/vectors-and-speed/early-exits.md` at `983c36404`; ideas `B-jit-segment-charge`).
- **No spill:** the budget is in memory (R76 point 7), so a helper reads and lowers it in place; the spill and reload
  around every call and the invariant `budget-spilled-around-calls` of [now.md](now.md) don't apply.
  Lowering the deadline rebases the budget, so now stays the same (now.md, "The deadline is a view of the agenda").

## Exception entry and return
The milestone that adds exceptions builds this section; memory-access leaves "interrupt due" out of the answers until
then.
- Entry and return take the access path of this concept with the core as master, so the vector read is a data read
  (backlog `A-vector-table-data-read`).
- Entry and return are the Rust pseudocode of the core model, called inside the run: one
  mechanism, with every fault path (irq spike, "The pseudocode rule and one mechanism").
- On "interrupt due", the cold path stores the map, the flags, and ITSTATE to the state words, and calls the entry
  helper. The helper stacks the frame, activates the exception, and returns the vector's pc. The cold path reloads
  the map and jumps through the indirect table. A path that leaves the core not running (lockup, sleep) exits.
- The return works the same way at a branch to an `EXC_RETURN` value.
- **The RAM fast path in Rust:** the pseudocode's stacking stores and unstacking loads write and read the host page
  directly when the frame lies in a RAM region and no check applies (stack limit, MPU); every other case takes the
  generic bus path, in the same function. The irq spike's 8 stacking stores through the bus cost 1 290 host
  instructions, about 160 each.
- **Evidence:** the irq spike took the entry, the return, and WFI inside the run: runs per interrupt from 4 to 2,
  Zephyr `kernel.timer` 15.3 % fewer host instructions per guest ms.

## Where the cost is
The call is cheap; the framework's bookkeeping behind it costs more: advancing the model to now, running the view,
expiring the served values a write changed, delivering changed outputs, and updating the agenda.
- On the legacy framework, the mmio spike's call site is about 15 host instructions and the bookkeeping about 200
  (`read_entry` 82, `Board::after` 97); a timer interrupt is 33.7 k, of it the guest's own code 230 (irq spike).
- On the design of [advance.md](advance.md), the framework-core spike
  ([core.md](spikes/core.md)) measured `advance` with nothing due at 7 host instructions, the end of an
  operation at 10, a view rerun at 74, an agenda key move at 77, an acting write without a consumer at 152, and a
  timer interrupt at 4.1 to 5.3 k with 3 run ends (WFI, exception return, CPSIE).
- A run end costs about 1 to 2.6 k (irq spike), the largest share of that interrupt. The helper calls and the
  exception entry inside the run remove those run ends; the inline reads and writes avoid the call.

## Deferred
Backlog items of soc-boot, topic memory-access; each uses the routes and stages of this concept.
- **DMA** (`A-dma-transfers`): other masters on their own routes, transfers driven by models, and compiled transfer
  loops: when firmware enables a channel, the framework compiles a transfer loop for it, with the inline read and
  write of source and destination, bounded by the same deadline. A transfer into translated code invalidates through
  the code granules.
- **Caches and fetch timing** (`A-caches-fetch-timing`), after DMA: stages with history, exact by default.
  - A stage declares its hit check as data from a small set of lookup forms (the tag array's place, the line size,
    the sets, the ways, the update on a hit, whether the stage holds the data); the framework emits each form once
    per host. Misses, fills, replacement, invalidation, and counters are the stage's Rust.
  - A stage no form fits takes the call shape: exact, slower. A simplified stage (always a hit) is another
    implementation of the same interface.
  - Fetch latency goes to the instruction whose bytes start a new line and to the first one after a taken branch; with
    a cache, an inline tag check at each line crossing, a miss answering stall.
  - A stage can hold data, so a write-back cache that DMA bypasses, and stale code after flash programming, are
    exact.
- **The MPU** (`A-mpu-enforce`): a stage whose configuration changes at every RTOS context switch; a guard on the
  region configuration, or units keyed by a configuration context id.

## Dropped
- **Inline exception stacking** (the frame pushed by generated code, the rest in Rust): two mechanisms for one
  concept, saving about 20 host instructions on a path whose target is about 5 k.
- **The expiry folded into the deadline** (idea 2): 4 host instructions saved per read, a run exit per acting write,
  wrong results on words with state-dependent read effects (pipeline.md P3).
- **The effect queue** (idea 5): superseded by the pending set of advance.md.

## Where the earlier ideas went
| Earlier | Here |
|---|---|
| 1, register words in host memory; 9, cache layout | [Inline reads](#inline-reads) |
| 2, expiry folded into the deadline | [Dropped](#dropped) |
| 3, now from the budget | [Inline reads](#inline-reads) (now), [Interrupts, the deadline, and the budget](#interrupts-the-deadline-and-the-budget) (no spill) |
| 4, write forms | [Inline writes](#inline-writes) |
| 5, the effect queue | [Dropped](#dropped) |
| 6, every master through the same pipeline | [The concept](#the-concept), [Exception entry and return](#exception-entry-and-return), [Deferred](#deferred) |
| 7, interrupt lines as served values; 11, work only for observers | advance.md, "Outputs, inputs, and delivery" and the agenda |
| 8, the model API | model-api.md |
| 10, one invalidation mechanism | dependencies.md |
| H1, H2, H5 (the fold and the queue) | dropped with ideas 2 and 5 |
| H3, H4, H6, H7 | now.md and advance.md; H7's lowered deadline is the "interrupt due" answer |
| H8, write forms' hidden effects | [Inline writes](#inline-writes): only storage-only writes are inline |
| H9, lanes | [Open](#open) |
| H10, open forms at run-time addresses | [Finding the page](#finding-the-page) |
| H11, several peripherals in one page | [Finding the page](#finding-the-page) |
| H12, other readers | [Open](#open) |

## Open
- The cost of a timer interrupt on the direct translator, once exceptions exist: the estimate of the work it needs is
  about 400 to 500 host instructions with the guest's code, against 4.1 to 5.3 k on the framework-core spike. The
  estimate, not measured:

  | Step | Work | Host instructions |
  |---|---|---:|
  | waiting | none: the deadline is the timer's wrap, and WFI moves now to it | about 0 |
  | the wrap | UIF set, the next wrap, the line raised and pended in the NVIC | about 50 |
  | exception entry | the priority decision, 8 stacking stores, the vector, IPSR, LR, and SP | about 100 |
  | the ISR | 7 guest instructions and the `SR` store through the helper: W1C, the line lowered, the NVIC updated | about 130 |
  | exception return | 8 unstacking loads, the deactivation, the test for another pending interrupt | about 80 |
- The cost of a run end and re-entry on the direct translator: the stubs are about 20 host instructions each, plus
  the run loop; not measured.
- The inline formula's expressions.
- The site guard's invalidation: flash code can't be invalidated per site (mmio spike).
- The stage interface and the attribute type as Rust traits; both are public API, agreed by the human.
- The 16-byte granule against a synthetic curve (writes at a variable rate and distance from a hot RAM function),
  once a workload runs code from RAM.
- The flag-free check against today's, measured on the benchmarks; and whether the flags then stay in EFLAGS across
  blocks (R76 point 5 measured that with slow paths that needed the flags in memory).
  The baseline is the translator's profile (vectors-and-speed/overhead (`specs/planned/vectors-and-speed/overhead/README.md` at `983c36404`)):
  over all 20 benchmarks' bench window, the region checks are 21.1 % of the generated code (15.8 % `lea`/`cmp`/`ja`,
  4.7 % the region's host address reloaded before each access), the flag stores before an access 2.8 %, and 1 766 863
  flash loads fail the RAM check before the flash's cold path. Two ideas to measure with it: one check per block for
  SP-relative accesses with known offsets, with a per-access fallback for exactness; and guard pages for RAM, an open
  question of `A-guard-arena-design` (host faults, which R4 rules out for MMIO).
- Lanes (H9): an APB byte write acts as the byte copied to every lane; AHB peripherals take real byte writes.
- Other readers (H12): a debugger peek reads views, a DMA read applies read effects, and snapshots cover the pages,
  the shadows, and the expiries.

## Decisions
The human's, each with its reason where one was given; made for the earlier scope, they hold when a design takes the
part up.
- DMA, then caches and fetch timing, are backlog items, not milestones (soc-boot, topic memory-access); the MPU waits
  for `A-mpu-enforce`.
- Caches are exact by default, behind a generic stage interface for any SoC; simplified implementations may follow.
- Translated code depends on 16-byte code granules, a framework constant, chosen without a measurement. Why: the store
  test costs the same at any granule, and 16 bytes keeps false invalidations rare. Replaced by marks per halfword
  ([concept.md](concept.md#code-that-changes)).
- The model API is ergonomic for agents, who write most model code: generic building blocks, no syntax for a
  particular peripheral.
- Calls into model code are as cheap as possible and rarely needed; inlining model code into guest code is no goal.
  Why: most of a model call's cost is framework bookkeeping, not the call.
- The core and its tightly coupled interrupt controller are one model (Arm: the NVIC and the SCB). Why: the exception
  pseudocode updates their state several times within one step.
