# Spike: the framework core

Branch `study/rebuild-core` (worktree `wt-rebuild-core`), from `study/rebuild-dma` 9c8b48276, last commit 57b482a9e.
Crate `crates/spike-core` (about 4 500 lines), `sim-engine` +130 lines (inline storage store, frame time words, budget
spill and reload around handler entries), image `spikes/core/fw/core.c` (37 phases, each with a self-check), scripts in
`spikes/core/` (`phases.sh`, `oracle.sh`, `measure.sh`, `prof.sh`, `micro.sh`, `microprof.sh`). Native backend,
budget in `r15`, regions on, gate profile. Ir = callgrind instructions of the whole process, difference of two
iteration counts per unit. Results in `spikes/core-results/` (final: `oracle-final.txt`, `m-final.tsv`, `m-irq.tsv`,
`guard-head.txt`, `guard-base.txt`; earlier steps `measure-1..6.tsv`, `prof-*.txt`). Study code; nothing merges.

## Summary
1. Built mechanisms 1 to 10 except BenchClock and reset: the operation record, timelines with phases inside an instant,
   triggers, caps, advance, delivery and streams, the agenda, transfers, inline storage stores, and `CycleBudget`.
   Ten bench models, the DMA among them.
2. Correct: 18 configurations give one hash on the whole image, all 37 self-checks pass in each. They include the
   eager reference (also at 1-cycle slices), served off, the interpreter, compile-first, no S-6, and snapshots mid-transfer.
3. The checks have teeth: a phase-swap mutation fails COUNTFLAG, TIM-053 and TIM-029, and the last-write-mask cap
   fails the cap case. Without the budget reload, time breaks. The oracles found 12 real bugs, each a design rule.
4. Met: A 38, B 44, C hit 18.5, E' inline about 5 Ir over a RAM store, E unconnected 152 (150), hub 1 field 170,
   width flat (1 517 at 2 and 16 channels), D catch-up flat. Steady-state allocations are zero on every framework
   path.
5. Interrupts met the 7 k fail number: T 4.4 k, C 5.3 k, T3 4.1 k, G 4.6 k, J 4.4 k, with 3 run ends per interrupt
   (WFI, exception return, CPSIE). The irq spike's in-run stops would remove two of the three; they are not built.
6. Missed by the mechanism itself, after step 1's cost pass: D pop 467 (150), E 16 pins 542 (about 125 per changed
   pin), view re-run 74 (60), end of an operation 10 (7), `advance` 7 (5), hub 16 fields 565 (500).
7. Transfers: no run end per counter-paced beat (0.03 run ends per beat), and a TC interrupt costs one run end per
   block, from the block-end prediction. H periph 5.9 k per beat, of which 2.3 k is the guest's polling; the 250 target
   needs the work of the DMA feature.
8. The DMA rows' large numbers (F 207 k per transfer, TC 427 k per block) are the JIT's tiers recompiling every
   iteration: F drops to 24 k with compile-first and no S-6. Page flips are not the cause (tested). This is H mem's
   unexplained compile; which units recompile is not pinned down.
