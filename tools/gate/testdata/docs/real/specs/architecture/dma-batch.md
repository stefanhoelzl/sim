# DMA beat batching (A-dma-batch; signed off)

Status: signed off by the human 2026-10-29 with the recommended answers to the open questions (Q1-Q8). No product code. Item text (ops/state.json, A-dma-batch, human
2026-10-26: "yes, design only, decided after A-gpdma-arbiter and A-dma-direct-mem are measured"): one channel alone
and no interference -> N beats as a bulk copy with arithmetic exact times; CPU access to the target range catches the
DMA up first (page flagging as in code-write detection); observers. Both prerequisites are merged and measured:
A-gpdma-arbiter f25a1d4, A-direct-mem b6fdde1, A-own-grant-fast 94d229b/f12fcec.

Every open choice is a question in §10 with a recommendation; the rest follows from signed-off design.

Prior art: QEMU pl080 runs the whole transfer untimed inside the register write; Renode STM32DMA uses
`DmaEngine.IssueCopy` at once. This design keeps the exact times and catches up on observation.

## 1. Goal
- A deferred GPDMA run of N slots (machine-description.md §4a "Deferred writers") is made today slot by slot: per
  slot `run_slots` computes the slot time, `deferred_beat` asks the arbiter, `offer`, `deferrable`, then one bus
  access through the bus and `sync` (gpdma/transfer.rs:30-42, 60-73, 77-81, 113-130;
  gpdma/defer.rs:101-113; masks.rs:57-70).
- Goal: make such a run as one step, with the same result. The model state is computed in closed form and the
  memory side is one bulk copy. Every observable value at every instant stays what beat-by-beat execution gives.
  This is what GPDMA-064-instant-timing already allows: "an implementation that executes several beats at once shall be
  observably identical" (crates/sim-periph-stm32/spec/gpdma/spec.md:353-357). So no spec change is needed.
- Non-goals: no change to when slots are due, no change to what may be deferred (the horizon, defer.rs:127-162),
  no new laziness of flags or IRQs, and no batching of beats that have an outside effect (§4a Q5: acks, peripheral
  registers, flags with enabled interrupts).
- Key observation: the catch-up protocol the item asks for already exists. The writer is the Reconcile step of
  every memory stack (machine-description.md §4a, memory-access.md §2.5 step 4): an access of another master to
  covered bytes makes it catch up first, and the engine cache keeps those pages slow for the other masters
  (`Grants::pending`, grants.rs). Every handler of the model catches it up first (host.rs `catch_up_before`), and
  every run end does the same. Batching changes only how a catch-up makes its slots, not when one happens.

## 2. When batching is exact (conditions)
A batch is a run of consecutive slots `n0 .. n0+k` (k >= 2) that `run_slots` would make with `deferred_beat`
(transfer.rs:36). It is made in one step only if all of the following hold at its start. Otherwise the slots are
made one by one as today. The checks are per batch, not per beat.
Which step checks what: conditions 1-3 and 5 and the choice of k are checked by `run_ahead` in step 1 (model only).
Condition 5 (disjoint spans) matters for the bulk copy only: the step-1 item loop reads and writes item by item in
slot order and is exact also on overlap. Condition 4 is checked in step 2 as the refusal of `Bus::copy`
(`false`, nothing done): the step-1 loop needs no span test, because each item takes the normal bus path with its own
entry lookup. Condition 6 is a property of the machine, not a check. Condition 8 is checked in step 1.
**Length k** (fix from design review): `k = min(due - next + 1, effect_bound(x))`. `due - next + 1` is the number of
slots due, and `effect_bound(x)` is the number of slots before the first slot that may not be deferred; the horizon
function returns `next` itself when the slot at `next` is due as an event (defer.rs:132), and then k = 0 and nothing
is batched.
1. **Deferred path only.** The slots lie before the horizon: the first slot whose access may not be deferred
   (defer.rs:127-162), and at or before `due = clock.ticks_at(now)` (transfer.rs:31-32). So the batch never contains
   the completing write (TCF, always an event: defer.rs:7-9, 106-111), the HTF write with HTIE (defer.rs:118-125),
   a suspension (`masks.suspending != 0` stops the deferred path: transfer.rs:61-63), or an `ack`.
