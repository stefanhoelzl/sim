# Lessons from the simulator so far, ahead of a ground-up redesign

These are facts with citations, not a design. Abbreviations used in the citations:
- `FA` = `FAILED_APPROACHES.md` (repo root, branch `re-write`);
- `RS/` = `specs/planned/reactive-state/`;
- `CG` = `specs/architecture/coding-guidelines.md`;
- `SP/` = the reactive-state session scratchpad
  `<reactive-state session scratchpad>/`.

Rows are callgrind instructions (Ir) per iteration of the gate's perf runners. P1 to P4 are the MMIO pattern
workloads (status poll, time base, ISR status, GPIO bit-bang). The s rows are the older system workloads.

## 1. Technical lessons (root cause, then the rule it teaches)

### Time and lazy evaluation
- A lazy pin lag stored the write instant and converted it later with the clock in force at read time. A clock
  that stopped or changed after the write gave the wrong lag (`FA:418-423`).
  Rule: a lazily converted value must keep the clock's time base from the instant it was created.
- A clock mux built its arms from helper forms on every evaluation. Switching back to HSI16 restarted HSI16's
  edge grid (262 500 ps instead of 250 000 ps) (`FA:492-499`; `study/reactive-state-time-spike:spike-time.md`
  finding 3).
  Rule: every oscillator or clock node keeps its own anchor while it is not selected; a mux only switches between
  anchored sources.
- Derived exception priorities were recomputed behind a `fresh` flag. Debugger writes, accessors, and JIT helpers
  skipped the flag (`FA:425-429`).
  Rule: a lazy recompute needs a guard on every path. Prefer to compute at decode or at the write, where nothing
  can go stale.
- The open of an instant only looked at `[at-1ps, at]`. After a JIT run overran its deadline, a due SysTick
  entry was re-keyed past `at` and never ran (`FA:514-521`).
  Rule: catch-up must process every change from its due instant up to now, not only the change at now.
- A lazy `advance(now)` that handled only one due timer made the result depend on timer order (`FA:194`).
  Rule: a lazy advance loops over everything due at or before now.
- A retired-instruction position of (run total, inside the run) could not tell two reads in one run apart. A flag
  set in a deferred `on_event` changed with slicing (`FA:384-390`).
  Rule: every observable position must depend on the instant, not on where runs are split. Count eagerly at the
  end of a run.
- A trigger memo that reads no cells is evaluated at every commit. If it reports a move each time, the settle loop
  re-commits exponentially (`FA:606-607`).
  Rule: "changed" must be decided by value, and an unconditional source needs a fixed point.
- Two users of one clock-line rule were moved separately: the machine line and the producer's own line. An A to
  B to A bounce gave two cycle grids for one clock (`FA:281-286`). Moving an effect to "the quiet point" opened a
  window in which an early exit dropped pending clocks (`FA:288-293`).
  Rule: one clock has one source of truth that every consumer reads. A deferred effect must survive every early
  exit of the loop.
- Run-splitting tests with coarse slices hid 26 us of drift over 300 us (`FA:74-76`). Rigs with an infinite
  deadline let a mutated `wake < deadline` survive 229 tests (`FA:272-274`).
  Rule: time is absolute (run ends are absolute instants). Split-run oracles compare the full state at fine slices
  and with finite deadlines.
- The time-core spike confirmed exact rational edge grids with no drift after 10^7 edges. It also found that the
  timeline contract must allow a reported change that changes nothing (`map`), and that an unchanged form must
  return the same memo, or every recompute makes a new anchor
  (`study/reactive-state-time-spike:spike-time.md` "What works", findings 2 and 6).
  Rule: `next_change` is a lower bound, not an exact change.

### Clocks
- A cache keyed by an epoch compare cost about 60 Ir per call, as much as the 128-bit `time_of` it replaced.
  Eager invalidation at the one place a clock line changes was cheap (`FA:228`).
  Rule: invalidate at the single writer, not by checking at every reader.
- A stale CPU-clock cache hung the machine instead of failing a test (`FA:234-237`).
  Rule: time caches must fail loudly; run mutation checks under timeouts.
- u128 divisions per clock conversion showed up on hot paths: 6 per slot, `__udivti3` 90 Ir
  (`SP/r8-reaction-cost.md` table; `SP/r5-report.md` "Residual", about 80 Ir per IRQ).
  Rule: convert time to cycles once per change of the clock, not per event.