9. CoreMark guard: 200 304 against 200 292 Ir per iteration on 9c8b48276 (+0.006 %, the guard's limit is +1 %).
10. Design changes are listed by draft under "What the design must change"; not built: BenchClock and the
    baked-configuration restore, reset, the in-run stops, a bulk path for RAM to RAM (H mem 1.6 M per block), H ring, L.

## What was built, and the decisions the drafts left open
- **The record**:
  - A thread-local of `Cell`s; ids are per-model constants. A field read is one OR (1.75 Ir); an array element's id is
    its base plus the index (9 Ir).
  - Parts (channels) are struct-of-arrays.
  - Storage registers (`StoreReg`) keep the packed guest word with one id per register field. Access goes through
    typed `get`/`set` and a generated store, which records the changed fields from byte tables (four loads, one OR).
  - `In<T>` derefs to the delivered `Timeline<T>`; `Timed` is a member only.
- **Operations never nest**: a switch that panics on nesting never fired in any run. The framework advances a model
  before an operation and notifies after it, so the record has no stack. `begin` borrows the machine's one
  `OpToken`, so nesting is unrepresentable. An operation is: store the `Ord`, take the masks, AND with the
  dependents mask.
- **Phases** (build-on-paper 4, R40 item 2):
  - `Ord = instant << 2 | phase`: 0 writes, 1 what is due, 2 reads and read effects. A mark is an `Ord`.
  - Every counter write keeps the event of its own instant.
  - A transfer beat is a write at phase 0, after the CPU's write of the same instant (master-port order). A CPU
    read at the beat's instant sees it (the same-instant case passes).
  - A master's trigger at the same instant runs after its beat (phase 1 after 0).
- **`Timeline<T>`**:
  - One `Copy` enum of 56 bytes: `Val {v, end, next}`, `Lin`, and `Per` (the periodic form, delivered to
    `BenchEdge`). It is reduced at the operation's instant, so a 20-field composition is one `Val`.
  - `map`/`zip` take the value only (R40 item 6). `and_then` short-circuits, so a view reads only what decides its
    value: a line with its enable off doesn't depend on the FIFO.
  - A cap makes the value past it unknown (bug 9).
- **Triggers**:
  - A crossing is `{now, at}`; firing disarms it, and the view run after the handler re-arms it once it shows "down".
  - Indexed elements share one table.
  - The cascade bound (2 × triggers + 16 items per instant) is asserted.
- **Caps** (R40 item 11):
  - May-write sets are static, so a result's cap is one OR per read field, then a min over the pending triggers that
    may write it.
  - Inputs cap at their delivered end; input streams at the producer's next send (bug 1).
  - A target cap at its master's next beat.
  - A master's words cap at its earliest predicted block end, else its next beat.
- **Advance**: a per-model tournament tree over trigger elements, input ends, stream heads and the master's next beat.
  With nothing due, it is two compares. A pull advances the producer and re-runs its output, forced.
- **Delivery into a lagging consumer**: the consumer is advanced to just before the delivery. The input then holds
  the new value from the delivery's instant on, with the old segment's edges folded in by phase.
- **Streams**: an 8-item queue at the consumer; a full queue advances the consumer to its head first. Consumers pull
  their stream producers. Items in flight are model state.
- **Storage words** (finding 3):
  - Generated code reads the model's word through the checked shape, with a read cap.
  - It stores inline while a store expiry holds. The expiry is 0 when the word has dependents or a transfer is aimed
    at it; otherwise it is the earliest pending trigger that may read or write a storage field.
  - The generic path calls. A read registers nothing.
- **The agenda** (mechanism 7):
  - A tournament tree keyed by interrupt line. A line's key is its delivered rise, else the end of its delivery, while
    the line is enabled (every line in the eager reference).
  - A delivery moves the key; the helpers (CPSIE, MSR) end the run, and the run loop processes the due keys.
  - Host attachments need no key (pins are delivered when they change). No bench unit bakes configuration, so no
    baked-unit caps exist.
- **`CycleBudget`** (mechanism 10):
  - `lower_deadline` from a slow path writes the frame's deadline and budget words together, so `now` stays.
  - Native code spills the pinned budget before a handler entry and reloads it after (2 instructions per call site).
  - A budget that goes negative ends the run after the instruction.
  - The engine counts budget spent, so the board subtracts the lowering (bug 7).
- **Transfers** (mechanism 8):
  - The master declares each channel's transfer (a view) and a block-end handler that gets the next descriptor's words.
  - The runner runs beats at 4-cycle slots in round robin, inside the master's advance (key `KX`), and writes the
    channel's `Progress` (beats, predicted last beat).
  - Counter requests are edges; the acknowledge is the runner's count mark, moved to the requests at the channel's
    start (bug 12). FIFO requests are levels: a beat runs while the level is up, and its pop is the handshake.
  - Prediction: one channel on the bus with free or periodic pacing gives the last beat in closed form.
  - Target advancing: an aimed model's accesses advance the master first.
  - Page flags: the SRAM pages of active transfers, a 64-bit set, are applied between runs; a change ends the run.
  - The runner's state (free slot, round robin, acknowledges, starts) lives in the master, so it is in the snapshot.
- **The core**: the mmio spike's board core (exception entry and return between runs), with lines as delivered
  inputs and plain priority state. A consumed rise is marked in the line store (bug 6). Exception stacking uses the
  direct store (−700 Ir per interrupt).

## Correctness
- **Oracle** (`oracle-final.txt`):
  - What the hash covers: core registers, time, the NVIC, all of SRAM, every register of every model peeked at the
    end, the pins with their instants, and the phases with their checks.
  - One hash in all 18 configurations, including 5 snapshots (2 in the middle of a transfer).
- **Spec self-checks**: each timing case computes its expected value from the spec rule and the instants the image
  measures (instruction-pair distances calibrated with `UP`; a counter restart that moves the access across the
  event cycle by cycle).

  | Phase | Rule or case |
  |---|---|
  | 12 | SysTick COUNTFLAG read at the wrap instant: 1, then 0 |
  | 13, 14 | TIM-053 (a W1C at the wrap keeps it), TIM-029 (a VALUE write at the wrap keeps it) |
  | 15 | re-pend at exception return: exactly K+1 entries |
  | 16, 17 | CPSIE and MSR BASEPRI at 40 offsets around a pending line |
  | 18 | a lagging consumer: the pulse train into an untouched `BenchEdge`, switched off; COUNT exact |
  | 19 | two stream items at one instant; a consumer polled before the producer's pending send |
  | 20 | an inline store while a trigger that reads the field is pending before it |
  | 21 | cap soundness: a handler whose writes depend on its data |
  | 32 | the linked list's last block clears EN while the CPU polls EN |
  | 34 | a CPU read and a DMA write at one instant (hits at the beat's instant) |
  | 7, 33, 35 | D catch-up, TC interrupts with a counter-paced channel, a FIFO-paced channel with IE |

- **Form oracles** (`tests.rs`, brute force cycle by cycle): `Counter` with random operations at random phases (exact
  `next_rise_after`), `Fifo`, `EdgeCount` over re-delivered waves, `Flag`, `Delayed`, `map` over a linear count, and
  `masks-complete` on random sets.
- **Bugs the oracles found** (all fixed; each is a rule for the design):
  1. a stream consumer's served words must end at the producer's next send;
  2. a counter stop at a wrap instant must keep that wrap, like a restart (per-cycle oracle);
  3. storage words must not be served from the value plane on the generic path;
  4. value and expiry addresses can be far apart in the engine;
  5. a word a transfer is aimed at needs its storage caps derived again when the transfer starts;
  6. a rise the run loop has pended must not pend again when the line is pulled (re-pend check);
  7. the slow path's instant is budget spent, so a lowered deadline must be subtracted;
  8. the runner's state must change only by beats and starts, never by how often it is refreshed (served against
     direct);
  9. a cap must forget the value after it (a capped request claimed a rise);
  10. a delivered request holds only from its delivery on;
  11. an aimed target must cap at the master's next beat, not its earliest key (a cap cycle froze the FIFO);
  12. requests from before a channel's start are not that transfer's.

## Measurements (final, `m-final.tsv`, `m-irq.tsv`; micro rows from `micro.sh`)
| Row | Interim | Final | Target / fail | Verdict |
|---|---:|---:|---|---|
| A const, A ptr (per access) | 38.8, 39.8 | 38.3, 39.3 | as mmio | met |
| B const, B SysTick (per read) | 44.3, 44.7 | 44.5, 43.7 | 25 the access (19 inside) | met |
| C eight reads, per read | 18.5 | 18.5 | as A | met |
| C round with the first read after the W1C | 2 370 | 783 (196 per access) | 290 | met |
| D pop, items ready | 928 | 467 | 150 | missed: the effect, the view and the pop each take the FIFO's arrivals in (3 x), with a division when several items arrived |
| D catch-up after 10, 100, 1 000 items | flat | flat | flat | met |
| E unconnected / 16 pins | 274 / 827 | 152 / 542 | 150 | met / missed: about 125 per changed pin (a view and a delivery) |
| E' inline store / with read-back | 20.7 vs RAM 15.7 / 48 | the same | about 10 | met |
| hub, 1 / 16 fields changed (with an ISR read) | 461 / 968 | 170 / 565 | fail 500 | met / at the fail number |
| hub, notify anyway | 1 189 | 1 011 | no growth | the store-diff halves it |
| width, 2 vs 16 channels | 2 006 / 2 006 | 1 517 / 1 517 | flat | met |
| view re-run, unchanged read set | 328 | 74 | 60 | missed by 14 (straight-line generic path) |
| end of an operation (2 mask words) | 38 | 10 | 7 | missed by 3 (1 is a spike counter) |
| `advance`, nothing due | 18 | 7 | 5 | missed by 2 (1 is a counter) |
| tree, a key moved | 173 (heap) | 77 for 128 leaves | 60 for 64 keys | about 10 per level: 6 levels meet it |
| field read, constant id / run-time index | 1.75 / 9 | the same | 2 / 4 | met / missed |
| interrupt T, C, T3, G, J | not built | 4 372, 5 271, 4 143, 4 551, 4 431 | fail 7 k | met (3 run ends each) |
| H periph, per beat (counter-paced to SETCLR, CPU polls DONE) | | 5 933 (0.03 run ends) | reported against 250 | the runner about 1.7 k, the guest's poll 2.3 k, pins 0.7 k |
| F, 16 bytes to `FIFO.TX` | | 206 k (24 k with compile-first, no S-6) | | the JIT's tiers recompile per transfer |
| F list, per block (cap case) | | 91 k | | as F |
| TC interrupt, timer-paced, per 16-beat block | | 427 k, 5 run ends | | one run end per block, not per beat; compile as F |
| FIFO-paced channel with IE, per beat | | 31 k, 0.75 run ends | | no prediction for a level request: a run end per beat |
| H mem, per 1 024-word block | | 1.6 M | near `memcpy` | missed: no bulk path, 1.5 k per beat in the runner |
| CoreMark (guard) | | 200 304 vs 200 292 | +1 % | met (+0.006 %) |
| allocations in steady state | | 0 on every framework path | > 0 fails | met; the JIT's compiles allocate (below) |

Step 1's cost pass (what bought the drop from the interim): no record stack (operations never nest); short-circuit
combinators; value-form fast paths that need no instant; precomputed plane slots (a serve is three stores, an expire
one); fixed-size, unchecked tables; byte-table register stores; a tournament tree with a cached minimum; the FIFO's
take-in without a division when at most one item arrived. Transfers and the agenda then cost D +90, E +10 and the hub
+45 (the request outputs and the aimed-target checks), not attributed further.

**Compiles per iteration** (finding 9's small task):
- In the transfer phases the JIT compiles in every iteration: F compile jobs go 6 → 13 over 4 iterations, and
  allocations follow.
- Per F transfer: 206 k with both tiers, 74 k with S-6 off, 103 k with compile-first, 24 k with both off.
- Page flips are not the cause: keeping pages slow (`--sticky`) leaves the compile jobs unchanged.
- So the dma spike's 117 k per H mem iteration is this compile, done by the warm-up tier and by S-6. The run ends at
  page changes (2 per transfer) resume mid-block at changing PCs, which is the likely trigger. Which units recompile
  is not pinned down.

## What the design must change
- **dependencies.md**:
  - One OR per field holds for constant ids only; parts are struct-of-arrays.
  - Operations never nest: the record has no stack, and an operation token makes nesting unrepresentable.
  - Notification is deduplicated per operation, so its order is by dependent id.
  - A storage word's read registers nothing.
  - Caps: the twelve rules above.
- **advance.md**:
  - The three phases, and "every write keeps the event of its own instant".
  - Streams: the bounded queue, a full queue advances the consumer, served words capped at the producer's next
    send, consumers pull producers.
  - A pull is a forced output re-run.
  - The order of a beat and a trigger of one master at one instant (beat first).
  - A delivered value holds from its delivery on.
  - Stream loops need instant-ordered interleaving (not built).
- **model-api.md**:
  - The timeline representation (56-byte enum, periodic form) and `and_then` (views read only what decides them).
  - `StoreReg` with typed `get`/`set` and the byte-table store; `In::parts`; `Delayed`; `Progress`.
  - Transfers: requests as edges with acknowledge marks or as levels; the channel's start moves the mark;
    `block_end(c, link)` gets the descriptor's words; the runner's state lives in the master.
  - "An output that is a register field" is a candidate shape for pins: a delivery without a view per pin.
- **now.md**: `lower_deadline` writes deadline and budget together; native code spills and reloads the budget
  around handler entries; the slow path's instant subtracts the lowering; a negative budget ends the run.
- **pipeline.md P3**: the storage-word shapes (checked read from the model's word with its own read cap, inline store
  with a store expiry, generic path calls), and independent value and expiry addresses.
- **targets.md**:
  - Interrupt at 4.1 to 5.3 k with 3 run ends: the 5 k target is in reach with the in-run stops.
  - D, E with pins, and H periph stay above their targets; the remaining cost is per operation and per pin.
  - H mem needs a bulk path, and the transfer rows need the compile per iteration fixed in the engine's tiers.

## Not built or not measured
- BenchClock and a restore with a different baked configuration; machine and DMA reset; suspend.
- The irq spike's in-run stops (exception return and CPSIE inside the run); a compiled entry.
- A bulk path for RAM-to-RAM transfers; 16-channel arbitration (the runner loops over 2 channels); width conversion,
  the channel FIFO, 2D addressing.
- Code-write detection for DMA writes into translated code (the dma spike's rule 3; the bench has no code in SRAM).
- H ring, L, `BenchRam`, the `config` and `memory` workloads, K, start-up rows (out of scope or cut).
- The listing of each hot shape: costs come from callgrind differences, not counted instructions.
- Wall clock.

## Follow-up (commits 98d80af86 to dc9ea92fb on the same branch)
1. D pop 467 → 341. The FIFO takes its arrivals in once per operation, before model code, and keeps its next arrival
   as an instant (one compare). The rest is three short operations and the guest loop.
2. E with 16 pins 542 → 333 (0 pins 161, 1 pin 175). A pin is now a register field, delivered from the write mask
   with no view. The rest is about 85 per changed pin, 50 of it the host attachment's own work.
3. Hub write 565 → 170, the same at 1 and at 16 changed fields. Interest: an output whose core line is disabled runs
   no view. "Notify anyway" is 682.
4. There is no steady-state recompile: with 8 vs 24 iterations the compile jobs stay at 10. F is 21 k per transfer,
   F list 18 k per block, TC 53 k per block. The earlier 206 k measured S-6's learning, which flushes the whole code
   cache for each learned site; that is the likely cause of the dma spike's 117 k too.
5. H mem 1.62 M → 37.5 k per 1 024-word block. Bulk RAM-to-RAM beats give the per-beat hash exactly, with 2 138 beats
   reached in bulk.
6. All 22 configurations give one hash, with all self-checks; CoreMark is −0.04 % against 9c8b48276. T and C are
   +3 % (4 513 and 5 440 Ir, not attributed). The in-run stops (item 6) are not built.

| Row | Before | After | Target | What changed |
|---|---:|---:|---|---|
| D pop, items ready | 467 | 341 | 150 | take-in once per operation; next arrival kept as an instant; expired copies unregister |
| E, 0 / 1 / 16 pins connected | 152 / — / 542 | 161 / 175 / 333 | 150 | field outputs: no view per pin; a connected-outputs mask |
| E, 16 pins, a view per pin | 542 | 582 | | the baseline, `--pin-views` |
| hub, 1 / 16 changed fields | 170 / 565 | 170 / 170 | fail 500 | interest: the disabled line's view doesn't run |
| hub, 16, interest off | | 584 | | `--no-interest` |
| hub, notify anyway | 1 011 | 682 | | expired copies unregister on their second notification |
| C round with the first read after the W1C | 783 | 833 | first read 290 | about 208 per access |
| width, 2 / 16 channels | 1 517 | 1 552 / 1 552 | flat | flat |
| F per transfer, steady (8 vs 24) | 206 k (2 vs 6) | 21.2 k | | the earlier number measured S-6 learning |
| F list per block / TC per 16-beat block | 91 k / 427 k | 18.3 k / 52.8 k | | the same; TC: 5 run ends per block |
| H periph per beat, steady | 5.9 k | 4.1 k | 250 (DMA feature) | 0.03 run ends per beat |
| H mem per block | 1.62 M | 37.5 k | near memcpy plus 2 interrupts | bulk loop, 5 run ends per block |
| T / C interrupt | 4 372 / 5 271 | 4 513 / 5 440 | fail 7 k | +3 %, not attributed |
| CoreMark | 200 304 | 200 221 (base 200 292) | +1 % | the stop-suffix rule changes no legacy row |

What changed in each mechanism, and what the design must take from it:
- **Take-in once per operation** (model-api.md "Timelines", advance.md):
  - A timeline with internal arrivals is normalized at the start of each operation of its model; its masks are
    dropped, because the normalization changes no timeline.
  - Views and effects then see no pending arrivals.
  - Timeline types keep their next change as an instant, not as a count since an anchor: a check is one compare,
    and a take-in steps per item with one division only to skip dropped items.
- **Expired copies** (dependencies.md):
  - A served copy keeps its registration while served.
  - The first notification after it expired only marks it; the second unregisters it.
  - Unregistering at the first notification cost the width row +200; never unregistering costs D a notification on
    every pop.
- **Field outputs** (model-api.md "Ports"): an output may be declared as a register field. The framework delivers it
  from the write mask (the changed fields), with no view and no registration. A connected-outputs mask makes
  unconnected pins free.
- **Interest** (advance.md "What ends a run", dependencies.md "Sources"):
  - An output whose only consumer is a disabled core line runs no view and is registered on nothing.
  - Enabling the line pulls the output, and a pending-register read samples it.
  - The eager reference keeps interest on everywhere, as its definition.
  - The limit is in the design: a pulse that rises and falls while the line is disabled is not pended. The bench's
    lines are levels; a pulsed line needs the producer's "rose since" answer (mmio spike).
- **Recompiles** (pipeline.md P8, engine):
  - Steady state has none. Each S-6 learned site flushes the whole code cache (13 flushes in F's first two
    iterations), because flash code has no per-unit invalidation. The engine rule to take: invalidate only the
    learning site's unit, or learn a unit's sites in one batch before recompiling.
  - Built and kept: a requested stop's resume point is a stop suffix, like a budget stop's. It is never counted
    toward compilation (learning phase −2 compile jobs over 4 iterations; no change in steady state; no hash change).
  - Measured and not a cause: page flips (the engine makes a page sticky after its first invalidation) and the warm-up
    tier's re-promotion at powers of two (`SIM_REPROMOTE=0` changed nothing).
  - The measurement rule for the design: the transfer rows are taken past S-6's learning (8 vs 24 iterations).
- **Bulk transfers** (model-api.md "Transfers"): a lone free channel from SRAM to SRAM runs every beat due by the
  advance's target in one loop, with no operation per beat. A CPU access in between is impossible without advancing
  the master first (page flags, target advancing). The oracle is `--per-beat`; the reach counter is `bulk_beats`.
  Exception stacking into a transfer's page does not advance the master yet (the dma spike's case h, not built here).
- **Not built**: the irq spike's in-run stops (item 6); per-unit invalidation for S-6 in flash; bulk for paced or
  peripheral channels.

## Commits not kept
The commits this note names that neither main nor memory-access holds (9c8b48276, 57b482a9e, 98d80af86 and dc9ea92fb)
were prototypes, spikes, baselines, or states before a rebase; they weren't kept, and the numbers here stand.