2. **One channel alone.** `masks.offering == 1 << x` and `masks.suspending == 0` (masks.rs:20-30), with
   `now > request_edge` so the cached set is the arbiter's input (masks.rs:73-81). Here `now` is the instant of the
   first batched slot (`offering(now)`, masks.rs:73-75), not `req.at` of the catch-up. Request lines and register
   writes change only in handlers, and every handler of the model catches it up first (host.rs:364-366). So for the
   whole batch the other enabled channels offer nothing: their offers change only through their own accesses or a
   handler (masks.rs:1-11; defer.rs:11-15).
3. **Software request.** Channel x has SWREQ = 1 (`!cfg.hardware()`). Writes of a hardware-request channel are
   never deferrable (defer.rs:107), and its reads run ahead by at most half a FIFO (defer.rs:174-177), which is not
   worth a batch.
4. **Plain memory on both sides, owned.** The source span and the destination span of the k slots lie in the
   writer's granted spans, and no tap covers them (the Watch, memory-access.md §5; checked here once per span instead
   of per beat). The destination is RAM. A grant already excludes flash destinations, pages with translated code at
   grant time, tapped bytes, bytes behind path elements and bytes another writer covers (host.rs `admits`). Code added later is handled in §7.
5. **Disjoint spans.** The source and destination spans of the batch do not overlap. Beat by beat, item i is read
   after item i-1 is written (GPDMA-051-slot-offers, GPDMA-052-software-request), so an overlapping copy could read bytes the batch itself wrote.
   Overlap falls back to per beat (§10 Q5).
6. **No bus-matrix interference.** v1 has no bus-matrix contention model: masters do not delay each other and
   memory ignores time and attributes (machine-description.md §4). The open question "Memory wait states" is
   machine-description.md §8. GPDMA is the only DMA-capable master today, and two
   writers never cover the same bytes (machine-description.md §4a). Another master's access to covered
   bytes is a catch-up point (§4). If a contention or wait-state model is added later, it must be added to this
   list.
7. **Arbiter not disturbed.** This follows from 2: with one offering channel, every grant goes to x, and the
   arbiter's state after k grants is known in closed form (§3.3). GPDMA-080-arbitration-grant..GPDMA-083-low-priority-queues hold unchanged.
8. **Switch on.** Batching is enabled (§10 Q3). Deferral itself must be on (`Machine::set_deferred_writers`,
   grants.rs), so without grants nothing is batched. In the L3 harness without
   `with_deferred_writers` (harness.rs:255-262) every slot stays an event.

## 3. Time arithmetic for N slots
### 3.1 Slot order of one channel (GPDMA-050-bus-slots..GPDMA-052-software-request)
- At most one access per slot (GPDMA-050-bus-slots). A ready write is offered before a read (GPDMA-051-slot-offers,
  transfer.rs:121-125). So a single SWREQ channel with q queued items first makes q writes, then alternates read
  and write. With H = half the FIFO and items of sw bytes, q <= 1 in this mode: a write empties the FIFO before the
  next read.
- With an empty FIFO after a valid enable at t_w: read k at `next(t_w) + 2k·c`, write k at `next(t_w) + (2k+1)·c`
  (GPDMA-052-software-request, spec.md:289-294). S3-dma: TC at `t_w(EN) + 2048 c` for 1024 words (GPDMA-122-s3-configurations, spec.md:580-588).
- The closed-form positions already exist and are property-tested: `Run::write_at`, `Run::first_read_at`
  (defer.rs:45-67, test defer.rs:241-260). The batch uses the same order.

