# Joint JIT design: suffix interpretation, tail-less Stop, loop regions, region-local lazy flags

Status: **signed off (human 2026-10-29)**: part 1 sequence, part 2 Q2 (contract in core-machine.md §4, A-core-state-split), part 3 Q3 cap 32, Q4 by step 0, Q5 close the four options, Q6 drop register promotion. The §7 texts are applied with their steps (A-suffix-interp now). **Step 3 (loop regions, §3.3 and its parts of §5-§7)
is a redesign, draft for human sign-off (2026-10-30)**; it replaces the signed-off static former after step 0's NO GO.
Rev 1 (2026-10-28) covered the four
queued candidates (ops/state.json): A-jit-superblocks, A-lazy-flags (with A-flag-lowering part 1, N/Z in one 64-bit
slot), candidate 9 (guest registers and flags in host registers across chained blocks), and the tail-less Stop named
in specs/archive/reviews/2026-10-27-clif-size-step0.md. Rev 2 makes three changes:
- It adds a new step 1 from rev 1's question 7, now measured: specs/archive/reviews/2026-10-29-steady-translations.md (tools on
  `archive/impl/steady-translations` `eac9664`).
- It applies every finding of the design review, including the A-frame-in-registers result:
  specs/archive/reviews/2026-10-28-frame-in-registers.md, **dropped**.
- It records the reviewer's views on the open questions (§8).

Base: main `df6c5e8`. Proposed doc changes (§7) are text and are not applied. Decision criterion (human): main-thread
cost. That is the gate's Ir per iteration (`jit` mode, window 10/40) and perf-stat main-thread cycles in `hybrid`,
which is what real runs and `./x bench` use. Every mechanism is general (run starts mid-block, stops, loops, flags) and
none is keyed to CoreMark or another benchmark firmware.

## 1. Summary
- **What costs what (measured, §2).** The S1 gate metric is 80 % translation (1.355 M Ir/iter; generated code 17 %).
  The `hybrid` main thread of S1 at steady state is 282 k Ir/iter, 85 % of it generated code. S2/S3 generated code is
  < 10 % of their cost, and S4 is 97 % translation.
