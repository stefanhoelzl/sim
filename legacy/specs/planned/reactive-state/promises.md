# Reactive state: promises

Status: signed off by the human in the design discussion; four design reviews applied ([decisions](decisions.md))
Item: `A-reactive-state`
Read first: [reactive state](README.md), [model reference](docs/reference/model/model.md)

What the framework guarantees to a model author and to firmware: the meaning of an instant, of time, of an access,
and of a transfer; which results the oracle tests hold equal; what each kind of access costs; and what the framework
does not model. The model API itself is in the [model reference](docs/reference/model/model.md) and the pages it
links; this file names its types only to say what the framework promises about them. Each phase keeps the promises
of what it built from its checkpoint on ([phases](phases.md)); until then, today's mechanism keeps today's guarantees.

```text
 pre-state of t ──► handlers due at t ──► their writes ──► commit at the end of t
                    (sampled inputs,                           │
                     timeline changes,                         ▼
                     accesses)                         red views recomputed
```

The picture shows one instant: every handler due at `t` reads the other models' state committed before `t` (the
pre-state), the actions of one model run in a fixed order, and all writes of `t` commit together at its end;
memoized views that read a changed cell are recomputed after that commit.

## Semantics

### Instants
- Synchronous instants: all handlers due at instant `t` (scheduled timeline changes, sampled inputs, and bus
  accesses) read the other models' state committed before `t`; their changes are committed together at the end of
  `t`; every model reading another at the same instant sees the same values. No rounds: nothing is repeated until it
  settles.