### 3.2 State after k slots (channel x, q queued, r reads left, `Offers::Both`)
Let `m = min(k, q)` writes of queued items, then `j = k - m` alternating slots starting with a read:
- reads `R = min(ceil(j / 2), r)`, writes `W = m + min(floor(j / 2), R)`. The batch length k is chosen so that it
  ends before the horizon, so the k slots never run out of offers.
- `BNDT -= R·sw` (GPDMA-056-bndt-countdown); `SAR += R·sw` if SINC (GPDMA-053-address-increment); `DAR += W·dw` if DINC.
- FIFO: `q + R - W` items (0 or 1). If 1, it holds the last item read, right-aligned (GPDMA-030-sr-flags, fifo.rs). Its value
  is the source item at its read slot. That equals the value at the batch instant, because nothing wrote the source
  in between: other masters catch up first (condition 4), and the batch does not write it (condition 5).
- HTF without HTIE: set iff the written count crosses `ceil(BNDT0 / 2)` source bytes inside the batch (the
  `half_written` rule, transfer.rs:184-190, evaluated once on the counts). With HTIE the HTF write is never in a
  batch (condition 1).
- `next = n0 + k` if a slot is still needed, else `None` (transfer.rs:39-40); then `sync(x)` once (masks.rs:57-70).
- Times (corrected by design review, blocking): the slot instants are cycles of the GPDMA clock
  (`clock.time_of(n)`, transfer.rs:33). The step-1 item loop keeps the per-item instant `time_of(n0+i)` for every
  `bus.read`/`bus.write`, because the Bus contract carries it: `MasterAccess.now` (sim-periph/src/bus.rs:37-40),
  GPDMA-064-instant-timing "at the same instants" (spec.md:353-357), `MemBus` records `now` (harness.rs:20, 51), and
  gpdma/tests.rs:146-155 check it. Only `Bus::copy` (step 2) drops the per-item instants. It is offered only by buses
  whose memory ignores time (machine-description.md §4) and it defaults to `false`; with `false` the
  step-1 loop is used. The batch ends at the same `due` as the loop. The clock is constant inside a catch-up, because
  any change reaches the model only at a later instant than the slots already due. If A-lazy-reconcile step 2 (live
  `Input<Clock>`) changes this, the batch still matches the loop exactly, because it uses the loop's `due`.
- Bus error inside a batch: the loop stops at the first `Err`, applies the closed form to the items made so far, and
  takes the existing `transfer_error` path for the failing slot. In the machine this cannot happen, because grants
  cover plain memory only (host.rs `admits`); it matters for the harness bus.

### 3.3 Arbiter state after k grants to channel x alone (GPDMA-080-arbitration-grant..GPDMA-083-low-priority-queues; arbiter.rs:63-90)
- PRIO = 11: `high = Some(x)`. The other pointers do not move.
- PRIO = p < 11: x is in queues 0..=p (arbiter.rs:46-49), so the second stage cycles over the queues 0..=p and each
  visited queue's pointer becomes x. After the first p+1 grants the state is periodic with period p+1. So the state
  after k grants equals the state after `k' = k` (k <= p+1) or `k' = p+1 + (k-p-1) mod (p+1)` grants. The batch runs
  `Arbiter::grant` k' <= 6 times: the existing function, no second implementation. A property test checks it
  against k single grants.

### 3.4 Memory side
- Step 1 makes these accesses one by one with per-item instants (§3.2). The bulk form below is step 2 (`Bus::copy`).
- Beat by beat, the batch reads R items from SAR (stepping sw or 0) and writes W items to DAR (stepping dw or 0),
  each converted by `cfg.convert` (GPDMA-054-equal-width-copy, GPDMA-055-width-conversion). For sw = dw, SINC = DINC = 1 and PAM ignored, this is a byte copy
  of `W·sw` bytes. If the FIFO is left holding an item, that is one more source read.
