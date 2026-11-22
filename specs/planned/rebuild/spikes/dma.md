# Spike: DMA as transfers (H-C, H-D, H-E)

Branch `study/rebuild-dma` (worktree `wt-rebuild-dma`), from `study/rebuild-mmio` c6f09d535, last commit 9c8b48276.
Setup as the mmio spike: native backend, budget in `r15`, regions on, gate profile. Ir = callgrind instructions of
the whole process, as the difference of two iteration counts divided by the phase's units. Results and scripts are in
`spikes/dma-results/` (scratchpad) and `spikes/dma/` (branch). Study code; nothing merges.

## Summary
1. Every candidate is exact. 19 configurations × 10 phase selections give the reference hash (reference: per-beat steps,
   every SRAM page slow). So do debugger reads and writes mid-transfer, snapshots mid-transfer, and 1-cycle slices
   (24/24). The self-checks and the snapshot oracle found 4 design holes (see "Design holes").
2. H-C: no single mechanism wins. Page flags (a) cost no compute while no transfer runs, and they avoid run ends: H
   periph 2.0 k against 6.5 k per beat, H ring 3.7 k against 7.1 k per item, F list 45 k against 89 k per block. The
   agenda (b) wins where the CPU touches the transfer's pages and steps are rare: L 24 k against 32 k per frame. It also
   wins with a CIRC ring on the stack page: (a) 566 k against (b) 286 k per kernel iteration (bare kernel 71 k).