- Within one model and one instant, the actions run in a fixed order: first the bus accesses, in the order of their
  master ports in the machine description (the interconnect input order), then the hardware actions in the order of
  their methods in the source. Each action reads the pre-state plus the writes of the earlier actions of its model.
  No merge function combines two writes of one cell, and nothing overrides the order: a latched flag that hardware
  sets while the bus clears it stays set, and a FIFO the bus pops while hardware pushes pops first. Two accesses with
  an action of different master ports reach one model in one instant only through different interconnect outputs
  (an alias, a model with several windows such as OCTOSPI's registers and memory window, middleware at several
  positions such as GTZC), because colliding actions on one output are arbitrated into later instants
  ([Accesses](#accesses)); the framework adds no occupancy per model, and what their order changes is a model
  decision where RM0456 is silent. Accesses without an action (storage, memory) may meet in one instant through one
  output too, in its arbitration order.
- Between models, within an instant, only pure derivations propagate: clocks and counters, wire resolution, value
  outputs read through polled inputs (a mux is a model with polled inputs and a value output, D6.4), and bus
  accesses. These are free of cycles, by cause (coding guidelines, "Errors"): a cycle the machine description makes
  by its static wiring is a `BuildError` of `Machine::build` or `Machine::build_with` wherever the build can see
  it; a cycle that guest-written configuration closes (a mux's selection cells) is a simulation event, a framework
  warning in `Machine::take_warnings`, and the derivation keeps the value it had before the closing write
  (how is an open question of [phase 3](phases.md#phase-3-model-and-ports), answered in its plan).
  Every other effect across models lands at least one instant later (notify, then sample). Loops between models are
  allowed: each pass advances time. Accesses do not nest: no model starts one, and transfers run in the background.

### Inputs and streams
- A sampled input delivers the net change per sampling instant: the first change schedules one sampling, and later
  changes before it schedule nothing. A sampled value equal to the last one causes no reaction.
- The value is captured at the first edge of the receiver's sampling clock after the change and delivered at the
  `k`-th edge, `k >= 1`: a pulse covering at least one receiver edge is caught, one between two edges is missed, as in
  hardware. Paths that are asynchronous in hardware are sampled on the root clock with `k = 1`. A stopped sampling
  clock delays the sampling.
- A stream loses no item for a watched receiver: the receiver processes every item since its last sampling, and the
  framework keeps items until every watched receiver has sampled them (bounded by the `k`-edge interval, since a
  receiver with a stopped clock does not watch). An unwatched or polled receiver sees only the count.
- An input joining the watch set (its `when` guard turns true) starts from its current value, as a free-running
  synchronizer: its last sampled value becomes the value at the join instant; an already asserted level
  is visible at the next sampling edge, without a reaction; an edge detector sees no edge from before the join.
- A receiver watches only while its sampling clock runs. While the clock is stopped, it keeps what the hardware keeps
  (a level, seen at restart) and loses what the hardware loses (pulses, and the items of a stream in between: it then
  sees only the count). Inputs sampled on the root clock stay watched.
- An unconnected input reads its type's default value, and `Machine::unconnected()` lists it. A pin in no net
  resolves its own drive, its pull or its output, like a one-party net (`DP3-lone-pin`); a lone pin with a polled
  input half and no tap resolves only at a read of its level, a tap, the start, and a model reset, and a floating one
  reads the level of its last resolution (`DP3-lazy-lone-pin`).

### Time
- The root clock `Clock::root()` counts in units of 1 ps in a `u64` (about 213 days) and never stops; an `Instant` is a
  count of it, and `now` is the current one. A duration that the manual gives in time is a `SimDuration`, and
  `Instant + SimDuration` and `Instant - SimDuration` are exact.
- Anchors are exact, and edges that coincide in hardware coincide in the simulator. A clock or counter is a timeline,
  a view of time: nothing is moved forward, and no counter is caught up.
- Clock derivation has no delay: a new anchor (a changed ratio, gate, or mux, a counter load, or a clock restart)
  takes effect at its commit, in every clock and counter below it. Models never hold anchors; the framework keeps
  them across a recomputation (`Continuous`). At a commit, the continuations apply first, then the explicit loads and
  restarts, so a load or restart wins over a continuation in the same instant.
- A clock count recorded in a cell is valid against an anchored clock only (a `#[continuous]` result or a clock input),
  whose count continues across every change of its form.
- A model's reset resets its framework-owned state with its cells (counters to 0, clock phases, inputs rejoined, its
  transfers dropped, arbiter state), except what is marked to survive the reset kind. From outside, a model is
  rebuilt from its description, never reset.
- A trigger on a timeline (`#[on(timeline)]`) runs at the exact instant of each change, with no synchronizer.

### Reads and background work
- Every read sees the state at `now`: memory written by a running transfer, the cells a transfer master's `progress`
  writes, counters, and flags. The framework brings background work up to date when someone looks: before a read of
  a cell `progress` has written, it calls `progress`, so the cell holds the value at `now`.
- Two orders hold within an instant. Memory follows one order per instant, the arbitration order between the masters
  (a later access sees an earlier one's write, as in hardware). Cells, including those `progress` writes, follow the
  pre-state: beats of instant `t` are committed at its end, so a read of BNDT at `t` does not include them. The
  difference is invisible to firmware, because in an instant the core's accesses come before every other master's,
  so they see neither the beats of that instant in memory nor in cells. "Up to date at `now`" means everything before
  `t` plus the memory accesses of `t` that come earlier in the arbitration order.

### Accesses
- An access completes after its latency. A `Latency` is a chain of (clock, edges): the access completes at the
  `n`-th edge of that clock after the instant it reaches the middleware or target, and the latencies along a route
  chain, each starting where the previous one ended. Latencies only add.
- An access answered `Reply::stall_until(timeline, value)` is held until that value is reached, then repeated (reading
  the committed state then), and completes after its latency counted from there; the master is held, and other
  masters and models run meanwhile. With no known next change, the access is repeated when the stalling view turns
  red. Every write of a stalling attempt commits; as an access it takes effect only at the repeat. A stalled access,
  an access that waits out a latency or at an occupied output, or a store that waits for the landing of an earlier
  posted store of its instruction, of an instruction that makes several accesses repeats the whole instruction, its
  earlier accesses included, as an interrupted load or store multiple does; an access from the first one that waited
  on is answered once, from its first run, and a posted store lands once.
- A store with an action of an instruction after its first access is posted, not held. Its answer is decided
  when it's posted: a refusal of its route or of the target's access check is a precise bus fault of the
  instruction then. The target's write method runs at the landing: the first edge of the output's clock after the
  access before it, or that access's completion if later. A posted store lands as the CPU's access at its instant,
  before the hardware actions due then. The core goes on, and its next instruction starts no earlier than the first
  CPU cycle after the last landing. A store whose write method can answer an error, a stall, or a latency isn't
  posted. The loads of one instruction reach their targets in its instant, in program order, each once. A store
  without an action (memory, a storage field) completes at the instruction's instant, even after a posted store of
  the instruction, and so does a store to the core's own registers, which reaches no interconnect output.
- A reset of the master drops its held, posted, and in-flight accesses and its running transfers: they never
  complete and never act (a FLASH_CR write stalled on a busy bank when IWDG or NRST resets the system, RM0456 r7
  §7.3.12, §11.3.2). How a target that is reset itself answers the accesses it holds is a decision in its spec.
- The target's read or write method runs when the access completes on it (reads sample, writes take effect there);
  the exact edge offset per bus is a model decision until `ops/hw-capture-queue.md` item 31 measures it.
- A master executes on its clock input: the core's cycles are edges of its clock; while the clock is gated (Sleep,
  Stop) the master executes nothing and resumes at the next edge after the anchor RCC and PWR set. Start-up delays
  are model behavior.
- A master has at most one access in flight per port, besides the posted stores of its last instruction (above),
  not per master: a core may have accesses on several of its
  ports in flight at once where its architecture does so (M33 exception entry: the vector fetch on C-AHB while
  stacking on S-AHB, TRM 100230 §2.7.1, PM0264 r8 §2.4.7.1 p.40); entry completes when both transfers ended.
- An access to a target whose bus clock is gated never reaches it: the RCC clock gate is memory access middleware and
  answers the access itself (what it answers, for example reads 0 and writes ignored, is a model
  decision in the RCC spec, with a cite where RM0456 states one), so every access completes.
- When two accesses act on the same target through the same interconnect output in the same instant (both pop
  ADC_DR, both write a FIFO), the arbitration policy of the interconnect decides who goes first; the other waits
  until the winner's access completes. An access with an action occupies its output until the next edge of the
  output's clock (`.clocked_by`, AHB and APB, even with 0 wait states) against the actions of other master ports
  and of later instants, so the loser lands in a later instant and sees the committed state. Other collisions
  (memory, and registers without an action) have no delay: they run in the same instant, in the arbitration order.
- An access is checked with the attributes it carries, not with the master's current state. An undecoded or
  unreached address gets the interconnect's error answer.
- The value the framework delivers to the DMA on a request line is a pair: the requester's request value and the
  number of acknowledges the requester had sampled when it produced that pair (`Requester<R>` runs through the
  framework); model code holds no count. The requester's sampling of an acknowledge changes the pair even where the
  request value stays the same, and the DMA's `Handshake<R>` samples that change like any change of a value: one more
  sampling on its clock per acknowledge. An access that waits for a DMA request (`Pace::Request`) starts only when
  the delivered pair has the request asserted and a count equal to the number of acknowledges appended on the line
  so far. So a request that stays asserted across beats (a USART with its FIFO, an ADC in circular mode) is served
  once per acknowledge it sampled, no request is served twice, and no timing assumption is needed. A requester whose
  clock is stopped isn't served again until it samples, as with the hardware handshake.
- A cache's bypass (`CacheRoute::bypass()`, which only `MemoryCacheMiddlewareMut` can return) answers a read with
  the target's content through the pure data transforms behind the cache (response steps of
  `MemoryAccessMiddleware`: OTFDEC, interleave) and skips everything else behind: acting middleware (HDP, MPCWM,
  MPCBB, the RAMCFG stall), latencies, and refusals, which apply to the refill. A refusal changed after a fill still
  hits, as on the chip, with a warning of the cache model. A bypassed write (a write hit of a write-back cache such
  as DCACHE1) stores into the target directly, so memory is always current, and skips the middleware behind the
  same way. The machine build checks every position of a cache middleware statically: every target behind it is a
  memory component or a derived memory page, and no data-transforming pure middleware sits behind a write-back
  cache position (a write can't pass a transform backwards), else a `BuildError`.

## Equivalences
Oracle tests check each of these from outside. The reference configuration runs every transfer per beat and calls
`progress` after every beat (the builder method `.per_beat()` of `Harness`, a `BuildOptions` setting); the test core
(`TestCore`) issues a test's accesses through the real interconnect.
- A transfer run in bulk gives the same result as per beat; the framework's DMA arbitration strategies give the same
  grants as per beat with the master's `arbitrate`.
- `progress` brought up to date in steps gives the same cells as at once: a model writes its continuous cells
  unconditionally (also for 0 beats), and changes its flags only at the points the framework calls it
  ([invariants](invariants.md#contracts-covered-by-oracle-tests)).
- Every engine configuration changes no result, and neither does the page size (L5 equivalence tests, run at both
  page sizes when the page size is measured).
- A snapshot does not change the further run: the framework brings everything up to date at its instant (calling
  `progress` of every running transfer, memory as raw bytes then), and doing so early gives the same result as later.
- A restore at any instant, also in the middle of an access, reproduces the run. The snapshot holds all state that is
  not derived: the models' cells; the framework-owned state (each sampled input's last sampled value and pending
  change instant, clock and counter anchors, arbiter state, and the recorded block executions); and all framework
  state in flight (transfers with their position and the words read but not yet written, held as data, but no
  buffer of read-only words, because a snapshot calls `progress` first; retained
  stream items; held accesses with their completion instant or the value they stall until; waiting collision
  losers). Everything derived (register values, read sets, entries, memoized results, scheduled changes, and tables)
  is rebuilt.

## Cost promises
- A read is cheap when it changes nothing: whatever wrote no cell is memoized until a cell it read changes or its
  expiry passes, decided by the tracking, not by a declaration. Storage reads at a constant address cost as much as
  memory accesses, and at a run-time address they make no model call; values known in advance (a flag until its next
  change, a counter as a formula of `now`) are served without a model call; only places whose access has an effect
  are calls (GTZC refusals that set TZIC, an RDR pop with data, and writes with an action: 77 % of write sites act).
- A write whose effect is only "store into cells", to cells without a watched reader, costs a kind test and a
  masked memory store, inline. Once a watched output reads the cell, the place is a call, decided by the tracking,
  not declared (most of the 1 959 pure storage words are configuration written while the block is disabled, without
  a watched reader).
- Nothing costs until it is used: an input whose `when` guard is false schedules nothing (an unread PWM pin, the
  request lines no REQSEL selects); a change from time alone is scheduled only for a watched receiver, and for a
  `Seek` timeline of `bool` or `Level` only the changes that pass the guard (another value type schedules every
  change and filters at its evaluation); places never accessed and tables of keys that never occur
  cost nothing; observers make only their watched places slow; work per bit only for a receiver that needs bits
  (EXTI on the RX pin).
- A switch between known selector values (an RTOS context switch between known MPU configurations, a security state
  change) invalidates nothing.
- A latency from configuration costs nothing at run time beyond its addition; a stalling target is slow only while it
  stalls.
- A cache costs one check per execution of a JIT block for the block's fetches and constant-address loads
  (`block_latency` of `MemoryCacheMiddlewareMut`: a green check and the latency, no model call; estimate for
  CoreMark from flash: +12 % to 18 %, to be measured by the spike of phase 6), and its request step per access for
  loads and stores with run-time addresses. Encrypted XIP through OTFDEC and ICACHE costs a memory access (a cache
  hit is `CacheRoute::bypass()` onto a derived page); memory-mapped OCTOSPI without a cache is a call per access.
- Bulk without events per beat: memory to memory, transfers to or from targets through their actions in the
  framework's tight loop (also actions triggered by sampling an input whose source is a timeline), linked lists over
  any number of passes, coupled streams, triggers from timelines, and data from partners whose output is a timeline.
  A transfer stays in bulk past acting middleware that implements `MemoryTransferMiddlewareMut` (called once per
  transfer range); other acting middleware is called per access, and pure middleware is memoized per place.
- A peripheral using its own RAM through its own transfers pays per-word accesses in the bulk loop, with no events.

## Limits
- Contention between masters is not modeled (bus-matrix arbitration of ordinary accesses: the CPU and a DMA on one
  target in the same cycles); only colliding actions on one target are arbitrated.
- Only in-order cores: a core waits for every access it needs before going on and does not reorder; accesses run in
  parallel only where its architecture specifies it, at most one in flight per port (Cortex-M33: TRM 100230 §1.4,
  §2.7.1). Out-of-order cores and out-of-order interconnects are not supported, and there is no coherence model.
- Cache contents are not modeled: a hit's data is the current content of the place behind the cache. Firmware that
  depends on stale data gets a warning of the cache model, not the stale data.
- A transfer description's form is the master's own; the framework knows no transfer fields, and a second,
  closed-form bulk answer for a target exists only where a benchmark justifies it, as a named exception
  ([invariants](invariants.md#candidate-exceptions)).