- Exactness: all writes of the batch go to disjoint, owned RAM, and no access of another master lies between them.
  So the final bytes equal the per-beat bytes in any order. The JIT does not run during a catch-up. §7 covers code.

## 4. Catch-up protocol (which accesses force a catch-up)
Unchanged from §4a. Listed here because batching depends on it:
| access | mechanism today | cite |
|---|---|---|
| CPU load/store/fetch of covered bytes (source or destination) | the writer is the Reconcile step of the memory stack (`Grants::pending`): its entries are slow for every master but the writer, the access walks the stack and the Reconcile step catches the writer up to `req.at` | machine-description.md §4a; grants.rs, host.rs `reconcile` |
| instruction fetch of destination bytes | the writer goes exact (catches up, uncovers its ranges) | host.rs `reconcile`; machine-description.md §4a |
| any GPDMA register read or write (CxBR1, CxSAR, CxDAR, CxSR, MISR, ...) | it is a handler of the model, so `catch_up_before` runs first; a deferring slot takes the generic path, not the keyed view | host.rs `catch_up_before`; machine-description.md §4 |
| request line, reset or clock input of the GPDMA | a handler of the model: catch-up first | host.rs:364-366; gpdma.rs:148-165 |
| the slot timer at the horizon (TC, HTF with HTIE, ack, suspension) | timer handler: catch-up, then `run_slots(exact)` makes the effect slot as an event | gpdma.rs:175-192; transfer.rs:30-42 |
| debugger / probe reads (`Attrs.debug`) | generic path, catch-up | machine-description.md §4a |
| end of every run (`read_memory`, `model(&self)`, `write_memory`) | the machine catches all writers up to `now` | system.rs `catch_up_writers`; machine-description.md §4a |
| a tap attached on covered bytes | catch-up, then exact | machine-description.md §4a, §5 |

- IRQs and flags at transfer events: TC is always an event (defer.rs:7-9), and so is HTF with HTIE (defer.rs:115-125),
  so `irq(x)` (gpdma.rs:168-171) and MISR change at their instants as events. HTF without HTIE is only a flag. It is
  set inside the batch at the count where it is due (§3.2). It becomes visible only through a register read, which
  catches up first.
- New with batching: a catch-up of k slots costs O(1) model work plus O(bytes) copy instead of O(k) slots. So a
  firmware polling CxBR1 during a transfer also gets cheaper.

## 5. Determinism and snapshot/restore
- Batching holds no state of its own. It is a way to compute what the `run_slots` loop computes, inside the same
  call. After a batch, every field of `Gpdma` (registers, `channels[x].fifo`, `arbiter`, `masks`, `next`, `armed`,
  `deferral`; gpdma.rs:101-139) equals its value after the k single slots. Nothing new is serialized.
- The decision to batch depends only on simulated state: the model's masks and configuration, the grants, the taps
  (the Watch) and the page flags. The memory side has a fallback: a page that misses the store page test (CODE,
  READONLY, NEXT_*) is written through `GuestMem::write` (§7). So even a page flag whose
  timing could depend on the host (e.g. CODE set by background translation in hybrid mode) can change only the
  path, not the bytes or the model state.
- Snapshots (`Machine::snapshot`, core-machine.md §10): §4a holds: "Snapshots need no catch-up: memory plus the
  writer's pending state are consistent" (machine-description.md §4a; a run end catches every writer up). A
  deserialized `Deferral` counts as changed, so the restore decides its grants again (`Instance::relink`). The engine cache and the page flags are not saved: a restore starts with an
  empty cache and learns again (memory-access.md §3.3). Batching adds nothing to restore.
- Equivalence switch: batching on and off must give identical runs (§10 Q3), as `set_direct_mem` does
  (machine-description.md §4).

## 6. Taps (fall back to per-beat)
- A tap on covered bytes: the grant is refused (the Watch, `Grants`), so nothing is deferred and every
  beat is an event in tap order (machine-description.md §4a, §5). There is no batch.