3. (a') (store-only flags on pages a transfer only reads) measures the same as (a) here: no pattern loads from a source
   page. The flags reuse the code-page byte test, so neither variant adds code bytes or hot-path instructions.
4. H-D: an unobserved beat to a peripheral costs 2.0 k Ir and no run end. About 1.3 k of that is the spike's runner
   bookkeeping. With a run end per beat (observed pins, or (b)) a beat costs 6.5 k. The 250 Ir target needs the target
   resolved once per block and an O(1) refresh; the spike doesn't show it.
5. H-E: with per-channel expiry, a `CTRL` write expires 1 served word, its own channel's. Model-wide expiry expires all
   3 served words per write, +450 to +810 Ir. The write itself costs 3.5 k, 5.8 k, and 9.5 k Ir at 2, 8, and 16
   channels, because the refresh and the dry run loop over the active channels on every write.
6. The design must add five rules: a step becomes visible at its instant + 1; the bus position covers every requester's
   catch-up; a write onto translated code is an observed step; a list load can change the page set; and a bounded dry
   run (closed forms) puts observed changes on the agenda.
7. H mem is not "near memcpy" in any mode: 213 k Ir per 4 KB block. About 117 k of it is a JIT compile per iteration
   that every mode shows (not attributed), plus 2 interrupts. The bulk copy itself is one `memcpy` (6 k Ir).
8. Not built: gating the target's clock, DMA and machine reset, suspend, width conversion, the GPDMA FIFO, 2D
   addressing, SRAM wait states (the slow path charges no latency), the adaptive (a)/(b) switch, and the legacy
   CoreMark guard (no engine code generation changed).

## What was built
| Part | Where | Lines |
|---|---|---:|
| `BenchDma` (16 channels, 96 words): the step view `step(c)` (`Beat`, `Status`, `Load`), `progress(c, Progress)`, round robin within two priority classes, `BenchRam` and its frame | `crates/spike-mmio/src/xfer.rs` | 450 |
| runner: `xfer_advance(to)` in instant order, bulk for a lone free RAM-to-RAM channel (stops at the half point, at a failing address, at the next ready channel), per-beat otherwise or with `--per-beat`, caps on the served words of touched models, dry run `predict`, page sets, sync | `xfer.rs` | 550 |
| hooks: every model access, slow RAM page access (`Env::read`/`write`), translation, exception stacking and return, debugger, snapshot first advance; raw host writes with deferred code invalidation | `board.rs` | 200 |
| engine: `HostRegion::host_ptr` (no code generation change) | `sim-engine/src/runtime/memory.rs` | 6 |
| per-field word lists for marks (instead of a scan of the model's words) | `mmio.rs` | 25 |
| `dma` image: 9 phases, edge cases a to i | `spikes/mmio/fw/dma.c` | 330 |

Switches: `--xfer page|store|agenda|every`, `--per-beat`, `--pages-all`, `--cap-model`, `--arg N`, `--snap-at T`,
`--debug T:ADDR[:VALUE]`, plus the mmio spike's switches. `every` is the baseline the coordinator asked for: every step
on the agenda.

## Mechanisms (H-C)
- (a) `page`: the engine's existing machine bits. A page a pending step writes gets `SlowAccess`; a page it only reads
  gets `SlowAccess` too. A CPU access there takes `Env::read`/`write`, which advances the transfers to the access's
  instant, then accesses RAM (code-write detection included). Other configurations are unchanged:
  - generated code keeps its one-byte entry test: 0 extra bytes;
  - a load baked at a constant address gets invalidated once, and the page stays on the checked path (the engine's
    "sticky" page);
  - the interpreter takes the same bits, so (a) works there as built (oracle: same hash).
- (a') `store`: as (a), but read-only pages get `SlowStore`. That is the same store-side test as code pages
  (`OWN_SLOW_STORE` holds `CODE`), so the store side costs nothing extra. No invalidation either.
- (b) `agenda`, redefined as the review asked: no page flags. While the core runs, the deadline drops to each step,
  because any RAM step can be observed by the CPU. While the core sleeps, steps run in bulk up to the next observed
  change. Exact, no O4 break.
- `every`: every step on the agenda, per beat (the legacy-like baseline).
- Rejected: host page protection (R4). Pages-all is kept only as the reference's page set.

### Ir per unit (total process; `xruns` = run ends the transfers caused per unit)
| Pattern (unit) | (a) page | (a') store | (b) agenda | every | (a) per-beat | slow RAM / unit (a) | xruns (b) |
|---|---:|---:|---:|---:|---:|---:|---:|
| H mem (4 KB block, `DONE`+`HALF` IRQ, WFI) | 213 k | 213 k | 258 k | 3 927 k | 698 k | 0 | 17.5 |
| H periph (beat to `SETCLR`, counter-paced) | 2 005 | 2 004 | 6 553 | 6 546 | 2 006 | 0 | 1 |
| H ring (FIFO item, CPU follows `COUNT`) | 3 688 | 3 688 | 7 123 | 7 115 | | 1 | 1 |
| F (16-byte transfer to `FIFO.TX`) | 23.0 k | 23.1 k | 29.2 k | 28.7 k | 22.5 k | 0 | 3.5 |
| F list (16-word block, CPU polls RAM status) | 44.9 k | 44.9 k | 89.4 k | 89.3 k | 44.9 k | 67 | 18 |
| L (frame every 3 000 cycles) | 31.6 k | 31.6 k | 24.0 k | 24.0 k | 31.6 k | 31 | 1 |

- The costs per event, from these rows:
  - a run end caused by a step costs about 4.5 k Ir in this run loop (H periph (b) minus (a));
  - a slow RAM access costs 300 to 350 Ir: F list 20.3 k for 67 accesses, the stack case 472 k for 1 368;
  - break-even: about 13 to 15 CPU accesses to a transfer's pages per step interval.
- Per transfer start and end (F, (a)): 2 run ends and 2 page flips per transfer. A `CTRL` write that changes the page
  set ends the run (`ANSWER_STOP` from the direct entry), and the next boundary clears the page. (b): 3.5 run ends
  per transfer (4 beats). The difference per 16-byte transfer is 6.2 k in favor of (a).
- H mem: the copy is one `memcpy` per bulk segment (6 k Ir per block). 4 run ends per block for `HALF` and `DONE`
  with `IE`, in every mode. Every mode also compiles about 117 k Ir of code per iteration (`compile_fn`, the same with
  regions off), which the spike doesn't explain; without it (a) is about 96 k per block, mostly the 2 interrupts
  (mmio spike: 10 to 13 k each) and the run loop.

### Compute guard (phase 7, a CRC and matrix kernel; CIRC transfer paced by `BenchFifo` every 400 cycles)
| Ring placement | (a) | (a') | (b) | slow RAM per iteration (a) |
|---|---:|---:|---:|---:|
| no transfer | 71.1 k | 71.1 k | 71.1 k | 0 |
| own page | 93.9 k | 93.9 k | 294 k | 0 |
| page shared with data the kernel stores (64 stores per iteration) | 127 k | 127 k | 296 k | 64 |
| the stack's page | 566 k | 566 k | 286 k | 1 368 |

- With no transfer, every mechanism leaves compute unchanged, because no generated code changed. The legacy guard rows
  (s1_coremark and others) weren't rerun for that reason.
- On its own page, (a) costs only the beats themselves: 27.8 per iteration at about 820 Ir. (b) costs a run end per
  beat.
- The lesson "per-page flags taxed the stack" holds, measured: a long-lived CIRC transfer on the stack's page puts
  every stack access on the slow path, 7.9× the kernel. This is where (b) wins.

## H-D: beats to a peripheral
- No run end per beat in (a) or (a'): 0 run ends per beat, 2 005 Ir per beat in total. The CPU's own polling loop
  takes about 300 Ir per beat (the generated code).
- The framework's share is about 1.3 k Ir per beat:
  - `slot` 374 (arbitration over 16 channels with an iterator, the step's view, `word_at` through the `BTreeMap`);
  - `xfer_advance` 242 and `xfer_refresh` 158 (every advance recomputes the next due step and the caps);
  - the target's write handler 125 (`Port::write`), `progress` 94, `after`/`after_step` 141, `ready_from` 58;
  - marks 70: the per-field lists cut them from 623, the earlier scan over the 96 DMA words (the lesson "no loop over
    a model's width" again).
- A pin observed by a triggered consumer needs a run end per beat, measured as the `every` row: 6.5 k per beat.
- A pin a host attachment records needs none. The spike hashes the pins with their instants (`pin_hash`), and every
  configuration agrees.
- Same-instant handshake: the step's read of `FIFO.RX` pops the item in the step's own instant, so the request falls
  in that instant, and no synchronizer exists (H ring, F).
- Recursion is bounded. A step calls the target model's catch-up and handler; that model never re-enters the runner
  (`busy`), so the depth is 1, and the order is the slot order. The chain counter → DMA → `BenchPort`, with the CPU
  reading `OUT`, advances the DMA first; the DMA reads the counter's requests in closed form. A CPU read of
  `FIFO.STATUS` advances the DMA that pops the FIFO.

## H-E: arbitration and expiry
- Each channel exposes its own next possible step (`until[c]`, a lower bound from its pacing). A channel's served
  `SRC`/`DST`/`COUNT`/`STATUS` words end there, and the arbitration doesn't enter it.
- Phase 8: per iteration the CPU reads 3 channels' `COUNT` and writes channel 1's `CTRL`; the other channels are
  pending but idle.

  | Channels | per-channel: Ir / expiries / served hits per write | model-wide: Ir / expiries / hits |
  |---|---|---|
  | 2 | 3 460 / 1 / 0 (see note) | 3 912 / 3 / 0 |
  | 8 | 5 850 / 1 / 1 | 6 664 / 3 / 0 |
  | 16 | 9 525 / 1 / 1 | 10 339 / 3 / 0 |
- Note: at 2 channels, the reads of disabled channels never serve. The spike leaves their `until` at 0; refresh should
  set it to `NEVER`.
- The cost that grows with the channel count is the runner's per-write work, not expiry:
  - `xfer_refresh` loops over the active channels;
  - the dry run's `observable` check runs on every write (337, 907, and 1 667 Ir in `predict`);
  - GPDMA's 16 channels need an indexed set of pending channels and a per-channel refresh.
- Priority classes (`CTRL` bit 12, high first, round robin within a class) are built. Every phase runs with them, but
  no phase measures them separately.

## Edge cases (all in the hash, all configurations agree)
- The CPU writes the source word at every cycle offset around its beats, and reads the destination word while beats
  write it (edges a, b). At one instant, the core's access runs first and the step after it. That order is a choice;
  it goes to the bench-board spec as a question (on the chip, arbitration of the bus matrix decides).
- A channel disabled mid-block stops at the instant of the write (c). Both channels on overlapping destination pages
  give a round-robin interleave that is the same in bulk and per beat (d): bulk runs only for a lone ready channel.
- A destination that is code the CPU runs (e): the write is an observed step, so the CPU never runs old code past the
  beat's instant. The snapshot oracle found this (hole 3).
- A source error past the end of SRAM stops at exactly beat 64, with `COUNT` 64 left (f). A destination error past
  the window's end stops at beat 16, with `COUNT` 16 left (i): bulk stops at the failing beat.
- `HALF` then `DONE` with `IE` (g): bulk splits at the half point, and the interrupts come in order. The DONE ISR in H
  mem reprograms the channel, 4 run ends per block. With `IE` off and polling (H periph, F), the transfer ends no run.
- Exception stacking into a page a transfer reads (h, the stack page): stacking advances first.
- A debugger read and a debugger write of a source mid-transfer agree in every configuration (oracle-r4-debugger).
- Snapshot mid-transfer at 3 instants, restore against one run: the page set is derived, so a restore rebuilds it at
  the next boundary.
- Cycles are in the hash. Interpreter against native, 1-cycle slices against one run: same.

## Design holes found
1. **Visibility.** A step at instant s is visible from s + 1, because an access at s runs before the steps of its
   instant. A deadline at s made the run loop spin (found as a hang).
2. **The bus position must cover requester catch-ups.** A FIFO caught up to t by an event or an access let a step at
   an earlier, idle slot pop an item that arrived later (H ring self-check). Rule: an advance to t also moves the bus
   position to t, even when no step is due.
3. **Writes onto translated code are observed.** Otherwise the CPU runs stale code until the next flush, and the result
   depends on caching (snapshot oracle). Translation onto RAM while a transfer is pending invalidates the prediction.
4. **List loads change the page set.** The dry run reads the next descriptor and ends the run only if its pages aren't
   slow yet. F list then runs with 0 run ends after the first.
- Placing an observed change (`DONE`, `HALF` with `IE`) on the agenda needs a dry run of the schedule. It must be
  bounded:
  - closed forms for free pacing (built) and counter pacing (not built: the spike steps per request);
  - nothing when no channel is observable (built);
  - FIFO pacing can't be dry-run without the FIFO's arrival timeline, so a FIFO-paced channel with `IE` ends a run at
    every step (conservative).
- Unbounded, an infinite linked list or a CIRC ring cost a 4 096-step dry run per prediction.
- The spike's `BenchFifo` was eager (an event per arrival) even with `IE` off. Lazy, it dropped H ring from 9.9 k to
  3.7 k and the kernel guard from 356 k to 94 k.

## Recommendation for model-api.md "Transfers"
- Keep the shape: the step is a view of the master's cells, the framework runs it, and `progress` is called at the
  half point, the block's end, errors, and before any read of the master. Bulk against per beat is the oracle, with
  the reach counters (`bulk_beats`).
- H-C: (a) page flags by default, store-only on read pages (free, and code pages already use the same bit). The design
  needs a per-transfer switch to (b), the agenda per step, when the CPU's accesses to the transfer's pages exceed
  about 14 per step interval: a CIRC ring on the stack, or frames the CPU fills. Both are exact, so the switch changes
  only cost. This is the better candidate, stated but not built.
- The design must state the five rules of "Design holes" as framework rules, not as model duties.
- H-D: the target model advances the transfers aimed at it. The spike advanced on every model access, with one compare
  when nothing is due; per target is the same with one master. The 250 Ir target needs three changes: the step's
  target resolved once per block (a direct handler entry, no address lookup), O(1) arbitration, and no full refresh
  per step.
- H-E: per-channel next changes as built. The model-wide cap expires every channel's words at any write.

## GPDMA features the spike's step view can't express
- Width conversion and packing: a beat is the LCM of the two widths, so one beat has several reads per write. Legacy's
  `Slots` arrays cover it; the spike's 1-word `Beat` doesn't.
- The channel FIFO (8 or 32 B): reads run ahead of writes (`buffered()`).
- The linked-list port: one grant per `CxLLR` update bit; the spike loads one 4-word descriptor in one slot.
- 2D addressing (channels 12 to 15), trigger modes (`TRIGM`), `SUSP` at the next slot, `RESET` in a steady state, `USEF`
  validation at `EN`, and SAP/DAP ports with security attributes.

## Not built or not measured
- Clock gating of the target mid-transfer.
- DMA reset, machine reset, and suspend mid-block (abort, that is disable, is built).
- The adaptive (a)/(b) switch, and the counter-pacing closed form of the dry run.
- Latency: slow RAM accesses charge no wait states, and `SRAM_WS` isn't built (the mmio spike's gap).
- Wall clock: the host load was 25 to 38.
- The legacy guard rows: no engine code generation changed. Compile Ir per H mem iteration is not attributed.
- An observed pin by a triggered consumer: measured only as the `every` row.