- **S1 never stops translating, and 70 % of it is waste.** After slice 40, 70 % of the whole translations are *suffix
  blocks* (steady-translations review §3). A run that ends in an interpreted prefix dispatches the next block with the
  budget used up. That block starts mid-way through an existing block, so it is new; it is compiled but not run, and
  the next run starts in it. About 80 % of these are tails of existing blocks. Prototype ("a block translated with
  budget ≤ 0 is built as an interpreter program"): **S1 gate -27.7 %, S1 steady -21.8 % Ir**. S2, S3 and S4 do not
  split blocks this way at steady state and are unchanged.
- **New measurements of rev 1 (§2.3), still valid:**
  - In S1, 93.5 % of block entries come over a direct edge.
  - Nested loop regions of ≤ 32 / 64 guest instructions would make 44 % / 58 % of S1's entries internal.
  - 40 % / 55 % of the flag writes that leave a block are dead on the internal edge.
  - No gate workload ever executes a stop tail. All 45-156 Stops per S3 iteration have an inert rest.
- **Composition.**
  - The suffix step removes translations; the tail-less Stop makes the remaining translations cheaper. Their S1 gate
    gains overlap, so the tail-less gain is re-derived on the smaller base.
  - Loop regions and region-local lazy flags act on the generated code (hybrid main thread) and need the tail-less
    Stop's single cold exit per slow-call site.
  - Carrying state across chained blocks in tail-call arguments is out. A-frame-in-registers, the cheapest form of it
    (only the budget), measured s1/s4 gate Ir +10 % and no cycle gain. The slow paths read the budget from the frame,
    so stores at exits and slow calls replace the saved loads.
- **Recommended sequence (§5):**
  - (0) Step-0 measurements.
  - **(1) A-suffix-interp:** interpret run-start suffix blocks under their own key. S1 gate ≈ -28 %, S1 steady
    ≈ -22 %; the hybrid worker does ≈ -34 % of its steady S1 compile work.
  - **(2) Tail-less Stop:** S1 gate a further -6..-10 %, S4 gate -6..-12 %, hybrid main ±0. **Done (A-tailless-stop
    attempt 2, 2026-10-28):** measured S1 compile-first -7.73 %, S4.compile -6.25 % (§6).
  - **(3) Loop regions, cap 32 (redesign, draft for human sign-off 2026-10-30, §3.3):** observed former on the main
    thread, region compile on the worker, K = 1. Go: s1_coremark ≤ -5 %, s5_matmult_int ≤ -3 % (required second
    workload), s5_crc32 ≤ -3 % (confirming).
  - **(4) Region-local lazy flags:** S1 hybrid main a further -4..-6 %, after step 3's go (3e).
  - Promotion of guest registers inside regions: dropped (review).
  - Close: candidate 9 across chained blocks, cross-chain lazy flags, QEMU-style lazy operands, N/Z in one 64-bit
    slot.

## 2. The problem, measured
### 2.1 Where the main thread spends (callgrind, `./x profile`, gate profile, main `df6c5e8`)
| workload, mode, window | Ir/iter | compile (+ alloc) | generated code | dispatch | rest |
|---|---:|---:|---:|---:|---:|
| S1, `jit`, 10/40 (the gate) | 1 354 961 | 72.9 % (+7.3 %) | 235 115 = 17.4 % | 1.0 % | 1.4 % |
| S1, `jit`, 800/1200 | 729 658 | 58.8 % (+5.2 %) | 238 477 = 32.7 % | 2.0 % | 1.3 % |
| S1, `hybrid` main thread, 800/1200 | 281 825 | 4.4 % (front end, plan) (+2.0 %) | 238 350 = **84.6 %** | 5.1 % | 3.9 % |
| S1, `hybrid` worker, 800/1200 | 482 661 | 91.8 % (+7.4 %) | – | – | 0.8 % |
| S4, `jit`, 10/40 (the gate) | 173.7 M | 84.8 % (+12.0 %) | 0.01 % | 0.3 % | 2.9 % |
| S4, `hybrid` main thread (step0 review §4) | 13.0 M | front end 3.0 M, optimize 2.2 M, install 1.3 M, plan 1.2 M, Program 1.2 M | ≈ 0 | | |
| S2-const / S3-timer (profile-v1) | 14.8 M / – | ≈ 0 | 9.5 % incl. adapters / small | | MMIO, NVIC, machine |

### 2.2 Why S1 keeps translating (steady-translations review, measured)
- After slice 40, no whole translation is fresh code: every one starts inside an earlier whole block, and none is a
  re-translation. There are no flushes, no invalidations and no IRQs.
- **Suffix (70 % after slice 40, 54 % of the gate window's whole blocks):** a run ends in a prefix. The dispatcher
  continues at the PC after it and translates (in `jit`: compiles) the block there. Only then does that block's budget
  check end the run, so the block is built but not run. The next run starts there.
- **Boundary (rare):** the same, when the budget ended exactly at a block boundary.
- **Entry (26 % of steady blocks):** a data-dependent first jump to a PC in the middle of known code.
- In `hybrid`, the main thread builds the same blocks (as programs), and the worker compiles every one of them, suffix
  blocks included.
- Prototype (budget ≤ 0 at the miss → interpreter program): gate 1 354 959 → 979 944 Ir/iter (**-27.7 %**, compile
  987 571 → 652 975); steady 729 655 → 570 505 (**-21.8 %**). The review explains why this is general: every run that
  ends mid-block pays a full compile for each new resume PC. That covers time slices, debugger `run_for` splits, IRQ and
  exit-request returns, and WFI wake-ups at varying instants.

### 2.3 What the generated code and a translation consist of (earlier reviews)
- **Generated code, S1** (specs/archive/reviews/2026-10-25-code-expansion.md §1.3, before A-chain-lowering and
  A-flag-lowering): block overhead 36.9 % (budget 9.2, prologue 5.5, frame loads 3.2, exit/chain/epilogue 19.0, of
  which the null check, 4.4, is gone), memory path 27.3 %, flags 12.9 %, register file 9.2 %, data 12.8 %. That is
  19.5 host instructions of overhead per block entry, at 3.95 guest instructions per entry.
- **Translation** (step0 review): 1.27 M Ir per translation. Regalloc is 45 %, VCode lowering 24 %, our lowering
  13 %. Fit: Ir ≈ 50.5 k + 6.53 k per CLIF instruction + 3.02 k per CLIF block; a block parameter costs ≈ 14 k.
- **Stop tails** are 8.9 % of the CLIF but 15.0 % / 10.7 % of S1 / S4 compile Ir. Bounds on the saving:
  - E4 (no tails): -13.8 % / -9.7 % of the translation.
  - E5 (E4, plus no dispatch block, plus no register-block reload): -20.1 % / -15.6 %.
  - The reload part (E1: 0.9 % / 1.4 %) belongs to the pinned register block item (`Pin<Box<..>>`, human
    2026-10-27), not to the tail-less Stop.
- **Flags** (code-expansion §1.4): 69 % of the flag writes leaving a block are dead on every static successor. The
  ablation upper bound is -10.4 % of the generated code.

### 2.4 Edge profile, region simulation, flag liveness, stop counts (rev 1 measurement)
**Hook and runs.**
- A scratch hook records each block's start, its chaining, its constant targets, its instruction count, and the
  registers and flags it reads before writing and writes outside conditional regions.
- It also records every executed edge (dispatcher `execute`) and every interpreter `Stop`, including whether the rest
  of the instruction is inert.
- Hook: `specs/archive/reviews/2026-10-28-jit-joint-tools/scratch.patch`, never merged, active only with `SIM_JJ=1`.
- Runs: `--config interpret-only` (before A-jit-config step 5: `--mode interpreted`; every edge passes the dispatcher; same blocks as `jit` = compile-first), after 40 / 20 / 10 warm-up
  slices (S1 / S2 / S3); S4 is one start-up.

**Regions.** A region is a strongly connected component (SCC) of the executed direct-edge graph. An SCC above the cap
loses its header (the member with the most outside entries) and is split again, which gives a loop nesting forest.
The liveness counts are one step from the source block to the target block.

| S1 per iteration (5 007 block entries, 4.72 guest instructions per entry) | value |
|---|---:|
| entries over a direct edge / a backward direct edge / a one-block self-loop | 93.5 % / 47.3 % / 19.2 % |
| flag `SetReg`s / flag writes leaving a block / dead on the taken direct edge | 18 117 / 16 859 / 82.1 % |
| GPR `GetReg`s / `SetReg`s | 11 827 / 12 968 |

| S1 region cap | regions (guest instr.) | internal edges / iter (% of entries) | region entries / iter | side-entered members | dead flag writes on internal edges (% of leaving) | forwardable GPR loads | dead GPR stores |
|---|---|---:|---:|---|---:|---:|---:|
| 16 | 13 (102) | 1 833 (36.6 %) | 141 | 9 | 5 470 (32.4 %) | 18.3 % | 5.2 % |
| **32** | 21 (260) | **2 203 (44.0 %)** | 144 | 12 (0.2/iter) | **6 821 (40.5 %)** | 26.6 % | 6.6 % |
| 64 | 22 (391) | 2 883 (57.6 %) | 127 | 20 (0.5/iter) | 9 357 (55.5 %) | 46.9 % | 13.3 % |
| ≥ 128 | 20 (491) | 3 495 (69.8 %) | 122 | 24 (5.4/iter) | 11 622 (68.9 %) | 51.8 % | 13.3 % |

- **S2-const and S2-ptr** are one self-loop block each (18 / 23 instructions, 99.8 % of entries). That is about 20 k of
  14.8 M Ir per iteration, ≈ 0.1 %.
- **S3** forms no regions: its loops run through IRQ and WFI.
- **S4** has 4 regions of 31 instructions, but it is 97 % translation.
- **Stops per iteration:**
  - S1 and S2: 0.
  - S3-timer: 200, of which 100 mid-block. S3-multitimer: 308 (156). S3-dma: 89.7 (44.8). S4: 6.
  - **Every one has an inert rest**, so no stop tail runs.

## 3. Options per candidate
### 3.1 Run-start suffix blocks (A-suffix-interp, new; DROPPED human 2026-10-28: resume points are ordinary blocks under the same tiering, engine.md; kept here as the measurement record)
- **S1, the prototype:** a miss with budget ≤ 0 builds an interpreter program.
  - It measured the saving.
  - It leaves the block under its whole key. A PC that is later reached by a jump would then stay interpreted.
- **S2, recommended (the steady-translations review's refinement 1):**
  - After a prefix run (or any block) that uses up the budget, the dispatcher does not dispatch again. It ends the
    run with `Exit::Budget` at the PC, so nothing is built in that run.
  - The first block of the next run (arrival `First`) that misses its whole key may start strictly inside a cached
    whole block (the cache knows block ranges per page). If so, it is built as an interpreter program under its own
    key, `Length::SUFFIX`.
  - `SUFFIX` is encoded inside the 4-byte length's payload range, like `STEP` (no wider key; FAILED_APPROACHES
    A-jit-prefix-interp review).
  - A later jump (arrival `Next`) to the same PC misses `SUFFIX` and builds the normal whole block, so a hot PC never
    stays interpreted.
  - Entry state is part of the key, as for prefixes, so IT-state starts are covered.
  - `hybrid` queues no job for a suffix block.
- **Cost per use:** one program build (≈ 30-40 k Ir, once per distinct suffix PC) plus the interpretation of the few
  instructions before the next block (each suffix PC is used 4.3 times on average in S1). A compile costs ≈ 1.1 M Ir.
- **Invariants:** exact budget (unchanged: the run ends at the same instruction boundary); equivalence of the modes
  (suffix blocks are interpreted in all of them, as prefixes are); the chain contract (suffix blocks are not linked:
  they are reached only by the dispatcher at a run start); code-write detection (registered in `Blocks` like any
  interpreted block).
- **Not covered:** the "entry" class (26 % of steady blocks), which needs tail sharing or tier-up by count. That is
  a separate item.

### 3.2 Tail-less Stop (from A-clif-size)
- **T1, a stop flag tested at the end of each instruction:** a hot-path test after every instruction with a slow-call
  site, ≈ +8 % generated code. This is what A-jit-codegen-1 removed. Rejected.
- **T2, spill and resume in the interpreter (recommended):**
  - A site with status ≠ continue goes to one cold block. That block stores the values the rest of the instruction
    needs (today's `carried` set, plus the raw result) into a frame spill area. It also stores any SSA state of a
    region (§3.3). It then returns `Resume(op)`.
  - On a fault, the dispatcher exits at the instruction, as today.
  - On a stop, it resumes the block's `Program` at the next op, with the spilled slots and `stop` set. The interpreter
    already sends every later access of the instruction through the slow path and exits `Stop` at the next `Start`
    (`interp.rs`), so the semantics are those of today's tails.
  - The per-site dispatch block disappears.
- **Where the `Program` comes from.** A program is needed for nearly every compiled block, since most have a load
  whose rest is non-inert.
  - `hybrid`: the program already exists (`Body::Interpreted(Box<Program>, ..)`, `cache.rs:286`). Keep it at install
    instead of dropping it; this costs memory only.
  - `jit`, option (a): build it at translation, ≈ 9 k Ir = +0.7 % of a translation, plus memory.
  - `jit`, option (b): keep the block's guest bytes (≤ 128 B) and rebuild the program on the first non-inert stop of
    the block. This is correct even after a store into the running block, because the kept bytes are the old code.
  - Step 0 measures the memory of (a).
- **Runtime per non-inert stop:** about 0.2-0.4 k Ir, against ~20 Ir for a tail. Measured frequency in the gate: 0.
  In general firmware it would be reads that end the block, such as a receive-data read that changes an IRQ line.
  Each of these already pays an MMIO access (~1 k Ir) and a block exit.
- **T2', tails kept for register-only rests:** a variant, decided by step 0 (a).
- **Saving** (E4 plus the dispatch-block part of E5, minus the spill stores of ≈ 2.5 values per site; reload not
  counted): **-8..-14 % (S1) / -6..-12 % (S4) of a translation.**

### 3.3 Superblocks: loop regions (A-loop-regions) — **redesign, draft for human sign-off (2026-10-30)**
Source: the redesign proposal ops/archive/2026-10-30-loop-regions-redesign.md (orchestrator branch, `2eff250`) with
the human's decisions of 2026-10-30 applied (journal item "loop-regions-redesign"). Code references are main
`1cf4819`.

**History.** Rev 2 (signed off 2026-10-29) specified R1, a *static* former: a whole block reached by a jump passed a
byte pre-filter (a constant backward `B` to it within 256 B), and a decode-ahead with the front end collected its
natural loop up to the cap, in `jit` at first translation and in `hybrid` at enqueue on the main thread. A side-entered
member got its own single block, and the hybrid policy promised "no double compiles". Step 0
(specs/archive/reviews/2026-10-28-jit-step0.md) gave NO GO (human 2026-10-28). The pre-filter cost ≈ 4.3 k Ir per
header and passed 23.3 % (S1) / 7.2 % (S4) of headers. Decode-ahead cost 8.8 k Ir per block. The former at K = 1 cost
S4 production main +8.6 % (criterion ≤ +1 %). Side entries were 48.5 per S1 iteration (assumed 0.2), which made
compile +26.6 %. The runtime gain was never measured. Everything below replaces R1.

**Tiering stays K = 1 (human 2026-10-30).** Production keeps `Threshold::After(1)` with one worker
(`Tiering::production`, crates/sim-engine/src/jit.rs:82-90). Compile work runs on the background worker and must not
affect the main thread. The former step 3a (K = 2) is dropped. Consequences:
- Every member is compiled as a single first, at its first execution (`Background::promote`,
  crates/sim-engine/src/hybrid.rs:467-479). The region job compiles the members again, inside the region, on the
  worker. The installed region replaces the singles.
- **The main thread never compiles; the worker compiles a member twice (single, then region).** (Test tierings with
  `workers = 0` compile due jobs on the main thread, as today: `Compile::Main`, hybrid.rs:419-424.) On the main thread,
  regions cost only bookkeeping: the observation on interpreted dispatches and the walk at the region threshold.

**Observation (main thread, interpreted dispatches only).**
- Where: the interpreted arm of `execute` (jit.rs:932-949), next to the count update in `hybrid::interpret`
  (hybrid.rs:556-575). Interpreted blocks are never linked, so every interpreted entry passes the dispatcher, which
  knows the block it ran before.
- What: a **back-edge bit**, set when the predecessor starts at or above the block's PC (≈ 5 Ir). Up to **2
  predecessor slots** (cache indexes), or "many" (≈ 5 Ir).
- What is free: compiled blocks and run starts (no predecessor) record nothing. `compile_first` has no interpreted
  whole blocks, so it observes nothing and forms no regions (Q4).

**Formation (main thread, at the region threshold R).**
- **Trigger.** A block B, at its R-th interpreted execution (count == R, so at most once per block), with the
  back-edge bit set, at the default entry state, at no breakpoint, and with no breakpoint set (the engine's only
  debugger state: halt runs nothing, `Engine::step` uses STEP blocks, never H's cell). H, the region's entry, is B
  unless the rotated-loop rule applies (Rotated loops, below).
- **R is a design parameter.** Recommendation: **R = 2**. The second entry is the first possible entry over a back
  edge, and by then every member of the first iteration is translated and has its single queued. 3b measures R ∈ {2,
  3, 4}: attempts, regions, forming Ir on the S4 main thread, missed headers (below), and the worker double compile.
- **Walk.**
  - From B, it visits only blocks that are already translated, follows constant exits and guarded returns (Guarded
    returns, below), and stays within the cap (32 guest instructions, ≤ 8 members).
  - It keeps the members that lead back to B (the natural loop of B in the visited set, headed at H: Rotated loops).
  - A block that is not yet translated, or is not an interpreted whole block with a live job, ends the region as a
    chained exit.
  - No front-end pass and no new plan: the counter `region_decodes` stays 0 and is asserted.
  - Cost: ≈ 150 Ir per visited block, ≤ ≈ 2.5 k per attempt. S4 estimate: 0.1-0.55 % of the main thread, worst case.
- **Partition (Q5).**
  - Each block is an owned member of at most one region; callee copies are not owned. Inner loops come first: an inner header reaches R before its outer header
    does.
  - The walk ends at a member of another region, and at any other block with the back-edge bit set (an inner header,
    formed or not). These become chained exits.
  - No absorption in v1. Absorption is added only if the 3b checkpoint shows outer edges > 15 % of entries.
- **Missed headers (limit, measured in 3b).** If H's single is installed before H's R-th interpreted execution, H is
  never counted again and forms no region. This happens in lockstep when the latency is shorter than R − 1 loop
  iterations. Free-running, it happens when the worker finishes H's single within one iteration; such a loop is long
  and gains little per edge. 3b counts headers with the back-edge bit set at their install with count < R. If that
  share matters, a later fallback forms the region at the install dispatch as well.

**Guarded returns (human 2026-10-28, regions-3b (b)).** The walk follows call/return pairs. An indirect exit that
returns to its call site becomes a *guarded internal edge*: the region compares the actual target with the call
site's return address and continues inside on a match; a mismatch is the member's ordinary indirect exit.
- **Why.** 3b checkpoint: s5_crc32 0 % internal edges (its loop calls `rand_beebs`; the `bx lr` ended the walk),
  S1 37.7 %, matmult 89.1 %; S1 outer edges 35.2 %.
- **No new observation.** The IR has no call (BL = `SetReg(LR)` + `Jump`, `bx lr`/`pop {pc}`/`ldr pc` = `Indirect`,
  ir.md "JAL, JALR"); the engine stays ISA-neutral. The walk infers a pair from what 3b already records:
  - *Call candidate:* a visited block C with a single constant exit to E != C.end (C.end = the address after C's last
    instruction), where the block T at C.end is translated and one of T's observed predecessors (its 2 slots, not
    "many") left through an indirect exit (a per-block flag in the cache's side data). T is the *return site*.
    A conditional call (a block with a conditional exit) has no single constant exit, so it is
    no call candidate: the walk treats it as a jump (human 2026-10-29 regions-call-candidate (a); former.rs:20).
  - *Return:* a block X with an `Indirect` exit, reached from E in the context of T, with X in T's predecessor
    slots. Then X -> T is a guarded edge. This is single-target *per call site*: a callee shared by several call
    sites returns to several targets overall, but its static return address here is one, and the slot confirms that
    X went there on the main thread. A shared callee is therefore never rejected for "many targets".
  - Cost: main thread per dispatch 0 (the slots and `Last.direct` exist); walk +2 node lookups per call candidate
    and one slot compare per return, est. <= +1 k Ir per attempt.
- **What is followed.** Only return-shaped indirect exits (any `Indirect` that the slot confirms goes to the return
  site: `bx lr`, `pop {..., pc}`, `ldr pc, [sp], #4`). Not followed (they stay chained exits through the entry
  table): `blx rN`/function pointers (no constant callee), `tbb`/`tbh` and `ldr pc, [rN, ...]` tables (several
  targets, no per-site prediction), an indirect exit outside a call context (the region's own function return).
- **Callee blocks are copies, not owned members.** The walk keys a visited block by (PC, return site). A copy counts
  against the cap (32 instructions, 8 blocks, copies included), but:
  - it is not marked as a region member (`Seen::region` stays `None`), so it ends no other walk and another hot
    loop can copy it too (a callee shared by two hot loops is duplicated per region);
  - the side-entry cut (i) does not apply to it (other call sites enter its single, which stays linked);
  - its cell is not unlinked at install; the region is registered under its range (invalidation, breakpoints).
  - Owned members (C, T, the loop blocks) follow the existing partition and cut rules unchanged.
- **Depth and recursion.** Return-site depth D = 1 (leaf callees; a call inside a callee copy ends the walk as a
  chained exit, `calls_depth`). A call to the trigger B (recursion) ends the walk at C (`calls_recursive`).
- **Back-edge bit: stays "constant exits only".** A return must not set it: every return site (usually below its
  callee) would become an inner header that ends the walk. A call to a lower callee does set it (BL is a `Jump`).
  Walk rule: at a confirmed call candidate, E is entered as a callee copy despite the bit if E is in no region.
- **Limit under K = 1.** The walk visits only interpreted blocks with a live job. A callee already compiled (called
  before, e.g. from start-up or another loop) cannot be copied without a decode, and `region_decodes` == 0 stays.
  Its call ends the walk (counter `calls_compiled`).

**Region job and install (worker only).** "H" here is the region's entry, which may differ from the trigger B
(Rotated loops).
- **The job.** It holds the members' jobs (`Arc<Job>` with IR and plan, hybrid.rs:64-77), so their IR outlives a
  member single's install until the region is compiled. The region gets its own side data: member ranges, prefix
  costs and exit words.
- **It replaces H's own job.** H's single is canceled (`Job::cancel`, hybrid.rs:92-96): it is skipped if still
  queued, and its result is dropped if the worker already compiled it. H keeps running interpreted until the region is
  ready. The region is then installed at H's dispatch by the existing install on demand (jit.rs:922-931;
  tiered-execution.md "Hybrid" 4) and linked at H's cell (`Entries::link`, runtime/entries.rs:102). No new install
  path is needed.
- **Members run as singles meanwhile.** They are installed at their own dispatch, as today, and chain to H's
  (unlinked) cell, so every iteration passes the dispatcher until the region is installed. At the region's install,
  the members' cells are unlinked (`Entries::unlink`, runtime/entries.rs:113). The singles become garbage and are freed
  with their module (no reclamation, tiered-execution.md "Hybrid" 4).
- **Lockstep.** The region is scheduled on the virtual serial worker at formation and occupies L × members dispatches
  (`VirtualWorker::schedule`, hybrid.rs:409-415, which today charges one latency L per job). The member singles were scheduled earlier, so they are ready first. H's
  single was reserved but is never pushed. "The worker compiles exactly the jobs that get installed" (hybrid.rs:27-32)
  still holds: member singles, then the region.
- **Worker cost (measured in 3b, 3e).** A region's compile is ≈ the sum of its members' singles −5..−10 % (merged
  prologues and exits), plus ≈ 14 k Ir per selector entry. It is paid once per region at warm-up, and 0 at steady
  state. Estimate: S1 ≈ 55 member blocks ≈ 65 M Ir once; S4 4 regions ≈ 25-35 M Ir, i.e. +15..+25 % of S4's worker
  work. Free-running, it does not touch the main thread. In lockstep it delays later installs, which the S4 main
  criterion (§6) catches.
- **Rejected: forming on the worker from a snapshot of the observation.** The walk needs main-thread state: the cache
  (translated blocks, exits, live jobs), breakpoints, the region registration under member ranges, and the lockstep
  schedule. A snapshot would copy that per attempt, which costs more than the ≤ 2.5 k Ir walk. It would also make
  formation depend on when the worker reads the snapshot, so it would no longer be a function of main-thread counts.

**Side entries: two parts (Q2).**
- **(i) Cut at formation.** A candidate member (not H; see Rotated loops for when the cut does not apply) with an observed predecessor outside the candidate set, or with
  "many", is left out. Its edge becomes a chained exit.
- **(ii) Late side entries through a selector.**
  - The region function starts with a `br_table` on an entry index in the frame. Every kept member gets an index.
  - Only H is in the entry table. The dispatcher maps a member PC to (region, index), sets the index and enters the
    region.
  - Cost: ≈ 14 k Ir of worker compile per member index; one dispatcher pass per late side entry. The `side_entries`
    counter records them.
  - Under K = 1 the member's single already exists, so a late side entry could instead keep the member single linked
    (Q-R3).

**Rotated loops: the region's entry is its single outside-entered member (human 2026-10-28, regions-guarded C (a)).**
- **Names.** B = the block that triggers (back-edge bit, count == R); H = the region's entry (header). H = B unless
  the rule below applies. Everything after Formation (job, install, link, unlink, invalidation, lockstep schedule)
  is keyed by H, the entry, never by B.
- **Why.** The back-edge bit is an address-order heuristic. In S1's list walk (core_bench_list) the pre-header jumps
  to the bottom test T, which branches back to the body B below it, which falls through to T: B gets the bit, but by
  dominance the loop's header is T, and B -> T (a fall-through) is the true back edge.
- **Rule.** After the walk from B, take the loop L = the owned members that lead back to B (callee copies excluded;
  the uncut natural loop). A member is *outside-entered* if its observed predecessors are not all in L, or "many"
  (B included in this test, unlike the cut). If exactly one member M is outside-entered and M != B, then H = M, no
  member is cut, and the region is L with M first. Otherwise (none, B only, or B plus others, or >= 2 members) the
  existing cut (i) applies unchanged, headed at B.
- **Why L is a valid region at M.** Every x in L is reachable from B (visited) and B from M (M leads back to B
  through L), so x is reachable from M; every x leads to B and B to M. L is strongly connected and, by the
  observation, entered only at M, so M dominates L.
- **Walk and partition.** The walk itself is unchanged: one walk from B, same cap 32 / 8, same visit order, no second
  walk; the rule is one extra pass over <= 8 nodes. Every member's `Seen::region` = H's index (the members join the
  entry, not the trigger). An outer walk reaching a rotated inner loop ends at its entry (a member of another
  region), as for any inner region.
- **The latch exception (human 2026-10-28, regions-rotated (b)).** The back-edge bit stops the walk because it marks
  an inner header. It is an address-order test, so a pre-header placed after its loop (S1 0x8000a7e -> 0x8000974)
  marks the loop's own entry. The walk therefore admits *one* block X with the bit as a tentative member when all of
  these hold:
  - X is owned (outside every callee context), in no region, and has a constant exit to the trigger B (X is a
    latch of B);
  - X is the first such block in visit order (a second one stops the walk, as today; counter `latches_several`).
  A tentative X does not count against the cap during the visit, and its exits are not followed. Only its edges to
  visited owned members are recorded, so the visited set without X is exactly the base walk's set.
- **After the visit** (one pass over <= 8 nodes, before the rotated rule):
  - *Explained inside:* if a visited owned member p of the loop (X included) has a constant exit to X with
    p.pc >= X.pc, X's bit may come from a cycle inside the loop. X is then a real inner header: it is dropped and
    the walk is the base walk. Counter `latch_inner`.
  - *Cap:* if the loop with X exceeds 32 / 8, X is dropped (`latch_cap`).
  - *Otherwise* X stays in L only if it is the single outside-entered member: the rotated rule heads the region at
    X (`latch_kept`). Its bit was set together with noting its predecessor, and no member explains it, so X is
    outside-entered by construction. If B or another member is outside-entered too, X is dropped and the result is
    the base walk's (`latch_cut`).
- **Consequences of the latch exception.** Late side entries cannot rise through X: X is kept only as the region's
  entry. Copies never qualify. A base region changes only when its trigger is entered solely from inside L + X; then
  X is the loop's dominator and the change is a rotation. The entry may carry the back-edge bit; it never attempts
  again (it is in a region), and `Seen::missed` is false for it. Order: if T2 attempts first, B2 is its latch
  candidate but explained inside (T2 -> B2, T2 above B2), so it is dropped and nothing forms; B2's later attempt
  admits T2 and heads the region at T2.
- **Count and back-edge bit.** The R count and the bit stay on B (the trigger; the missed-header test at B's install
  unchanged). No count is needed on H: H's own single is canceled at formation, so H stays interpreted and the
  region installs at H's dispatch (install on demand). Miss case: H's single already installed at B's R-th execution
  -> H is a compiled block -> the walk ends at H, no region; counted (with any other attempt that forms nothing after
  reaching a compiled block) as `entry_compiled`.
- **Several outside-entered members: cut** (status quo; no frequency data per predecessor to choose by). Counter
  `entries_several`.
- **Guarded returns.** Callee copies never qualify as M (their single serves other call sites) and stay exempt from
  the test; return sites are owned and follow the rule. L is computed over the walk's graph with call/return edges.
- **Late side entries (selector dropped from 3c, Q-R3).** An unobserved outside entry into a non-entry member later
  (B included) runs that member's linked single, which chains to H's cell = the region. Correct, one chained edge
  lost per such entry; still measured by the late-side-entry share.
- **Observation gaps (known limit).** A run start or a compiled predecessor records nothing. If a normal loop's B was
  entered only that way and one other member M has a recorded outside predecessor, the rule heads at M. Correct
  (B's outside entries chain via B's single into H), at worse cost. Fix if measured relevant: an `unobserved` bit set
  on a gap-entry within the first OBSERVED executions, counted as outside.
- **Rejected:** unrestricted absorption of every failed or blocked header (study variant Z: it copied a shared return
  tail and raised late side entries to 1.46 %); dominance computed by a full walk through bit blocks; keeping
  side-entered members with their singles linked (variant K: late side entries 2.3-3.5 %).

**Lockstep determinism.** Formation reads only main-thread state: the counts, back-edge bits and predecessor slots
(written on interpreted dispatches), and the cache.
- Which dispatches are interpreted depends on the install times. In lockstep these are a function of the guest
  program and the latency (hybrid.rs:27-32), so every lockstep run forms the same regions, and the gate's lockstep
  1024 cell is deterministic. A 3b test checks this: two lockstep runs, and a run with a deliberately slowed real
  worker, form identical regions.
- Free-running install times depend on worker speed, so regions can differ between runs, as installs do today.
  Results do not: regions on == off in every configuration (`EngineConfig::regions`).
- Tests use `workers = 0` and lockstep.

- **Budget inside a region.** It is an SSA value inside the region, but slow paths read it from the frame
  (`Slow::budget`, `runtime/frame.rs:49`; access time in `handler.rs:35-37`). So **each member still stores the
  budget at its entry** (the per-member store stays); only the load disappears. This was A-frame-in-registers' lesson:
  stores before slow calls cost more than chain loads save.
- **Saving per internal edge:** prologue, frame loads, epilogue, chain-cell load, tail jump and the budget load. That
  is ≈ 11-12 host instructions. Cap 32: 2 203 internal edges per S1 iteration ≈ 25 k Ir = **-10..-11 %** of the
  generated code. Cap 64: ≈ 33 k = -14 %.
- **Translation (worker).** One function per region instead of one per member saves the per-function constant and the
  per-member prologue, chain and exit CLIF (≈ 150 k Ir per merged member). It costs regalloc on loops (≈ 14 k per
  block parameter at member entries) and the selector entries. There are no never-executed members: the walk takes
  only translated blocks. All of this is worker work, on top of the members' singles (above).
- **Invariants:**
  - **Exact budget:** the per-member checks stay. `Budget` names the member (its prefix costs are in the region's
    side data).
  - **Code-write detection:** the region is registered under every member range. Members are translated blocks, so
    their pages already carry PAGE_CODE. Registering only the member ranges keeps invalidation exact.
  - **Invalidation:** a store into any member, or a member's job being canceled (including a hit on a baked page of
    its plan), cancels a queued region job or unlinks an installed region at H's cell. The member blocks are
    invalidated as today.
  - **Breakpoints:** `set_breakpoint` on a member PC invalidates the region, because internal edges bypass the cells.
    Breakpoint PCs are excluded when a region is formed. To avoid churn under a debugger (toggling and stepping), regions
    are not formed while a breakpoint is set.
  - **Machine bits:** baked loads of all members are indexed under the region.
  - **Chain contract:** the debug JIT runs CHAIN_CHECK on internal edges too.
  - **Statistics:** with `BlockStats::Exact`, internal edges count `chained`.
  - **Faults:** `ConstFault` and `Fault` exit words name the member.
  - **Reset:** the code cache survives reset (engine.md), and regions with it.
  - **Snapshot and restore:** the code cache is not part of a snapshot. Restore resets code as it does for blocks.
  - **IRQ latency:** unchanged. Events are taken at run boundaries, and the exact budget ends a run inside a region at
    the same boundary.
  - **Guard (3c).** At X's `Indirect(v)`: `icmp eq v, T` (T an immediate) + `brif` to T's member block; else the
    member's ordinary `indirect_exit(v)` (lower/chain.rs: entry-table chain, or return to the dispatcher). `v` is
    the value after `bx_write_pc`: EXC_RETURN keeps 0xFFxx_xxxx, and T is a linkable PC, so an EXC_RETURN never
    matches and leaves as `Exit::IndirectBranch` through the ordinary exit. An even LR (Arm state) calls
    `ArmStateBranch` before the exit, so the guard is never reached on that path.
  - **State on a guard miss is correct by construction:** guest registers stay in the register block (§3.5), so the
    miss is a single's exit; under step 4 the miss path stores every dirty flag (target unknown: all flags live-out).
  - **Stateless guards:** no shadow stack across runs; every return is checked. Reset, snapshot/restore, IRQs and
    exception return need nothing new.
  - **Copies: budget, faults, stats.** Copies keep the per-member budget store and check. A copy's exit words name
    its block's own cache index, so `Budget`/`ConstFault` decoding is unchanged and copies need no new tag. Guarded
    edges count `chained` with `BlockStats::Exact`; the debug JIT runs CHAIN_CHECK on them.
  - **Copies: invalidation and breakpoints (3d).** A store into a copy's range or `set_breakpoint` on a copy PC
    unlinks every region holding that copy (registered under the range); the callee's single is invalidated as today.
  - **Entry not the back-edge target (3c).** The region function's CLIF entry block jumps to H's member block (an
    entry block has no predecessors, so this preamble exists for every loop). Lowering must not assume the entry is
    the lowest PC, the bit carrier, or that the edge to H is backward in guest addresses (in a rotated loop B -> T is
    a fall-through). Entering at B instead would run the body before the loop test.
  - **Rotated loops: keyed by the entry (3d).** Each member, H included, stores the budget at entry and checks it.
    A store into or breakpoint at B unlinks the region at H's cell. The region job lives in H's Upgrade and cancels
    H's single (B's single runs and is installed meanwhile, chaining to H's unlinked cell). The rule reads only
    `Seen` (main-thread state), so lockstep regions stay a function of the program and the latency.
- **Prior art.** QEMU (and Unicorn and Renode's tlib, which derive from it) translate and chain per translation block
  (`goto_tb` direct jumps between TBs) and keep guest state in memory across TBs. Cross-block optimization comes from
  trace systems. Dynamo's NET (next-executing-tail) and HQEMU (QEMU TBs → hot traces re-optimized with LLVM on another
  thread) form **profile-triggered** regions and compile hot code twice. The redesign is of that family: it observes
  on interpreted dispatches, counts nothing in generated code, and recompiles only on the worker. The rejected rev 2
  R1 (static former) is in the history note above.
- **R3, traces / extended basic blocks:** only the cap-cut blocks gain (1.5 % of S1 entries). Not worth a mechanism.
- **Open for sign-off (step 3 redesign).** Q2, Q4 and Q5 of the proposal are decided (above). Q1 is decided as K = 1.
  - **Q-R1, region threshold R:** recommend R = 2 with the back-edge bit. 3b measures 2/3/4 and picks the smallest R
    that keeps the forming cost ≤ 0.5 % of S4 main.
  - **Q-R2, worker bound:** recommend no hard worker criterion. Report the worker Ir (3b estimate, 3e measured), and
    let the lockstep main-thread criteria (S4 main ≤ +1 %) catch delayed installs. The decision criterion is
    main-thread cost.
  - **Q-R3, late side entries under K = 1:** member singles exist anyway. Recommend keeping the selector as decided,
    but drop it from 3c (late side entries then use the linked member single, which chains back to H's region) if 3b
    shows late side entries < 0.1 % of block entries on S1, matmult and crc32.

### 3.4 Lazy flags (A-lazy-flags; A-flag-lowering part 1)
- **LF1, region-local lazy flags (recommended, after R1):**
  - Flags are SSA values across internal edges. A flag write that the next member overwrites before reading is not
    stored.
  - Dirty flags are stored on every path that leaves compiled code: region exits, each member's budget-fail exit, the
    tail-less Stop's cold block (fault or stop), and before every helper call. Helpers are core methods and read the
    register block (core-machine.md §4 step 2).
  - This relies on the slow-path contract (§7, open question 2): non-helper slow paths (MMIO, including the core
    window) do not read or write guest registers or flags. The contract holds today but is not enforced. Step 4 adds
    a debug-JIT check and the rule text.
  - Bound: 6 821 dead flag writes per S1 iteration at cap 32. At ≈ 1.6-1.9 host instructions per write that is
    **-4.6..-5.4 %** of the generated code (-7.5 % at cap 64).
- **LF2, flags in tail-call arguments across chained blocks:** not recommended.
  - It needs 3 argument registers.
  - It adds stores on every block's early exits and in the unlinked stub, which costs translation in every block.
  - A-frame-in-registers measured the cheapest form of this pattern (one value, the budget): s1/s4 gate +10 % Ir and
    no cycle gain. Stores at exits and slow calls outweigh the saved loads.
- **LF3, QEMU-style lazy operands:** not recommended. Thumb's partial flag updates need several records, and QEMU
  itself does not use cc_op for ARM (2026-10-21 review, finding 2).
- **N/Z in one 64-bit slot:** failed (FAILED_APPROACHES 2026-10-27). Under LF1, N/Z are stored only on exit paths.
  Close it and keep `nf`/`zf`.

### 3.5 Candidate 9: guest registers and flags in host registers
- **Across chained blocks: not feasible.**
  - Cranelift 0.136.3 x64 `Tail` passes 6 integer arguments in registers (`rdi, rsi, rdx, rcx, r8, r9`,
    `isa/x64/abi.rs` `get_intreg_for_arg`). Further arguments go to the stack, which is memory traffic again.
  - Frame and exit word take 2. The remaining 4 hold neither a loop's guest registers nor the flags.
  - Every block would need stores on all of its early exits.
  - The one-value version (A-frame-in-registers, budget) has been measured and dropped (gate +10 %).
- **Inside regions (rev 1 step 4): dropped** per the review. The bound is about -3 % of S1 generated code. The costs
  are block parameters for every promoted register live around a loop (≈ 14 k Ir each) and cold write-back stores. The
  block-local version cost +1.06 % S1 for 5.4 % of the flag writes (FAILED_APPROACHES 2026-10-27).

### 3.6 A-frame-in-registers (measured, dropped)
The budget-only variant gave no main-thread cycle gain in any cell and s1/s4 gate Ir +10 %
(specs/archive/reviews/2026-10-28-frame-in-registers.md). Consequences for this design:
- Regions keep the budget in the frame at member entries (slow paths read it there).
- The gain per internal edge is ≈ 11-12 host instructions (no FiR overlap).
- LF2 and candidate 9 across chained blocks are closed with this result as the rationale.

## 4. How the steps interact
| | suffix interp (1) | tail-less Stop (2) | loop regions (3) | region lazy flags (4) |
|---|---|---|---|---|
| suffix interp | – | **overlap on the S1 gate**: both cut translation Ir; tail-less is re-derived on the smaller base | independent (suffix blocks are never region headers: no forming at run starts) | independent |
| tail-less Stop | | – | **enables**: one cold exit per site, where regions write back their SSA state | composes: the same cold block stores dirty flags |
| loop regions | | | – | **required** by 4 |

Related items:
- A-clif-size E2 (tails without carried parameters) is subsumed by step 2.
- E1 (no reload) is the pinned register block item. It composes with step 2 and is not counted in step 2's gain.
- A-mem-lookup 2(b) stays dropped.
- The "entry" class of steady translations (tail sharing or tier-up by count) is a separate item.

## 5. Recommended sequence, expected gains and costs
The gains are estimates per iteration against main `df6c5e8`, each applied after the steps before it. The ranges
cover the per-edge and per-write uncertainty. "Gate" means `jit` 10/40; "hybrid main" means the main thread at steady
state.

**Base after step 1** (from the prototype):
- S1 gate 980 k Ir/iter: translation ≈ 0.72 M, generated code 235 k (24 %).
- S1 steady `jit` 570 k: translation ≈ 0.31 M, generated code 238 k (42 %).
- S1 hybrid main 282 k (unchanged).

| step | S1 gate | S1 jit 800/1200 | S1 hybrid main | S2 | S3 | S4 gate | S4 hybrid main / worker |
|---|---|---|---|---|---|---|---|
| 1 suffix interp | **-27.7 %** (measured, prototype) | **-21.8 %** (measured) | ±0 | ±0 | ±0 | ±0 | ±0 / ±0 (S1 worker ≈ -34 %) |
| 2 tail-less Stop | -6..-10 % (**done: -7.73 %**) | -4..-8 % | ±0 | ±0 (-0.6 %) | ±0 (M2a base: -0.8..-1.0 %, §6) | **-6..-12 %** (**done: -6.25 %**) | ±0 / -6..-12 % (done: :main +0.09 %) |
| 3 loop regions, cap 32 (redesign, §3.3) | no regions in `compile_first`: ±0 | – | **s1_coremark -5..-10 %** | -0.1 % | 0 | ±0 | +0.1..+0.5 % (former) / worker +15..+25 % (members twice, est.) |
| 4 region lazy flags | -1..-2 % | -2..-3 % | **-4..-6 %** | -0.05 % | 0 | 0 | 0 |

**Costs per step.**
- **Step 1:** a `SUFFIX` length code, a "PC inside a cached block" query, and the run-end change after a budget-ending
  prefix. Small; it follows the A-jit-prefix-interp pattern.
- **Step 2:**
  - Changes: an interpreter entry point that resumes at an op, a frame spill area, a `Resume` exit reason, and
    `lower/stop.rs` replaced. Programs are kept (hybrid: memory; jit: +0.7 % translation, or kept guest bytes).
  - Invariants: stop semantics (the interpreter is the existing implementation); a store into the running block (the
    old code is kept).
- **Step 3 (redesign, draft for human sign-off 2026-10-30; the former step 3a, K = 2, is dropped):**
  - Expected (proposal): s1_coremark -5..-10 %, s5_matmult_int -5..-13 %, s5_crc32 -8..-20 %, huffbench
    -1..-5 %, nbody 0..-2 %, S4 main +0.1..+0.5 %. A region's compile is -5..-10 % against its members' singles, but it
    comes on top of them (the worker compiles a member twice). Step 4 adds -4..-6 % on S1 later.
  - Changes: the observation in the interpreted arm, the former in `hybrid`, multi-range registry entries,
    member-tagged exit words, the selector, region jobs on the worker, and `EngineConfig::regions` for on/off
    equivalence tests.
  - Memory: more code (regions, plus member singles that become garbage), and the member IR held until the region is
    compiled.
  - Invariants: §3.3. The IR trust boundary is unchanged: regions are a lowering construct over well-formed member
    blocks, and the IR keeps forward-only branches.
  - Steps, each ≤ ~800 lines with tests:
    - **3b, observation + former, stats only (~600).** Back-edge bit and predecessor slots; the former at count == R
      only counts (no region jobs). Synthetic-graph tests: nesting, cut, cap, untranslated end, partition, breakpoint
      exclusion, `region_decodes` == 0. Lockstep determinism test (§3.3).
      3b update (human 2026-10-28; guarded returns, rotated loops, latch exception): Node gains `indirect` and
      `end`; return-site context in the walk; pairing check; copies exempt from region marking and cut; call
      back-edge exemption; the rotated-loop rule (members join the entry); the latch exception. Counters
      `guarded_edges`, `copies`, `calls_compiled`, `calls_unconfirmed`, `calls_depth`, `calls_recursive`, `rotated`,
      `entries_several`, `entry_compiled`, `latch_kept`/`_inner`/`_cap`/`_cut`, `latches_several`. Synthetic-graph
      tests: confirmed pair, unconfirmed (T compiled, X not in T's slots), indirect exits outside a call not followed,
      shared callee copied per call site, recursion and depth end the walk, lower callee with the back-edge bit;
      rotated 2-block and 3-block loops, T with "many", outside entries at B and T (cut), two non-B outside-entered
      members (cut), H compiled (`entry_compiled`); the S1 loop-2 shape (latch kept; trigger T first: `latch_inner`),
      self-loop and explained latches dropped, B outside-entered too (`latch_cut`, equals the base walk), the cap
      with the latch (`latch_cap`), a bit block inside a callee copy not admitted, two latch candidates. Engine
      tests: a calling loop (guarded edge), a rotated loop (members join the entry; a late side entry runs the
      member's single), lockstep determinism over nested, rotated and calling loops. Re-run CHECKPOINT (§6).
      **CHECKPOINT** on S1, s5_matmult_int, s5_crc32 and S4, for R ∈ {2, 3, 4}: internal-edge share, forming Ir on
      the main thread, missed headers, late side entries, outer-edge share (absorption trigger), and the estimated
      worker double compile (the sum of member single compile Ir).
    - **3c, region lowering with selector (~800).** Thumb-level on/off differential, budget split at every cycle,
      faults name their member, selector entry per member, mutation tests.
    - **3d, hybrid integration (~700).** The region job holds the member jobs and replaces H's job, lockstep schedule
      L × members, install at H, member cells unlinked, selector side entries through the dispatcher, invalidation by
      a store into a member, breakpoints, lockstep determinism. Add-only board equivalence file. Worker double compile
      measured.
    - **3e, measurement + default-on (~200 + review doc).** The go criterion (§6), worker cost, the engine.md and
      tiered-execution.md texts (§7), and §3.3 finalized.
- **Step 4 (A-region-flags):** cross-member flag liveness in `plan.rs`, write-back sets per exit, the slow-path
  contract with its debug check. It depends on step 3e's go (regions on by default) and builds on the 3c region
  lowering. It also covers the selector entries: dirty flags are stored on every exit, so an entry through the
  selector starts with the flags in the frame. If step 3 is dropped by its drop rules, step 4 goes cross-chain or
  closes.
- **Determinism:** formation depends only on main-thread counts and observations (§3.3). Lockstep forms the same
  regions in every run. Free-running may form different ones, but results equal regions-off in every configuration.
  `compile_first` forms none.

**Order rationale.**
- Step 1 is small, measured, and removes most of what dominates the S1 gate.
- Step 2 cuts what remains of the translation and gives every slow-call site the single cold exit that steps 3-4 use.
- Steps 3-4 are the runtime levers for the hybrid main thread.
- **All runtime gains so far come from S1 alone.** Step 3's go therefore requires a second workload: s5_matmult_int,
  with s5_crc32 confirming (§6). Step 4 and any cap above 32 wait for that go.

## 6. Go/no-go measurement per step
- **Step 0 (measurement only):**
  - (a) Stop-tail CLIF by rest kind (register-only, or further accesses or helpers), carried values per site, and
    `Program` size per block.
  - (b) A static former prototype with pre-filter on S1, S4 and the hybrid S4 image: regions, members never executed,
    pre-filter hit rate, decode-ahead Ir on the hybrid main thread, side entries.
  - (c) The compile cost of a region against the sum of its members' single translations (ablation style; regalloc
    scaling on loops).
- **Step 1:**
  - Go if the S1 gate is ≤ -20 % and S1 steady ≤ -15 % (callgrind, gate profile).
  - S2/S3/S4 must stay within ±0.5 %, and the equivalence and split-at-every-cycle tests must be unchanged.
  - A later jump to a suffix PC must get a compiled block (test). A mutation (suffix under the whole key) must fail it.
- **Step 2:**
  - Go if the S4 gate is ≤ -5 % and the S1 gate ≤ -5 % (on step 1's base), with S2/S3 within ±0.5 %.
  - A mutation of the resume (wrong slot, `stop` not set) must fail a Thumb-level test.
  - Report the non-inert Stops per workload.
  - **Status (A-tailless-stop attempt 1, 2026-10-28): no-go, a design question.** Implemented as decided (T2
    everywhere, the last-instruction rule, spill into the interpreter's value slots, `Resume` word, interpreter
    resume; `hybrid` keeps the program, `jit` builds it for blocks with a `Resume` exit: kept guest bytes need an
    `Env` seam change, escalated). Gate perf on main's base (step 1 not merged): S1 -4.6 %, S4 -3.4 %, S2 -0.4 %,
    S3 ±0.1 %. Callgrind, S1 10 iterations: base 498.4 M, T2 465.8 M, T2 without its spill stores (step 0's
    ablation, not correct) 425.8 M: the spill stores (S1: 564 sites, 3.0 values per site, max 10) cost 40 M,
    8 % of the run (regalloc +25 M), which step 0 did not measure. Mutations: both fail the Thumb-level tests.
    Non-inert Stops: 0 in S1-S5.
  - **Status (A-tailless-stop attempt 2, 2026-10-28): done (go).** The human decided (tailless-final (a)) to take
    fc4e663 + `#[repr(u8)]` on `Step` and to accept S4.compile at -4.83 % against the ≤ -5 % rule. The finalize
    step then met the rule. Attempt 2 spills only the values the interpreter cannot re-read: registers the block
    has not written, constants and pure ops of them are recomputed at the resume (`Resume::reread`), tracked
    incrementally in the lowering. The finalize step adds that the stopping slow op's own result is never
    spilled: the interpreter takes it from the frame's value field (`Program::complete`). The spill area is
    sized to the installed code (`Runtime::reserve_spill`). A fixed area of `MAX_VALUES` slots cost 0.5 M Ir of
    zeroing per runtime (s4_startup:main +3.6 %). `Resume` is handled in the decoder's non-reason branch, and
    the interpreter entries keep two arguments.
    - Callgrind, gate 10/40, against main 7e0956e: S1 compile-first -7.73 % (go), S4.compile -6.25 % (go). Perf
      gate (production, main b7160c0): dispatch/unchained_flash -3.55 %, interpreted/direct_flash -3.06 %,
      S1 :main +0.38 %, S1_steady :main +0.26 %, S2 :main -0.55/-0.60 %, s4_startup:main +0.09 %, and
      fast_path_load/loop_with_32_loads code_bytes -4.10 %. The fc4e663 + repr study had -5.73 % / -4.83 %
      against 36270f2, with the result spilled and a fixed spill area.
    - S3 :main: on the base with A-event-array-count the timer and multitimer rows were +1.24..+1.36 %, through
      LLVM inlining in sim-machine (`MachineHost::with_env` for `core_call` out of line). The human accepted that
      miss (tailless-s3 (a), 2026-10-28). On the M2a base S3 :main is -0.81..-0.99 %.
    - Repr finding (ops/archive/2026-10-28-tailless-e1-check.md): without an explicit tag, `Step<u32>` is
      niche-encoded in `Exit`'s tag. `drive` then decodes the niche after a stack round trip, and fc4e663 alone cost
      the dispatch rows +2.4/+2.2 %. `#[repr(u8)]` gives one jump table (-10 Ir per dispatch). A `Step::Resume`
      variant (e1) gets the same gain in the bench's `Step<u32>` only by accident, costs S1 :main +1.3 % on
      `Step<Fault>`, and leaves an arm that is never taken.
    - Mutations (wrong spill slot, `stop` not set at the resume, a wrong slow result completed at the resume) each
      fail a sim-machine Thumb-level test. The last one is caught by an LDR and an LDM from a test-device register
      whose read has an effect, so the load ends the block.
    - Non-inert Stops (`Stats::resumes`, set-up + 10 iterations, gate config and production): 0 in all 18 perf
      workloads (S1, S1_steady, S2 ×2, S3 ×6, S4, S4.compile, S5 ×6).
- **Step 3 (redesign, draft for human sign-off 2026-10-30):**
  - Go, at 3e (perf gate, production + lockstep 1024, against `:main`), when all of these hold:
    - s1_coremark ≤ -5 %, s5_matmult_int ≤ -3 %, s5_crc32 ≤ -3 %.
    - huffbench and nbody ≤ +0.5 %; S2 and S3 within ±0.5 %.
    - s4_startup:main ≤ +1 %, and s4_startup.compile ±0 (no regions in `compile_first`).
    - `./x bench` paired main-thread cycles ≤ -3 % on S1 and matmult.
    - Regions on equal regions off in every configuration.
  - Asserted: the main thread never compiles (production, one worker), and the former decodes nothing
    (`region_decodes` == 0).
  - Reported, no hard bound (Q-R2): worker Ir per workload, i.e. the members compiled twice (single, then region),
    estimated in 3b and measured in 3e.
  - Drop rules (from the proposal). If any of these hits, step 4 goes cross-chain or closes:
    - At 3b: internal-edge share < 30 % (S1) or < 40 % (matmult, crc32), or forming > 0.5 % of S4 main. Evaluated
      on the re-run with guarded returns (D = 1), rotated loops and the latch exception (human 2026-10-28). Go for
      that update: S1 internal share >= 60 % at D = 1; matmult >= 92.5 %, crc32 >= 99.7 %, S4 >= 44.7 %; late side
      entries < 0.1 % on S1, matmult, crc32 and S4; S4 forming <= 0.5 %; missed headers not up.
    - Absorption: the > 15 % outer-edge trigger is evaluated on the guarded re-run, not on the 35.2 %; it is not
      part of 3c.
    - After 3d: S1 steady and matmult both above -3 %, or no paired bench gain.
- **Step 4:**
  - Go if S1 generated code is ≤ -3 % beyond step 3 and translation per region ≤ +10 %.
  - Liveness (§3.4 LF1) runs over the region CFG including guarded edges; flags a callee writes and the return site
    overwrites before reading are dead (AAPCS does not preserve flags). The bound "6 821 dead writes per S1
    iteration" is re-measured on guarded regions at 3e.
  - Mutating one write-back point must fail a Thumb-level test that reads flags after an early exit (IRQ stacking,
    budget split, fault, debugger halt).
  - The slow-path contract debug check must be green on all suites.

## 7. Proposed changes to the architecture docs (text, not applied)
**engine.md, after "Shortened prefixes are interpreted in every mode"**, new bullet:
> - **Run-start suffix blocks are interpreted in every mode (A-suffix-interp; measurement
>   specs/archive/reviews/2026-10-29-steady-translations.md):** after a block or prefix run that uses up the budget, the
>   dispatcher ends the run at the next PC without dispatching. A run's first block whose start lies strictly inside a
>   cached whole block and that has no whole block of its own is built as an interpreter program under its own key
>   (length `SUFFIX`, inside the 4-byte length's payload range) and is neither compiled nor queued. A later jump to the
>   same PC builds the normal whole block. Why: a run that ends mid-block restarts there, and in S1 these restarts were
>   70 % of the steady translations (each ≈ 1.1 M Ir for a few instructions per use); prototype: S1 gate -27.7 %,
>   S1 steady -21.8 %.

**engine.md, "Cheaper blocks"**, replace the last sentence ("A slow path's `Stop` continues in a copy ..."):
> A slow path's status other than continue leaves the block through the site's one cold block, which stores the values
> the rest of the instruction needs (and any state the block keeps in SSA) into the frame's spill area and returns
> `Resume(op)`. On a fault the dispatcher exits at the instruction; on a stop it resumes the block's interpreter program
> at the next op with the spilled values, every later access of the instruction on the slow path, and exits `Stop` at
> the next instruction boundary (tail-less Stop, replaces stop tails). The `hybrid` mode keeps a block's program at
> install; the `jit` mode keeps it (or the block's guest bytes, to rebuild it) for blocks with a non-inert site.

**engine.md, new section "Loop regions" (after "Block chaining")**:
> (Step 3 redesign, draft for human sign-off 2026-10-30; final text in 3e.) The dispatcher observes interpreted
> dispatches of whole blocks: a back-edge bit and up to two predecessors (or "many"). A block whose R-th interpreted
> execution (R = 2) comes with the back-edge bit set, at the default entry state, at no breakpoint and with no debugger
> attached, forms a region on the main thread from already translated blocks only. The region holds the natural loop
> of constant direct exits, within 32 guest instructions and 8 members. Members observed with an outside predecessor
> are cut, and so are members of other regions and other loop headers (inner loops first). The worker compiles it as
> one function; the main thread never compiles; the worker compiles a member twice (single, then region). The region
> replaces the header's job, is installed on demand at the header's dispatch and linked at its cell, and the members'
> cells are unlinked. A later entry into a member goes through the dispatcher into the region's entry selector.
> Members keep their budget checks and store the budget in the frame at their entry; internal direct edges are jumps
> (checked by the debug JIT's chain check). `compile_first` forms no regions. In lockstep, formation is a function of
> the guest program and the latency. A region is registered under every member's range; a code write, a breakpoint or
> a machine-bit change on any member invalidates it. `EngineConfig::regions` switches regions off for equivalence
> tests.

**core-machine.md §4 step 2**, add the rule:
> Only helpers read or write the guest register block during a run; slow paths of memory accesses (peripheral windows
> and the core's own window alike) do not. The debug JIT mode checks it: it compares the register block before and
> after every non-helper slow path and reports a change as a `JitError`.

**jit-memory.md §7:**
- Replace the stop-tail sentences of the chaining bullet with the tail-less text.
- Frame: add "a spill area (values of an instruction left by a slow path, region state)".
- Exit words: add "`Resume(op)`; in regions the member in the payload of `Budget`, `ConstFault`, `Fault`".
- Translation cache: add "length `SUFFIX` (run-start suffix blocks, interpreted); a region is one cache entry with the
  side data of its members".

**tiered-execution.md, "Hybrid":**
> Suffix blocks are never queued. A loop header that forms a region (§3.3, at its R-th interpreted execution) has its
> own job replaced by the region job. The region job holds its members' jobs (IR and plans; no new decode). In
> lockstep it is scheduled for L × members dispatches. It is installed on demand at the header's dispatch; members
> keep their singles until then. The program of an installed block is kept (tail-less Stop).

**FAILED_APPROACHES.md** (when closed): add candidate 9 across chained blocks, cross-chain lazy flags (rationale:
A-frame-in-registers +10 % gate), QEMU lazy operands, and register promotion inside regions. N/Z in one slot is already
listed.

## 8. Open questions for the human, with the design reviewer's view
1. **Gate vs hybrid metric for steps that trade translation for runtime.** *Reviewer:* do not trade gate regressions.
   Fix the suffix translations first (step 1), then add a steady S1 workload (e.g. 800/1200) to the gate so runtime
   gains become visible.
2. **Slow-path contract** ("only helpers read or write guest registers and flags"). *Reviewer:* yes. It holds today but
   is unenforced, so add the core-machine.md rule (§7) and the debug-JIT check.
3. **Region cap.** *Reviewer:* 32 first (S1 44 % of entries). Consider 64 only after validation on a second workload.
4. **Programs for the tail-less Stop.** *Reviewer:* do the tail-less Stop everywhere (no T2' mini-tails). In `hybrid`,
   keep the program that already exists; in `jit`, choose between building it (+0.7 %) and keeping guest bytes after
   step 0 (a).
5. **Close candidate 9 across chained blocks, LF2, LF3, N/Z in one slot?** *Reviewer:* close all four, with the
   A-frame-in-registers result as rationale.
6. **Register promotion inside regions?** *Reviewer:* drop it now (applied in this draft).
7. **Slice-end suffix blocks:** measured (§2.2) and made step 1. Remaining human decision: queue A-suffix-interp as
   specified in §3.1, using the dispatcher-side variant rather than the prototype.

## 9. Method, reproduction, limits
- **Profiles (rev 1):**
  - `./x profile machine/s1_coremark machine/s4_startup --config compile-first` (the gate's config then, `jit`, 10/40).
  - `./x profile machine/s1_coremark --iters 800,1200 [--config production]` (then `--mode hybrid`).
  - The reports are in `specs/archive/reviews/2026-10-28-jit-joint-tools/profile-*.txt`.
- **Edge profile:**
  - `git apply specs/archive/reviews/2026-10-28-jit-joint-tools/scratch.patch`
  - `./x env cargo build --profile gate -p sim-board-stm32u585 --example machine_perf_runner`
  - `./x env bash specs/archive/reviews/2026-10-28-jit-joint-tools/jj.sh` (output: `jj2.out`; S3-dma from the first run: 89.7
    stops/iter, 0 non-inert, no regions).
- **Suffix numbers:** from specs/archive/reviews/2026-10-29-steady-translations.md (prototype `proto-interpret-late.patch`).
- **Limits:**
  - The region simulation uses executed blocks only. A static former also takes in never-executed members; their
    cost is step 0 (b, c).
  - Liveness is one step, so forwardable loads are underestimated.
  - The per-edge and per-write savings are scaled from the code-expansion attribution (±30 %).
  - Steps 2-4 gains are re-derived arithmetically on the step-1 base, not measured.
  - Hybrid callgrind counts are one run each.
  - All runtime evidence is from S1.

## 10. Invariants not enforced by types
- **A region's entry has a job when the region is adopted** (`Cache::adopt`, `expect` on `Body::upgrade_mut`;
  A-loop-regions 3d). The former's walk finds every block of the region as an interpreted whole block with a job
  (`Cache::node`), and the region carries what the job needs of each (its `Unit`, `former::RegionBlock`), so the
  engine looks nothing up again. Only the entry's body is looked up a second time, by index, to replace its job:
  the walk borrows the cache mutably (`Lookup::at` goes through the dispatch lookup, which takes `&mut self`), and
  the region's install mutates the cache, so the region cannot hold a reference to the entry's `Upgrade`. Nothing
  runs between the walk and the adoption (both in `Engine::after_interpret`, no translation, no invalidation), so
  the body cannot have changed.