- A tap attached while the writer runs on bytes it covers makes it go exact (`System::tap_attached`): its grants
  there go and the beats take the generic path, per beat; a new grant asks the Watch (memory-access.md §5).
- A tap filtered to a master refuses the grants of that master on its bytes.
- DWT watchpoints are not built; as taps they would refuse the grant on covered bytes, as above.
- Rule: batching is available exactly where a grant exists (no tap, plain memory), checked over the whole span
  instead of per beat.

## 7. Interaction with code-write detection
- Grants exclude destinations with translated code at grant time (host.rs `admits`; jit-memory.md §3).
- A page can get code after the grant: a fetch of uncovered bytes on a slow page is not a fetch "of covered
  bytes", so the writer does not go exact, and the block is translated and the page gets CODE.
  Beat by beat, such a write misses the store page test (`PAGE_CODE` is in the store mask, runtime/memory.rs; the
  test also checks `PAGE_MAPPED` and the `NEXT_*` bits) and goes through
  `GuestMem::write`, which invalidates the overlapping blocks (jit-memory.md §3).
- The batch keeps this exactly. The bulk write is made per JIT page (4 KiB): a page that passes the
  store page test (no CODE, READONLY, SLOW_STORE) is copied on the host bytes, and a page that misses is written
  with `GuestMem::write` for its part of the batch. That invalidates the same union of blocks that the single writes
  invalidate. No guest code runs between the writes of a catch-up, so the order of invalidations inside the batch is
  not observable.
- A fetch of destination bytes still makes the writer exact before the fetch (host.rs:673-674). The existing board
  test `code_from_a_dma_destination_runs_as_the_beats_wrote_it` (sim-board-stm32u585/tests/deferred_writers.rs:240)
  must stay green with batching on and off.
- "Page flagging as in code-write detection" (item text) is therefore the existing `SLOW_ACCESS` grant bit. No new
  page flag is needed.

## 8. Expected gain (from the profile)
Measured on main 1b65f98 with `./x profile machine/s3_dma machine/s3_timdma` (2026-10-28; the same buckets as
ops/archive/2026-10-29-direct-mem-s3_dma-profile.md):
- **machine/s3_dma: 52.52 M Ir/iter.** The workload (bench/firmware/scenarios/s3_dma.c; 48 MHz HCLK, plat.c:11-16;
  1 ms slice) makes about 23 blocks per iteration: 184 MMIO per iteration, and 8 MMIO per block (7 configuration
  writes, plat.c:39-45, plus the TCF clear, plat.h:33). That is 23 × 1024 words × 2 = **~47,100 beats per
  iteration** (23 × 2048 cycles = 47,104 of 48,000).
- Beat-proportional buckets: Gpdma 24.49 M (520 Ir/beat), arbiter 2.94 M (62), clock arithmetic 3.33 M (71),
  deferral 1.38 M (29), mmio access glue 2.37 M (50), guest memory 1.85 M (39). Together 36.4 M (~770 Ir/beat).
  "other" (10.4 M) also holds the own-grant host path, about 150-170 Ir per access (ops/state.json A-own-grant-fast;
  ops/archive/2026-10-29-own-grant-fast-design-review.md).
- After batching, each block has about 1-2 batches (the horizon catch-up, plus one at a run end) and one exact
  completing beat. Each batch costs an estimated 2-5 k Ir (checks, closed form, ≤ 6 arbiter grants, span grant check,
  a 4 KiB copy of ~0.5-1 k Ir). That is about 0.1-0.25 M per iteration.