- Bouncing a clock through "A, B, A" must not restart the consumers' grids (`FA:281-286`, see above), and the
  gate position (before or after a divider) changes the observed edge (110 000 against 115 000 ps)
  (`spike-time.md` finding 5).
  Rule: the clock tree's order of gate, divide, and mux is hardware structure and must be modeled as such.

### Tracking and memoization
- Phase 1, as first built, gave every model field and register field a cell with an id, read sets as lists,
  reader lists per cell, and a session with a write log around every operation. The pattern rows got 3 to 35
  times slower (P1 12.2 M to 432 M Ir, s2_const 29.7 M to 872 M). Tracking took 62 to 93 % of each run
  (`FA:458-463`; `SP/phase1-measures.md` table and "Tracking share").
  Rule: measure a tracking mechanism on the hot rows before you plan it.
- Bit masks instead of lists only brought the rows to +90 to +200 %. The limit was the shape of the access path
  (three operations per access, each taking its slot's dirty row), not the data structure (`FA:464-470`).
  Rule: the cost of the access path's structure dominates the data structure. Count the operations per access
  first.
- A watch filter at the take made every write run a take (P4: 34 k takes per iteration at about 120 Ir). A
  thread-local mirror of the watch, tested at the write, fixed it (`FA:471-477`).
  Rule: decide "does anyone care" at the write with one load, so that unwatched writes cost nothing.
- Reader-side static sets work. Writer-side declared sets fail, because writers are hubs (one USART CR1 write can
  change 20 of 34 cells) (`SP/plan.md:152-158`).
  Rule: track dynamically what readers read; do not ask writers to declare what they write.
- At the phase-1 checkpoint, no frame opened in steady state on any of five rows. Every memo had gone "direct",
  so memoization saved nothing and cost 29 to 33 Ir per recompute (`SP/part6-measures.md:125-129`).
  Rule: the hot reads (USART ISR, TIM SR/CNT) depend on time. Memoization without expiry does not pay for them.
- A read hook polled once per change of its register word paid a recording on every answer. That led to a
  credit system (credit 9, recording costs 3, way back at the 2^k-th use) (`RS/decisions.md:421-434`). The
  credit system was later removed when the hooks read only the fields they answer from (same entry, "Done in
  phase 4").
  Rule: heuristics that switch memoization on and off are a symptom of tracking at the wrong granularity.
- Field cells (one cell per register field) measured no change in memo recordings on any speed row and cost about
  4 % on p4 (`RS/decisions.md:522-524`, `:589-595`; `FA:580-582`, `:600-602`).
  Rule: precision of tracking must pay on a measured row, or it is only cost.
- Flat marks were enough. The cheapest cutoff skipped nothing in any row's steady state and cost 12 to 13 Ir per
  action (`SP/r6-flat-chains.md` "Answer").
  Rule: no dependency tree with cutoff inside a model.
- salsa 0.28.5 cost 10 to 25 times the Ir of the hand-written mechanism. It also holds locks on the hot path, keeps
  state outside the model, and has no expiry (`SP/salsa-eval.md:97-99`).
  Rule: no general incremental-computation library on the access path.
- A cached view over a plain register went stale, because plain registers change by direct JIT store without a
  notification (`FA:46-47`). A route walk that read a model cell without naming its table never flipped
  (`FA:501-505`).
  Rule: either every write path reaches the tracking, or the cached thing must not read that state. The first
  needs one choke point for writes.
- A flag that can be set by hand next to the data it summarizes (`RegDesc.plain`) drifted (`FA:415-416`).
  Rule: derive summaries; never write them a second time.

### Register image
- A per-block slot table into a span-ordered image (one load per access) cost P4 +20.2 % and S2 +12.9 %. Slots
  became constants of the block type (`FA:544-545`).
  Rule: on the hot path, addressing must be constant-folded at translation time.
- Built before the time layer, the image measured P1 +13.7 %, P4 +8.1 %, and P2 +4.8 %, with no row faster. The hot
  reads were time-reading hooks that stayed "direct" until expiry existed (`RS/decisions.md:19-22`).
  Rule: build the time model (value plus expiry) before any read cache.
- A fixed 20 KiB image per block cost S4 +22.9 % (`FA:551-552`). Rechecking store kinds by epoch after every
  operation looped over all models (`FA:553-555`). Page groups as `Vec<Vec<usize>>` cost P1 +19 % (`FA:556-558`).
  LLVM outlined the image test when the formula sat inside `image_load` (P1 +15 %) (`FA:561-562`).
  Rule: the image fast path is a few instructions. Every indirection or loop on it shows as 10 to 20 %.
- 1 KiB pages cost s3_dma +28.9 % (`RS/decisions.md:494-499`). 8 and 16 KiB pages cost s5_huffbench +15.9 %,
  because a stack frame sits in the last page before unmapped memory and pays the cold edge check (`SP/plan.md`
  "Phase 1b implementation", entries of 2026-11-12). Flagging a region's last page slow put every stack on the
  slow path (S1 +167 %) (`FA:181`).
  Rule: the page size is a measured constant (4 KiB). Region edges need guard pages, not per-access edge flags.
- A disabled ICACHE that answered "hit" cost s1_coremark +16.4 % (`RS/decisions.md:152`).
  Rule: what takes no part must cost nothing, even per block.

### JIT and dispatch
- A rare-path check inside the inlined dispatch changed register allocation: +7 instructions per dispatch
  (+4.6 %). Equivalent placements gave 115 to 132 instructions per dispatch (`FA:135`, `:138`).
  Rule: rare paths go in `#[cold] #[inline(never)]` functions. Measure `drive` per dispatch with callgrind.
- A budget passed as a tail-call argument cut the chain micro rows by about 15 % but made real firmware +10 %
  (`FA:257-261`). Flags as SSA across loop regions gave S1 +0.17 % and matmult +2.41 %, because every cold exit
  writes the flags back (`FA:437-443`).
  Rule: every cold exit taxes the hot path through its live values. Measure on real firmware, not micro rows.
- A value used in a cold block costs about 23 k Ir of compile time (S1: 8 % of the run). S1 is about 75 %
  translation (`FA:229`, `:295-300`).
  Rule: generated code volume and cold paths cost translation time. Spill nothing you can recompute.
- Calling the slow-path trampolines in the host convention cost 5 callee-saved saves per block (+20 % on matmult),
  even when never taken (`FA:316-319`).
  Rule: a clobbering call in a cold block still costs the hot path.
- A third enum variant beside a `NonZeroU32` lost the niche (4 to 8 bytes): +2 Ir per lookup (`FA:218-221`).
  `Step` niche-encoded in `Exit` cost +2.4 % on dispatch, and `#[repr(u8)]` gave -3.6 % (`FA:331-339`).
  Rule: check `size_of` and the layout of every hot key and exit type.
- A layout built separately from the front end's register ids wrote ITSTATE into unrelated fields
  (`FA:141`, `:144`).
  Rule: one source for the layout of shared state, with a contract test in a crate that sees both sides.
- An exit kind was taken as an architectural fact (`IndirectBranch` meant "exception return") (`FA:404-408`).
  Rule: the engine reports candidates and the core decides.
- Timer catch-up inside a JIT slow path made bus-master results depend on block ends (`FA:79-80`).
  Rule: no model work may depend on where blocks end.

### Access path
- Old routed path: P1 read 459 Ir = trampoline 203, adapter 22, routed_read 52, register DSL 88, model 48,
  JIT 43. A write also visited every output: about 200 to 250 Ir per S2 write (`SP/plan.md:145-147`).
  Rule: the cost was framework bookkeeping per access, not model work.
- A slow page helper that returns a constant costs 92 Ir (trampoline 42, adapter 22, call 19). A
  shadow-served load costs 30 Ir and plain memory costs 9 Ir (`SP/plan.md:127-139`).
  Rule: the floor for "no model call at a run-time address" is about 30 Ir. Only inline serving reaches 9 Ir.
- An occupancy check per hit cost 24 Ir per action store (p4 +1.85 %). The 0.1 % bar is 1.3 Ir per store, below
  layout noise (6 Ir from the entry's shape alone) (`SP/spikes/sp4-arb.md:16-24`, `:83-84`).
  Rule: per-access checks for rare conditions must cost zero instructions on the hit. Put them in the route's
  answer instead.
- Logging every slow access for replay cost 3.7 to 7.3 % on the MMIO rows (`RS/decisions.md:67-73`).
- A posted store cost about 6.5 k Ir in one form (`RS/decisions.md:85-86`; `SP/spikes/sp4-post.md:86`). In a
  later form it cost about 59 k Ir, mostly `memcpy` and a full walk at landing (`SP/spikes/sp4-post2-cost.md:19-31`).
  Rule: stalls, latencies, and posts must stay off the paths no workload takes, and the whole state must not be
  copied per event.
- Copying the route out of the cache before the `dyn` call, an out-of-line `try_view`, and moving `core` after
  the call each cost 0.04 to 0.9 M Ir (`FA:564-575`).
  Rule: in a hand-tuned hot path, small reshapes swing results by about 1 %. Budgets below that are noise
  (`SP/spikes/sp4-arb.md:22-24`).
- Accesses that refuse at several triggers need a test per trigger (`FA:173`). Keep immutable topology apart from
  `&mut` shared state, so that nested accesses can hold both (`FA:162`, `:172`).

### DMA and transfers
- Sampling the requester's acknowledge in the framework cost +22 to +40 % on s3_timdma and broke the protected
  TIM-061 test (`FA:595-597`; `RS/decisions.md:577-582`).
  Rule: a handshake that is synchronous in the peripheral's own spec must not get a second synchronizer in the
  framework.
- Sampling an input the spec already synchronizes (GPDMA-072) delivered it a cycle late, and 12 protected tests
  failed (`FA:588-589`).
  Rule: the framework adds no synchronizers. The model's spec owns them.
- GPDMA plans its next slot before the requester lowers its request, so each request costs a third instant
  (s3_timdma +15 to +36 %) (`RS/decisions.md:572-576`; `SP/plan-deviations.md:437-440`).
  Rule: a DMA's next slot should be a derived timeline over its request lines, not a planned event.
- A separate `progress` call per exception sequence cost p3 +8.7 % and s3_timer +11 %. Running the sequence in the
  call that forms it cost -0.7 % (`RS/decisions.md:113-120`).
  Rule: background work runs inside the operation that starts it, where it can.
- GPDMA has 1 526 cells, and output arrays visited whole made s3_timdma +122 % (`SP/plan.md` "From the phase-1
  finishing plan").
  Rule: any per-operation loop over a model's width is a bug; loop over what changed.
- A test of transfer bulk mode against per-beat mode needs a reach assertion. Otherwise "on == off" passes
  trivially (`FA:159`). The equivalence of bulk and per-beat runs is the designed oracle (`RS/invariants.md:324-355`).

### Determinism
- A commit phase that went slot by slot with lazy re-reads let reactions land in the same phase, depending on
  registration order (`FA:136`).
  Rule: take one snapshot of all pending changes, commit them all, then deliver.
- Restored inputs need a "reacted once per handler" rule, or a reset reaction loops forever (`FA:104-105`).
- A count kept outside the core must survive every core reinitialization (`FA:322-323`).
- `HashMap` iteration, the wall clock, and threads are banned in models (`CG` "Determinism hygiene"). The tracking
  then needed five thread-locals and two process-wide atomics, each with its own argument for why it changes no
  result (`CG` "Determinism hygiene", the recorder and register image entries).
  Rule: hidden global recorders cost a determinism argument per field.
- A test that assumes a queued background job stays uncompiled is racy (`FA:207-211`). trybuild's 1.5 s
  stale-lock takeover broke compile tests under nextest (`FA:507-512`).

### Tooling traps that shaped the code (short)
- llvm-cov counts the best single instantiation of a generic function, not the union. This is the most repeated
  entry (`FA:50-53`, `:81-82`, `:96`, `:102-103`, `:111-112`, `:194`, `:326-327`, `:358-361`, `:486-487`,
  `:618-620`, `:659-664`). It forced branches out of generic code and created non-generic helpers and visitors.
- Inlining shifts move rows by about 1 % in untouched code (`FA:252-255`, `:365-366`, `:398-402`).
- Process and agent hygiene: wait loops on `pgrep -f` matched their own command line and spun for hours
  (`FA:204-206`, `:533-534`). Full disks came from about 40 `target/` directories (`FA:130-132`). A clean
  rebase can still break code (`FA:44-45`, `:324-325`).

## 2. What reactive state got right (measured)
- Values known ahead of time and served from the image. P1 (status poll) went from 12.2 M to 6.06 M Ir (-50 %),
  and P2 (time base, served as a formula of `now`) went from 39.7 M to 18.2 M (-54 %) (main
  `tools/gate/perf-baseline.json` at `7bdc3936` against the branch file at `b9b3060dd`). In phase 1b alone the
  gains were P1 -53 %, P2 -7 %, and s3_timdma -14 % (`SP/plan.md` "Phase 1b checkpoint: TICKED").
- Value plus expiry (`fx.value(&timeline)`): time-reading memos stopped being "direct" (`RS/decisions.md:297-318`,
  phase 2 state).
- Exact rational clocks with anchors and `#[continuous]`: no drift after 10^7 edges, O(1) counter queries in
  closed form, and brute-force oracles that agree (`spike-time.md` "What works").
- Polled interrupt lines (a pure derivation in the same instant) recovered the +20 % that the single pass cost on
  the interrupt rows (s3_timer -4.1 % against the baseline) (`RS/decisions.md:517-521`; `SP/plan.md` spike
  follow-ups 4-5, 2026-11-13).
- Eager reactions with the deadline lowered in place recovered 82 % of the pulled design's gain (s3_timer -14.7 %
  against main) (`SP/r5-report.md:87-92`). Pulled reactions (debts) are therefore not needed.
- Early prototypes (11-02 to 11-05) were cheap and informative. A mask-based tracking with field cells was +4 % on
  s2_const (`SP/p1p2-report.md:51`). Moving GPDMA onto a framework transfer port and an agenda tournament tree
  cut s3 costs (`SP/r7-transfer.md`, `SP/r8-reaction-cost.md` table: agenda 446 to 188 Ir per access).
- Rules that worked: the cost rule "an action costs changed cells times their readers, else about zero", a watch
  mirror tested at the write, and frames and walks as closures that nest by construction
  (`RS/decisions.md:265-296`). The tracked read outside a frame costs 12 Ir, an unwatched write 19 Ir, and a
  watched write 31 Ir (`SP/plan.md` "Phase 1 checkpoint: interim reference").
- Memoization by attribute key: a memo hit costs +0 Ir, a recording +9 Ir, and a drained word +9 to 17 Ir
  (`SP/spikes/sp4-priv2.md:248`; `RS/decisions.md:315-318`).
- Posting stores with an action changed no bench row by more than +0.073 % (`RS/decisions.md:84-86`).
- The cache's per-block check costs 3 to 5 Ir per block execution, with one load and a subtraction folded into the
  budget compare (`SP/spikes/sp6-cache.md` "Verdict").
- The pattern catalog A to K and the shape analysis (two agents per peripheral group, 48 groups, reconciled) gave
  the data the concept was built from (`SP/plan.md:95-116`; `RS/hardware-facts.md`).
- Oracle-based contracts instead of debug checks: bulk against per-beat runs, split runs, and engine
  configurations (`RS/invariants.md:324-355`).

## 3. Where complexity came from
### Mechanisms that grew far beyond the concept
- The concept was "cells, red-green memoization, a read recorder" (`RS/README.md:41-43`). As built, the recorder
  has five thread-locals (`DIRTY`, `FRAME`, `SPILL`, `PEEKED`, `TIMED`) and two atomics (`FRAMES`, `TAGS`). Each
  holds several fields: watch mirror, owner and row tags, drop count, depth, the running entry's instant, the
  served set, frame scratch, the walk reads of a held access, peek values, and the timed answer of an access
  (`CG` "Determinism hygiene", the recorder entry, lines 161-189). `sim-types/src/track.rs` is 1 743 lines, with
  1 496 lines of tests.
- The tracking layout decision alone has seven sub-rules: dirty rows per slot, the E2 cell encoding, watch mirrors
  with tags, a `%fs` thread-local, sparse masks with a per-word index, closure frames, a drop count instead of a
  flag, and a leak bound for doubling buffers (`RS/decisions.md:265-296`).
- Memo policy grew causes and heuristics: direct memos for 5 causes, a red streak of 4 epochs, writing streaks,
  credits of 9 and 3, a way back at 2^k uses, a view credit, and a served set (`RS/decisions.md:297-318`,
  `:421-434`, `:444-447`, `:507-511`). Most were added to recover speed lost by a finer mechanism, then removed in
  a later phase.
- The access path gained, in phase 4 alone, latencies as edge chains, stalls with replay of the whole instruction,
  posted stores with landing rules, occupancy per output, and attribute-keyed memos. D11 carries four amendments
  (`RS/decisions.md:67-93`).

### Named exceptions, deviations, interim forms
- The branch has 53 distinct `invariant-not-enforced` ids at 137 sites. The marker form does not exist on main (git
  grep over `crates/`). Phase 3 added 17 named exceptions and phase 4 added 7. Twelve of phase 3's have "none
  planned" as their exit (`RS/invariants.md:58-82`, `:83-96`). Examples: `reaction-places`, `entry-ports`,
  `anchor-id-cells`, `slot-index-u32`, and `profile-key-u16`. These are bit-width limits of packed ids.
- The plan holds 70 deviation or speed entries (21 DV3, 23 DV4, 4 DS3, 16 DS4, 3 phase 5)
  (`SP/plan-deviations.md`).
- Interim API with planned exits: `#[derive(Cells)]` (`RS/decisions.md:326-331`), word cells (`:319-325`), noted
  lines and `Note` until phase 5 (`RS/invariants.md` rows `irq-line-number`, `noted-line-in-group`), `catch-up-granted`
  and `cpu-between-walks` until phase 5 (`RS/invariants.md:93-94`), and a hidden machine inspection seam until
  phase 6 (`RS/invariants.md:144`).
- Old and new paths coexisted: "the old path answers it as before until 4.15a" (`RS/invariants.md:93`). The
  register-policy layer was removed only in part 4.15b (`SP/plan.md` "State before compaction (2026-11-21,
  seventeenth)").

### Why
- The concept: synchronous instants, the pre-state, net change per instant, exact latencies, stalls that repeat
  whole instructions, posted stores, and bulk equal to per-beat. Each is a promise that every path must keep
  (`RS/promises.md:24-162`). Every promise needed its own mechanism and its own tests.
- The migration: "each phase moves every user of what it replaces" (`RS/decisions.md:14-15`), with today's
  models as the test bed. Phases 1 and 2 had to work in today's models, through `#[derive(Cells)]`, hidden
  `MappedMemory` fields, and `LegacyDomain` (`RS/decisions.md:490-493`; `SP/plan.md` phase 2 parts 4-6). Of the
  diff since the merge base, 1 284 files and +223 k/-159 k lines are under `crates/` (`git diff --stat`).
  Framework crates grew from main to the branch: `sim-periph` 21.5 k to 64.5 k lines, `sim-machine` 29.6 k to
  87.4 k, `sim-regs-macro` 6.8 k to 18.3 k, `sim-types` 2.7 k to 7.7 k (`wc -l` of `*.rs`).
- The constraints:
  - 100 % region coverage per generic instantiation forced non-generic helpers (see "Tooling traps").
  - "No run-time checks" forced each unprovable invariant into a named exception with tests (`CG` "Invariants by
    structure").
  - The speed rule moved from 2 % to a per-part budget of +0.1 % and then +0.3 %. That is below the 1 % layout
    noise (`SP/plan.md` "Human 2026-11-20: three speed-ups"; `SP/spikes/sp4-arb.md:22-24`).
  - Clippy limits of at most 5 arguments and 60 lines (`CG` "Simple over clever").
- The design fixed the public API word for word before any mechanism was measured. The time spike found 7 human
  questions in that fixed API ("the design fixed the author API, not the framework's representation of time";
  `SP/plan.md` phase 2, OD2-5).

## 4. Measured costs (Ir)
| Mechanism | Cost | Source |
|---|---|---|
| plain memory load (JIT inline) | 9 to 10 | `SP/plan.md:127-139` |
| slow page, helper returns a constant | 92 (trampoline 42, adapter 22, call 19) | `SP/plan.md:127-129` |
| shadow-served load (stub in front) | 30 | `SP/plan.md:134-135` |
| old routed MMIO read (P1) | 459 | `SP/plan.md:145-147` |
| old USART CR1 write (S2) | about 966 (evaluate of outputs 371) | `SP/plan.md:159-163` |
| old path framework per routed store / load | 224 / 70 | `SP/cost-phase4.md:15`, `:36` |
| PPB read through the route cache (p2) | about 580 (`routed_read` 392 + trampoline 188) | `SP/cost-phase4.md:16-17`, `:45` |
| recorded read, first phase 1 | about 150; outside a frame 17 | `SP/phase1-measures.md` "D7" |
| tracked read outside a frame, tuned | 12 | `SP/part6-measures.md:75` |
| tracked read in a frame | 42 | `SP/part6-measures.md:76` |
| operation with one unwatched write | 29 (write alone 19) | `SP/part6-measures.md:77`; `SP/plan.md` phase-1 interim |
| watched write with a one-word take | 124 (take 69) | `SP/part6-measures.md:78-81` |
| direct memo recompute bookkeeping | 29 to 33 | `SP/part6-measures.md:89` |
| recorded memo evaluation (warm-up) | 230 to 262 + 84 + 109 + 48 per word | `SP/part6-measures.md:90-92` |
| memo hit (attribute key) | +0; keyed memo out of line about 29 | `SP/spikes/sp4-priv2.md:184`, `:248` |
| epoch-compare cache | about 60 | `FA:228` |
| route-cache hit path (s2) | about 30 to 45 per MMIO access | `SP/spikes/sp4-route.md:20` |
| `Chains::shortcut` + `touch` over the route cache | about 35 per access | `SP/spikes/sp4-route.md:94` |
| route walk (`learn_route`, s3_dma) | about 1 300 | `SP/cost-phase4.md:141` |
| fetch walk with no place | 1 717; `Chains::holding` 305 | `SP/spikes/sp4-fetch2.md:24`, `:64` |
| generic window path (`PolicyLayer::access`) | about 90 self | `SP/cost-phase4.md:22` |
| occupancy check per action store | 24 (test 13 to 14) | `SP/spikes/sp4-arb.md:73`, `:83` |
| waiting access (`busy_wait`) | 261 | `SP/spikes/sp4-arb.md:77` |
| posted store | 6 458 (landing walk 2 647); later form 59 435 | `SP/spikes/sp4-post.md:86`; `SP/spikes/sp4-post2-cost.md:19` |
| flag test + record per chain access with an action | 20 to 21; 170 if computing the end | `SP/spikes/sp4-post2.md:154-155` |
| lend (core to a transfer sequence) | 344; with glue 1 200 to 1 300 per sequence | `SP/spikes/sp5-exc.md:131` |
| one reaction across models (instant shift) | about 3 500; k = 1 sampling about 3 200 per change | `SP/plan.md` spike-3 notes, 2026-11-12/13 |
| old reaction per DMA access (r7 head / tuned) | 4 315 / 3 489 | `SP/r8-reaction-cost.md` "1." |
| per interrupt, core instance machinery | +4 300 to 5 000 over phase 1b | `SP/plan-deviations.md:158-162` |
| `dyn` host family | +1.67 % p2 (+0.5 to 0.7 % after narrowing) | `FA:603-605` |
| second `dyn` call site per access | p2 +7 % | `SP/plan.md` "seventeenth" merge-time list |
| dispatch (`drive`) per block exit | 115 to 132 instructions | `FA:138` |
| per-enter store in the frame | +2.27 % unchained dispatch; +3.4 % | `FA:225`, `:230` |
| JIT cache per-block check + stamp | 3 to 5 + 4.0 (count +2.0) per block execution | `SP/spikes/sp6-cache.md` "Verdict" |
| value used in a cold block (compile) | about 23 000 | `FA:297-299` |
| Cranelift x64 per memory access | about 3 register copies | `FA:227` |
| salsa against the hand-written mechanism | 10 to 25x | `SP/salsa-eval.md:97-99` |

Rows against main (s rows; P rows have no main values before the topic):
- At the phase-3 checkpoint the s rows were +38 % to +135 % over main: s2_const 54.9 M (+85 %), s3_timdma 4.08 M
  (+135 %), s3_timer +96 %, s4 +38 %. Compute rows (s1, s5) were about +1 % (`SP/plan.md:2629-2631`).
- On 2026-11-18 the figures were s2_const +45 %, s3_timer +86 %, s3_timdma +101 %, s4 +47 %, and s1 +1.5 %
  (`SP/plan.md:3361-3362`).
- The merge needs main's baseline on every row (`RS/decisions.md:529-532`).

## 5. Where time went
Timeline, from the `SP/plan.md` sections and the dates in `RS/decisions.md`:
| Span | Dates | What |
|---|---|---|
| prototypes r1 to r8, salsa | 11-02 to 11-05 | about 9 study branches; cheap, decisive numbers |
| analysis and concept | 11-06 to 11-07 | pattern rounds (7 scenario agents, 48 shape groups x 2 + reconcilers, 21 access agents, 19 DMA agents); 9 concept review rounds (269 raw findings in round 1) |
| design | 11-07 to 11-08 | D1-D21, G1-G8 one point at a time; 4 design review rounds; sign-off 11-08 |
| phase 1 | 11-08 to 11-10 | plan reviews 1-8 + medium; first build 35x slower and stopped; 5 spikes; finishing plan 3 reviews; checkpoint review 19 shares, 2 rounds |
| phase 2 | 11-10 to 11-12 | plan drafts 1-11, 6 full review rounds; a time spike after 3 rounds; 7 speed rounds |
| phase 1b | 11-12 to 11-13 | plan draft 18; checkpoint 26 holes |
| phase 3 | 11-13 to 11-17 | plan drafts 1-4+, waves A-E, sub-plans; 7 compactions inside |
| phase 4 | 11-17 to now | plan 5 343 lines, 71 parts, about 15 SP4 spikes; human questions Q1-Q45; still open |
| phase 5 plan | in parallel | 21 drafts |

Evidence of effort:
- 17 compactions of the workspace agent's session (`SP/plan.md` headings "State before compaction", the
  seventeenth on 2026-11-21).
- 2 183 commits on the branch not on main (`git rev-list --count main..HEAD`).
- 59 study branches, about 52 of them for this topic (`git branch --list 'study/*'`).
- The scratchpad holds 8 202 files and 278 Markdown files. Among them are design drafts 6 to 11 plus 8 "pre-r"
  copies, phase 5 plan drafts 3 to 11 plus 14 named copies, and deviation drafts 6 to 11 plus 11 copies
  (`ls SP/`). `SP/ckrev/` holds 632 review files (78 briefs, 45 shares).
- 70 open-decision ids (OD*) and 45 human questions in phase 4 and 5 (`grep` in `SP/plan*.md`).

Rough split of the elapsed time (about 20 days of the topic), estimated from the table:
| Activity | Share | Basis |
|---|---|---|
| analysis, concept, and design with reviews | about 30 % (6 days) | 11-02 to 11-08, of which concept and design review rounds take about 2 days |
| review rounds on plans and diffs | about 25 % | phase 1 plan 8 rounds, phase 2 6 rounds and 11 drafts, phase 1b 18 drafts, phase 5 21 drafts, checkpoint reviews of 15 to 24 shares each |
| migrating existing models and tests | about 20 % | phase 3 waves and phase 4's 71 parts; the old and new paths coexist until 4.15 |
| speed tuning and spikes | about 20 % | phase 1 stopped for 5 spikes; 7 speed rounds in phase 2; about 15 SP4 spikes; dead ends `FA:523-575` |
| process overhead | about 5 to 10 % | full gate per part until 11-10; per-part merge checks until 11-21; 17 compactions; stuck agent loops |

Process corrections the human made along the way:
- 11-10: "why it takes so long". Answer: a full gate per part, strictly sequential parts, and no spike before the
  plan review. Fixes: only crate tests per part, parallel worktrees, and spikes first (`SP/plan.md:1409-1418`).
- 11-20: `target/` is kept per part, callgrind runs only before merge checks, and the budget is +0.3 % per row
  (`SP/plan.md` "three speed-ups").
- 11-21: the 4b checkpoint is folded, part reviews are batched, full merge checks run only at checkpoints, speed
  rounds run only for parts with `Cost:`, and "an agent adds no step, check, or limit of its own" (`SP/plan.md`
  "Speedups"; commit `3b90b4008`).
- The human twice ended plan reviews by decision, with every open finding turned into a required test (phase 1 and
  phase 2, `SP/plan.md` "Finishing-plan reviews" and "Medium review of draft 10").