- Estimate per step (to be re-measured by the implementer, interleaved A/B):
  - step 1 (closed-form model state, items still through `bus.read/write` one by one, each with its instant
    `time_of(n0+i)`, §3.2): removes the slot machinery of the periph bucket (28.8 M: Gpdma 24.49 + arbiter 2.94 +
    deferral 1.38), except the item loop that stays (conversion, FIFO, bus call: ~3 M, about 65 Ir/beat). The clock
    arithmetic (3.33 M, one `time_of` per item), the own-grant path, access glue and guest memory stay. So
    52.5 M - 28.8 M + 3 M -> **~26.8 M Ir/iter (about -49 %)**. (The first draft said ~23 M / -55 %, which dropped the
    per-item instants and the clock bucket; design review 2026-10-29.)
  - step 2 (bulk copy through one `Bus::copy`): also removes the per-item clock arithmetic, the item loop and the
    per-access host path (3.3 + 3 + ~10-12 M; access glue 2.37, guest memory 1.85, own-grant path ~7-8). So
    **~9-12 M Ir/iter (about -77..-83 % against today)**. The rest is the CPU, WFI wake-ups, 23 IRQs and 184 MMIO.
- **machine/s3_timdma (2.03 M Ir/iter): no gain expected.** Each TIM2 update requests one transfer: one memory read
  and one write to GPIO BSRR with `ack` (s3_timdma.c; plat.c:55-63; GPDMA-122-s3-configurations). The write is a hardware-request write
  into a register window, never deferrable (defer.rs:107; grants cover memory only). So no batch
  of k >= 2 exists. Its cost is in agenda/output/mmio (23 %, 21 %, 19 %), the A-lazy-reconcile items. The row stays
  a no-regression guard (§10 Q6).
- Pay for what you use: the batch test is a few mask tests per `run_slots` entry on the deferred path only. S1/S2
  have no GPDMA activity and must stay flat (perf gate).

## 9. Migration (steps of at most ~800 lines, main green after each)
Common to all steps: `deferred_writers.rs` board tests (firmware_runs_the_same_with_and_without_deferred_writers,
dma_firmware_runs_the_same_in_fine_slices, the_core_sees_deferred_beats_at_their_instants,
code_from_a_dma_destination_runs_as_the_beats_wrote_it; lines 168-255), `tim_dma.rs` (GPDMA-122-s3-configurations) and the GPDMA L3
tests stay green unchanged. The perf gate checks S1/S2 flat.
1. **Switch and closed-form fast-forward in the model** (sim-periph-stm32 gpdma, sim-periph harness, sim-machine
   switch; ~500-700 lines with tests). `Gpdma::run_ahead(x, k)` is called from `run_slots` on the deferred path when
   conditions 1-3 and 5 hold. It computes the counts (§3.2), the arbiter (§3.3), HTF and `next`, and makes the items
   with the existing `bus.read`/`bus.write` in a tight loop, each at its instant `time_of(n0+i)` (no
   `offer`/`grant`/`sync` per slot). The switch is §10 Q3. The loop stops at the first bus `Err` (§3.2).
   Expected: ~-49 % on `machine/s3_dma` (§8).
   Tests:
   - a proptest in gpdma/tests.rs (harness `with_deferred_writers`): random single-channel SWREQ configurations
     (channels 0..15, sw/dw/PAM, SINC/DINC, BNDT 1..0xFFFF, PRIO, HTIE on/off, other channels enabled but waiting) and
     random catch-up points (register reads at random cycles, request edges on other channels). With batching on and
     off, every register read, every memory byte, `irq(x)`, the arbiter state and `next` must be identical.
   - a unit test of the arbiter period (§3.3) against k single grants;
   - a unit test of the count formulas against `Run` stepped (as defer.rs:197-238).
2. **Bulk bus operation** (sim-periph `Bus`, sim-machine host, harness `MemBus`; ~500-700 lines with tests). A
   default method on `Bus`, e.g. `fn copy(&mut self, src, dst, bytes, at) -> bool` (default `false`: make the beats
   one by one with per-item instants; §10 Q2). Only buses whose memory ignores time offer it (`MachineBusHost`;
   not `MemBus`, which records `now`). In `MachineBusHost`, it checks that the master's entries cover the source span and the destination span as plain memory (per-page entries of the master, memory-access.md §3.2), then
   per page does the store page test with a host copy, or `GuestMem::read`/`write` on a miss (§7). It refuses
   (`false`, nothing done) on overlap, a non-RAM destination, or anything the entries do not cover.
   Tests:
   - sim-machine direct_tests: covered vs not covered, a tap, a destination page with CODE after the
     grant (invalidation as single writes), a flash source, page-crossing spans, the end of RAM;
   - an engine proptest: copy vs per-item stores through the page tables and `write` over alignment, length, page bits;
   - machine deferred.rs: the batch with copy on/off gives identical memory and blocks.
3. **GPDMA uses the bulk copy and docs** (~200-400 lines). `run_ahead` calls `bus.copy` for sw = dw with
   SINC = DINC = 1 and falls back to the step-1 item loop otherwise (§10 Q7). Docs: amend machine-description.md
   §4a with the batch rule (a writer's catch-up may make a run of own beats as one bulk copy under the master's entries for the
   span), the gpdma.rs module doc and this file's status. Measure `machine/s3_dma` with an interleaved A/B (expected
   §8).
   Tests:
   - the board tests above with batch on/off and deferral on/off (4 combinations, identical);
   - GPDMA-122-s3-configurations timing unchanged;
   - S3-dma data check `data=ok`.

## 10. Open questions (each with a recommendation)
- **Q1. Batch inside the catch-up, or a lazy closed-form register view?** (a) Batch only when a catch-up runs
  (§4): no new state, snapshots unchanged, register reads still cause a catch-up (now O(1)). (b) Compute
  BNDT/SAR/DAR/FIFOL on read as functions of time, without a catch-up: new state ("transfer epoch"), more code in
  every register read, and memory must still be materialized for other masters. **Recommendation: (a).** It gets
  the whole gain on S3-dma (one catch-up per block) and keeps §4a and §5 untouched.
- **Q2. A new `Bus` method (bulk copy) in the framework?** It changes the sim-periph `Bus` trait (bus.rs:15-27),
  which every master implements. **Recommendation: yes, as a default method returning `false`** (no other
  implementation changes). Decide after step 1 is measured: if step 1 alone gives enough, step 2 can wait.
- **Q3. Switch.** **Recommendation: `CatchUpRequest.batch`**, a field set by the machine or the harness on each
  catch-up request (not model state, so snapshots and the model stay unchanged). The machine sets it from
  `Machine::set_dma_batch(bool)` (default on), the harness from an option `with_batched_beats()`, like
  `set_direct_mem` and `set_deferred_writers` (grants.rs). Equivalence tests run on and off. No
  `cfg(test)` paths in src/.
- **Q4. Scope: one channel only?** Several channels interleave in closed form too (GPDMA-083-low-priority-queues gives periodic
  patterns, e.g. 1:3, 1:5, 2:5:11), but the arithmetic and the tests grow a lot, and no gate workload needs it.
  **Recommendation: one channel only (the item's scope)**; several channels only when a workload shows it.
- **Q5. Overlapping source and destination.** **Recommendation: fall back to per beat** (condition 5). It is rare
  (memmove-like DMA) and exact per beat today.
- **Q6. s3_timdma.** Batching cannot help it (§8). **Recommendation: accept it as a no-regression row for this
  item.** Its cost belongs to A-lazy-reconcile (agenda/output).
- **Q7. What the bulk copy covers.** (a) Only sw = dw with SINC = DINC = 1 (a plain byte copy), with the rest made
  by the step-1 item loop; or (b) every PAM[1] = 0 conversion and fixed addresses inside the bus call, with a
  conversion callback. **Recommendation: (a).** It keeps the `Bus` method simple; the other modes still get the
  step-1 gain.
- **Q8. A future bus-matrix contention or memory wait-state model** (machine-description.md §8) would
  break condition 6. **Recommendation: record it as a constraint in §8 of machine-description.md** when step 3
  amends §4a, so that such a model must define its interaction with deferred writers.
