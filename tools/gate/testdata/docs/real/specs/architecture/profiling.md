# Profiling mode for model authors and the framework (A-profiling-mode, v1.1)

Status: **rev 2, signed off (human 2026-10-28)**. Content, measurement, zero-cost rule, output, viewer, CLI and
library API were decided by the human on 2026-10-27/28 (ops/journal.jsonl); this note designs them and does not
re-open them. Rev 2 applies the design review (ops/archive/2026-10-28-profiling-design-review.md, B1-B2, I1-I9,
m1-m12) and the human decisions of 2026-10-28 (§15). File:line references are at `origin/main` a6a812c (after
jit-config step 2). The internal callgrind tool `./x profile` (specs/process/benchmarking.md:260-286) stays as it is.
§3, §4 "Reasons", §6 "Threads" and §11 step 3a were brought up to `origin/main` c5cf9751 on 2026-10-30 (memory-access
M1-M7 and profiling 2a-2c as built; code is named by item, line numbers only where they help). The step 3a
amendment (§3.5) is **proposed, needs the human's sign-off**; until then the signed-off text it replaces is the
2026-10-28 one in git history.

## 1. Goals and non-goals
- **Audience:** model authors (their models) and us (the framework). A model author's profile must show us where
  the framework is slow. It ships to end users: a CLI flag and a library API, not only `./x`.
- **Content:** A overview, B guest axis, C models, D memory, E context, F memory accesses (§2).
- **Method:** counters, host cycle-counter timers at boundaries, and an *estimated* host time for JIT code. No
  sampling.
- **Zero cost when off:** one generic implementation, instantiated for `NoopHooks` (today's machine code) and
  `RecordingHooks` (§3.1). Start and stop are allowed between runs.
- **Output:** one gzipped pprof file. The viewer is text only: `sim profile show`.
- **Non-goals:** guest cycles per function (firmware developers use gdb), guest call stacks, timelines, memory
  over time, a TUI, SVG, a bundled browser viewer, an anonymize switch. The pprof file opens in speedscope or
  `go tool pprof`; we document this but do not ship it.

## 2. Content A-F and where each figure comes from
Today's counters are `Stats` (crates/sim-engine/src/jit.rs:184-205) and `Counters`
(crates/sim-machine/src/system.rs:74-83), printed by `--stats` (crates/sim-board/src/cli.rs:232).
"T" marks a boundary timer (§3.2), "C" a counter. Every T and C exists only in the `RecordingHooks` instantiation.

| Figure | Source (code location) |
|---|---|
| **A** real-time factor | emulated time `Machine::now` / host wall time between `start` and `stop` (or `write`); also shown without idle |
| A guest code: interp | T around `hybrid::interpret` (hybrid.rs:422-439, `#[cold]`), keyed by block start PC |
| A guest code: JIT | T for the inclusive `Engine::run` (jit.rs:470-478) minus the timed children; split per block by the estimate (§3.4) |
| A translation | T around `Engine::translate` (jit.rs:658, `#[cold]`) and `install_ready` (jit.rs:620-633). With `workers = 0` the main thread compiles inside `install_ready` (`Background::collect`, hybrid.rs:384-389): that time is translation, labeled `background` |
| A MMIO path | T at `RunEnv::access` (executor.rs:285-320), minus its model children (§4) |
| A helpers | T around `RunEnv::helper` (executor.rs:381-400), keyed by helper id (m6: timed, not left in the JIT estimate) |
| A models | T around each instance handler (C row) |
| A timers/agenda | T around `System::fire_next` (system.rs:519-541) and `System::plan` (system.rs:847), minus model children |
| A NVIC | T around `core_event` (executor.rs:101-109: `on_event`, exception entry and return) and around deliveries into the core's `irq` input |
| A reconcile | T around `System::instant` (system.rs:368-382), minus fire_next and the model children |
| A idle | T around `Plan::Halted` and `Plan::HostInput` (executor.rs:195-196: halted core, GDB and host-input waits; m5) |
| A other | wall time minus all of the above |
| A engine state | `Stats::{blocks, interpreted, translations, flushes}`. Worker busy: host ticks (injected clock) around `compile(&job)` in `work` (hybrid.rs) for jobs of profiling translations, one total over the `Pool` threads; jobs = `Engine::compile_jobs` (§3.5 point 7) |
| **B** host time per guest function / PC | every T and estimate above has a root (§3.3): a guest PC, `guest:(time)` or `idle` |
| B MMIO per register × PC | C+T on the MMIO path. Register name `RegDesc::name` (crates/sim-periph/src/regs/desc.rs:53-55) via the decoded `Access::index` (regs/block.rs:39-50), copied once at build into `MachineNames` (from `MappedMemory::descs` of the constructed instance; no per-access lookup, no public name method on `MappedMemory` or `Instance`). The count is the `Counters::mmio` definition: admitted accesses only (host.rs:884-890; m9) |
| B IRQs per line | C+T at `core_event`, keyed by the exception entered or returned from (§3.3) |
| **C** model handlers | register read/write (`InstanceOf::read`/`write`, crates/sim-periph/src/instance.rs:538, 570; routed 589, 611), input (`deliver`, :202), timer callback (`fire_timer`, :223). Model name = slot path (`Machine::names`, machine.rs:31) |
| C timers per model | callbacks fired per model at `fire_next` (machine side). Per-timer schedule/restart counts: §15 Q1 |
| C reconcile | rounds per instant: loop count of `settle` (system.rs:384-405, limit `ROUND_LIMIT` :29). Outputs that keep changing: commits per (slot, port) in `commit_slot` (system.rs:474-505) |
| **D** memory | guest images: regions (runtime/memory.rs:286). Page tables: their entry arrays. Translated code: live block sizes (cache.rs:171) plus `Cache::garbage` (cache.rs:425). Interpreter programs: `Program::size` (interp.rs:407). Block cache: entries × entry size. Per-model state: a new `Instance::state_bytes` (`size_of::<M>()`, shallow). Workers: queue and job IR |
| **E** context | crate version and git commit (build script), `EngineConfig` (jit.rs:136-156), host CPU model and core count, firmware name, size and build-id (or SHA-256), emulated run time, models and their slots |
| **F** fast vs slow per access type | slow loads/stores at `Handler::load`/`store` (handler.rs, today's `slow_loads`/`slow_stores`). Fast ones: counters of profiling translations and programs, loads and stores per block (§3.4, §3.5; no ram/flash split, §3.5 F1). Fetch: at translation, host-memory fetches vs `fetch_through` (executor.rs; `machine_sees`, runtime/memory.rs); in no step yet (§3.5 F2) |
| F why it left the fast path | each side books what it handles: the engine what `Handler` serves itself (page crossing, code page); the machine every access it receives, once (`mmio`, `unmapped`, `readonly`, `tap` (the Watch), `grant` (a deferred writer), `stack` (any other element)). Only in the profiled hooks (§3.5 point 6) |
| F time per slow-path layer | not split: the generic path is one plain `mmio` frame with its register key, like the routed path (human 2026-10-29 (iii)); a per-layer split (lookup `route_of`, middleware `chain`, the Watch, gate `admit`, policy, model `dispatch`) only if needed later. The routed path has one model frame (decision b) |

## 3. Measurement design
### 3.1 Zero cost: one generic implementation (decision a)
- **Why not runtime checks (B1, B2).** An `if let Some(p)` is 2-3 host Ir. One steady S3-timer interrupt passes
  about 60-70 check sites (10 instants, 10 plans, 5 core events, 4 runs, deliveries, `fire_next`, `commit_slot`,
  settle rounds, handlers): 150-200 Ir of 20-35 k, i.e. 0.4-1 %. `hybrid::interpret` alone would cost 0.1-1.5 % on
  `interpreted/*`. A check per routed access is 2/648.5 = 0.31 % on S2-const (mmio-fuse.md §12, m1). Switching the
  route cache off while profiling (rev 1) would measure the profiler instead of `RouteCache::find` and change run
  exits (`ends_block` vs the routed block-end rule, system.rs:633-645, 821-836). Both are dropped everywhere.
- **Engine side (as built in 2a).** `sim_engine::Env` (env.rs:178) has the default-empty hook
  `probe(&mut self, EngineProbe)` (env.rs:202): `Open`/`Close` of an `EngineFrame` (`Interpret`, `Translate`,
  `Install`, each with the block's start PC). Helper frames are the machine's (`RunEnv::helper`). `Engine::run`/`step`
  are generic over `V: Env`, so no new parameter is needed. sim-engine does not depend on sim-profile.
  `Env::PROFILED` does not exist yet: 3a-1 adds it (`const PROFILED: bool = false`, §3.5 point 1), and 3a-2/3a-3 add
  the probes `EngineProbe::At { pc }` and `EngineProbe::Served { pc, store, code }` (§3.5 points 5, 6).
- **Machine side (as built in 2a-2c).** `trait ProfileHooks` (profiling.rs) with two uninhabited markers: `NoopHooks`
  (every method empty) and `RecordingHooks` (works on the system's `Frames`; the `Option` behind it is only looked at
  in the profiled instantiation). The hooks are `open`, `open_at`, `open_with`, `close`, `close_counted`, `pc`,
  `engine`, `event_begin`, `event_end`; there is no `PROFILED` constant yet (3a-1 adds one, §3.5 point 1).
  `RunEnv<'_, C, P: ProfileHooks>` (executor.rs) forwards `Env::probe` to `P::engine`. Generic over `P` today:
  `EngineExecutor::{slice_with, core_event, execute, instant, idle}`, `RunEnv`, `System::{cpu_access,
  generic_access}` and `routed` (system.rs). The layer chain, `MachineHost::{chain, dynamic}` and `ChainTail` are gone
  (memory-access.md, M1-M7). The settle chain, timers and deliveries are not generic over `P` yet (step 4).
- **Where `P` is chosen.** In `EngineExecutor::slice` (executor.rs): `if sys.profiling()` →
  `slice_with::<RecordingHooks>` else `slice_with::<NoopHooks>`. That is one check per slice (per run, instant or core
  event), between runs; `execute` then builds `RunEnv<'_, C, P>`. `start`/`stop` take `&mut Machine`, so they act at
  the next slice.
- **Translation variant (3a-1, §3.5 point 1).** Whether the run is profiled is part of what `Engine::start`
  compares with the cached code (`Engine::translation` holds it next to the configuration): the first run after a
  profiler `start` or `stop` flushes the code cache, as a configuration change does (the counts are folded at the next `sync_generation`, §3.4). A
  profiling translation's plan carries its counter slot; that slot is the job's flag, so a compile worker builds the
  profiling variant from the job alone (`compile_fn` gets no new parameter). The flush counts in `Stats::flushes`.
- **Cost.** `NoopHooks` code is today's machine code: no check in any run, instant or access. The only new
  main-thread costs when off are the per-slice branch (step 2a's perf figure, §15 Q2; it stayed in
  `EngineExecutor::slice`) and, from 3a-1, one compare of a flag per run in `Engine::start` (§3.5 point 1). The `RecordingHooks` copy
  costs binary size and compile time (§13). Pool workers time a job only if its plan carries a slot: one branch per
  compile job, off the main thread.
- **Amendment (human 2026-10-29, step 2a as built): probe sites are hook calls, not branches.** The engine and
  the machine call `Env::probe` / `ProfileHooks::{open, close, engine}` unconditionally; they are default-empty methods
  (empty for `NoopHooks`, recording for `RecordingHooks`) that compile away. No `if P::PROFILED { … }` around a probe:
  its implicit else is a region no instantiation covers (step 2a measured hybrid.rs 99.57 %, jit.rs 99.56 %).
  Rules: probe arguments have no side effects and cannot panic (reviewer checks); where a later step needs the
  variant as data (3a translation variant and job flag, 2b `Handler` reasons, 2c `active_set`), it is an
  associated constant read as data or the work moves into the hook, never `if CONST { code }`. (§3 was rewritten
  in this sense on 2026-10-30; §3.5 applies it to step 3a.)
- **Coverage rule.** llvm-cov counts each generic function by its best single instantiation. So: probe sites are
  hook calls (amendment above), and never `if P::PROFILED { a } else { b }` with code only one variant runs. Engine and machine tests that matter run in both variants (a test `Env` with `PROFILED = true`
  in sim-engine; a `profiling` axis in the machine tests), or each probe site has a profiling test.
  The reviewer checks this (§10).

### 3.2 Probes
- **Host clock.** `host_ticks()`: `quanta`'s raw counter (`rdtsc` on x86_64 with an invariant TSC, `CNTVCT_EL0` on
  aarch64, a monotonic clock elsewhere). It lives in the layer-0 crate `sim-host` (A-platform-fixes 2, human
  2026-10-28), safe code over `quanta`. Ticks become ns at `write` with a rate calibrated against `Instant` over the window.
- **Frame stack.** The recorder keeps a fixed-depth stack (8) of open frames: key and start tick. Closing a frame
  adds its *self* time (elapsed minus its children) and one call to its key. Layers call `next` nested
  (machine-description.md §4), so the frame nesting is the pseudo-stack of §7.
- **Overhead.** At `start` the recorder times 10 k empty open/close pairs and reports *probes × cost* as
  "profiling overhead" in the summary and the pprof comments. Frame times are not corrected (decided).
- **Heap allocations (A-heap-peak, human 2026-10-30 heap-profiler (b)).** `CountingAlloc` (sim-engine `runtime::heap`,
  re-exported by sim-machine) wraps the system allocator and is the `#[global_allocator]` of the product binaries
  (`u585-bench`, `u585-cpu-only`, the perf runners). Off, it costs one relaxed load per allocation. While a window is
  open the machine turns its tally on (one count per open window, so machines on several threads share it): each
  allocation adds one call and its bytes to a thread-local pair. Every probe is a frame boundary: it drains the pair
  into the innermost open frame (`Frames::add_allocs`), so a frame is charged its own allocations (self, like its
  time), and the recorder's own bookkeeping after a close is discarded. Allocations with no frame open, and those of
  `Pool` threads, are not recorded. A frame opened beyond `DEPTH` leaves its allocations with the innermost
  recorded one. The same allocator reports the peak live heap bytes for the perf stage (`gates.md`, `heap_peak`).

### 3.3 Attribution: roots of the pseudo-stack (I3, I4, I5)
- **Inside a run** (MMIO, helpers, local slow paths): the instruction's guest PC. Profiling translations store
  the instruction's PC as an immediate into a field of the runtime frame (`Frame`, runtime/frame.rs, next to
  `chained`) at the head of the cold slow-path branch (`slow_load`/`slow_store`, lower/mem.rs) and before helper
  calls. Profiling interpreter programs know the PC (`Program::pcs`, interp.rs) and write the same field in their
  counting ops. The trampolines copy it into `Slow`, and `Handler` hands it to the environment in a probe
  (`EngineProbe::At`), so it is read only where a probe is not empty (§3.5 point 5). Until 3a-2, MMIO and
  helper frames are rooted at the PC the run started at (`P::pc` in `execute`, as built in 2b). This is exact for
  every instruction, also zero-cost ones, adds no prologue store and no PC tables, and leaves `BusCx` and the info
  word unchanged. The run's `end_run` reconcile goes to the PC of the run's last slow path; JIT and interpreter time
  go to block start PCs (§3.4).
- **Time-driven work** (`Plan::Instant` and its `fire_next`, executor.rs:190; DMA and other model timers):
  root `guest:(time)`, not the stopped core PC, so idle loops and WFI do not collect caused cost.
- **Exceptions.** `core_event::<P>` reads the core's active set (NVIC active bits and system exceptions) before
  and after `on_event` through `Cpu::active_set` (as built in 2c: closures passed to the hooks
  `event_begin`/`event_end`, called only while a window is open). Newly active *n* is an
  entry of *n*; cleared *n* is a return from *n*. Preemption and tail-chaining come out right (both in one event:
  return of the cleared, entry of the new one; the event's time goes to the entry, labeled `tailchain`). Entry
  and return, and the event's instant, are rooted at `guest:<vector target of n>`: the PC after entry, kept per
  exception for its return.
- **Exception label.** Every sample carries the exception active at the probe (`StackKey::exception`, §6;
  0 = thread mode) as label `exception=n`. IRQ handler cost = samples with `exception=n` + the estimated time of the
  vector target function's own blocks. Callees of the ISR count in their own functions; view 5 says so.
- **Idle:** `Plan::Halted`/`Plan::HostInput` go to root `idle`, not to "other".

### 3.4 Counters per translation, and the estimate (I6, I7)
- **Slots (3a-1, §3.5 points 1-3).** Each block translated while profiling gets one counter slot
  `{ entries, fast_loads, fast_stores }` in an engine-owned arena allocated in chunks (addresses never move), with
  the block's start PC beside it; the slot's address is in the block's plan. Compiled code does `slot.entries += 1`
  at the block's head (in a loop region: at each member's head; before the charge and the budget check, §3.5 point 3) with the slot
  address baked as a constant, as the translate-time switch `count_chained` adds its counts (lower/chain.rs). Each
  fast path (generic lookup, `Paged`, `Direct`) increments `fast_loads` or `fast_stores`. There is no ram/flash
  split (§3.5 F1). Interpreter programs built from such a plan use counting ops for their accesses (3a-2, §3.5 point
  4); their entries are the calls of the `Interpret` frame (2a). Programs and translations without a slot are
  unchanged. Inline accesses are counted, not timed (decided).
- **Harvest.** Slots are never reused within an arena, so an invalidated block's count stays in its slot. The arena
  is folded into the engine's per-start-PC totals at every code reset (where `sync_generation` clears the cache:
  `Engine::flush`, the garbage-limit flush, the failed-install reset), which also covers the flush at `start`/`stop`;
  then it is reset. The machine takes the totals and the live slots with `Engine::take` at `Profiler::stop`,
  `collect` and `write` (live slots are zeroed in place, their addresses are baked into live code) and adds them to
  its window as keys (§3.5 point 2). So no count is lost and no two
  blocks share a slot.
- **Estimate.** The measured JIT aggregate (§2 A) is split across compiled blocks in proportion to
  `count × weight`; the weight is the block's generated code bytes (cache.rs; 3b keeps it beside the slot's start
  PC). The sum is exact, only the split
  is estimated. It includes dispatch and chaining ("jit (incl. dispatch)").
- **Sample values.** `host_ns` = measured + estimated, so it sums to wall time and the default view of pprof and
  speedscope shows guest code. `estimated_host_ns` = the estimated part only (0 for measured samples). Views mark
  every value with an estimated part "est.".
- **Calibration check** (test, §10; not at run time): on S1 and S3-timer, compare the estimated per-function
  shares with `./x profile` callgrind self cost of generated code mapped to blocks. Accept ≤ 5 percentage points for
  the top 10 functions, recorded in a review doc. If larger, add IR-op-class terms to the (static) weight.

### 3.5 Step 3a amendment (proposed 2026-10-30, needs the human's sign-off)
Step 3a cannot be built from the 2026-10-28 text: it predates memory-access M1-M7 and 2a's hook rule, and leaves
seven points open (3a implementer's report). Hard rule kept: off is today's code (perf figures +0.1 %, CLIF
identity, §5); among exact choices the smallest. "Interface" marks a choice that changes what one crate group gives
another (engine ↔ machine ↔ profile data); those need the human. Revised the same day after the design review
(8 changes: entry-count position, no double count on deferring routed accesses, one `take` zeroing in place, each
side books its own reasons, PC store in `slow_call`, entries as `Jit` calls, injected worker clock, re-split).

1. **`PROFILED` and the translation variant.** `Env` gets `const PROFILED: bool = false`; `ProfileHooks` gets
   `const PROFILED: bool` (`NoopHooks` false, `RecordingHooks` true) and `RunEnv` sets `Env::PROFILED = P::PROFILED`.
   `Engine::translation` becomes `Option<(C, bool)>`, the configuration and whether the cached code is profiling
   code, compared as one value in `Engine::start` (a change flushes; the counts are folded at the next `sync_generation`, nothing runs in between, §3.4). The constant is read as data in
   that one place; `build` reads the engine's copy of the flag (cold, once per translation) to give the plan a slot
   from the arena, and the plan's slot (`Some`) is the job's flag: `compile_fn` and workers need nothing else.
   *Why:* one compare site, no `if CONST`, no new parameter on the job path. *Cost off:* the tuple compare, ≤ 2 Ir per
   run (S3-timer ≈ 4 runs per interrupt: ≤ 8 Ir of 20-35 k), within the 3a-1 perf figure. *Interface:* `Env` and
   `ProfileHooks` gain a constant (engine ↔ machine; `Env::PROFILED` was signed off on 2026-10-28, the rest is new).
2. **Where the counters appear in the profile.** The engine keeps its counts (arena plus folded per-start-PC
   totals, §3.4) and has no edge to sim-profile; it offers them to the machine through one call, `Engine::take`
   (counts and worker busy ticks, point 7). Taking zeroes the slots in place, since their addresses are baked into
   live code; only a code reset recycles the arena. The slots and the folded totals are main-thread cells, so `take`
   works through `&self` and `Profiler::collect` keeps its `&self` signature. The machine takes when a window folds
   (`stop`) or is read (`collect`, `write`) and adds into its window: compiled block entries as the `calls` of the
   block's existing key `{ root: Pc(start), component: Jit, extra: 0 }`, the key 3b fills with `est_ticks`, as the
   `Interpret` frame's calls are the interpreted entries of `{ Pc(start), Interp, 0 }`. The run frame of `execute`
   (rooted at the run's start PC) then closes with `close_counted(0)`, so that key's calls are entries only. Fast
   accesses go to key `{ root: Pc(start), component: Access, extra: kind × class }` with class `fast` (`calls`; pprof
   `guest:<pc> ← access ← load fast`, labels `kind`, `reason`). `Access` is a new `Component` (`access`) for counted,
   untimed accesses; slow accesses use it too, rooted at the instruction PC with their reason as class (point 6). 3b
   splits with the engine's per-PC counts and weights when a window folds. *Why:* exact, no new `Jit` extra, no
   time added. *Cost off:* none (no slots, no keys). *Interface:* engine ↔ machine (`Engine::take`) and machine ↔
   profile data (`Component::Access`, its extras and labels, entries as `Jit` calls).
3. **Loop regions.** One slot per member block, not per region entry: the slot is in the member's plan (`Unit::plan`,
   lower/region.rs `Member`), bumped at the member's head before the charge and the budget check, as
   `Stats::blocks` counts at dispatch (`Engine::dispatch`, jit.rs:1148) and at chain and internal-edge sites, a block
   that exits on its budget included; a callee copy shares its block's slot (same start PC). *Why:* internal edges
   bypass the dispatcher and the entry, so a per-entry count loses every loop iteration and the sum would not equal
   `Stats::blocks` under `BlockStats::Exact` (test, §10). *Cost:* one load-add-store per member head, in profiling
   code only.
4. **Interpreter counting.** A counting op class: `Load`/`Store`/`Helper` variants emitted only when the plan has a
   slot; same semantics, plus `fast_loads`/`fast_stores += 1` on the fast path and the instruction's PC
   (`Program::pcs[instr]`) passed straight into `Slow` for the slow call (point 5). No per-program entry count: the `Interpret` frame already counts each run of a program by its start PC
   (2a). A block's kept program for `Resume` exits is built from the same plan, so it counts into the same slot.
   *Why:* a per-program bump per run cannot give fast counts (a block's accesses per run vary with its branches)
   and would duplicate the frame's count. *Cost off:* programs without a slot never contain the new ops; the match
   arms are unreached (perf figure on `interpreted/*`). Engine-internal.
5. **Home of the PC cell.** A field `slow_pc: u32` of the runtime `Frame` (offset `fo::SLOW_PC`). Profiling
   translations store the instruction's PC as an immediate there inside the one funnel of every slow call,
   `slow_call` (lower/mem.rs:320: loads, stores, the direct `Path::Slow` calls and helpers). Profiling programs do not
   use the field: their counting ops pass `Program::pcs[instr]` straight into `Slow`. The trampolines copy the field
   into `Slow::pc`; `Handler` passes it in `EngineProbe::At { pc }` before every slow call it passes on, and
   `RecordingHooks::engine` notes it (`Frames::set_pc`), so MMIO and helper frames root at the instruction. *Why:*
   frame-relative, one store instruction, no 64-bit address constant per site; the info word has no room for a 32-bit
   PC (bits 32-63 hold the rest cost, 16-31 the helper id), an instruction index in it needs PC tables (rejected in
   §3.3). *Cost off:* no store is emitted, and the copy into `Slow` only feeds an empty probe, so it is removed where
   the callback is inlined (`load`/`store` are `#[inline(always)]`). `Handler::helper` is not: there the read is made
   lazy (the field is read inside the probe's argument, not copied into `Slow`), or the 3a-2 perf figure shows it is
   free. *Interface:* the new probe variant (engine ↔ machine).
6. **Slow-path reasons, grant vs tap.** The page bits cannot tell them apart (both set `SLOW_ACCESS` through the
   engine cache, memory-access.md §3.2), so the reason is asked for, only in the profiled hooks. Each side books
   only what it handles, so there is no placeholder reason between them. The engine books what `Handler` serves itself:
   `EngineProbe::Served { pc, store, code }` with `crossing`, or `code` if any page the access touches has `CODE`
   (pure reads of entries it has, removed with an empty probe). Every other slow access goes to `Env::read`/`write`,
   and every one of those reaches `System::cpu_access` (executor.rs:414), which books it once, in a closure called
   only while recording (as `open_with`):
   - routed path (`Known::Route`), only when it serves the access (`Some(served)`): answer `Call`, `Fault` or
     `Silent` (a window and its off-rule) → `mmio`, `Host` → `readonly` for a store the answer does not write
     (`writable` false), else `stack` (a sub-page answer). A routed access whose writer defers (`grants.defers`,
     system.rs:819-823, 1387) falls through to `generic_access` and is booked there only, so nothing counts twice;
   - generic path (`generic_access`): the address is in a model's window (`register_of` or the window's placement)
     → `mmio`; nothing placed there → `unmapped`; a store to host memory whose answer does not write → `readonly`;
     else the access's span in its memory target is asked, with a throwaway `Learn`, of `Watch::answer` (a tap
     wants it → `tap`), then `Grants::pending` (another master's deferred writer covers it → `grant`), else `stack`
     (another element keeps the page slow: attribute-keyed, timed or guarding, or the page learns again at this
     access). These are the queries the walk itself asks, so the reason is the walk's.

   A new hook `P::count(component, extra, calls)` books the key `{ Pc(noted pc), Access, kind × reason }` without a
   frame. Every slow load/store books exactly one reason, so they sum to `Stats::slow_loads`/`slow_stores` (test,
   §10). *Cost off:* none (empty probe, closures not called). *On:* two short span scans per slow memory access.
   *Interface:* `EngineProbe::Served` (engine ↔ machine; the engine has no reason enum beyond crossing/code), the
   reason extras (profile data).
7. **Worker busy.** The engine reads no wall clock (`std::time::Instant` is a disallowed type, clippy.toml; the
   profiler is the only wall-clock reader), and `Stats` stays free of wall time (it is compared for equality and
   determinism, hybrid/tests.rs:162). So the clock is injected: `Env` gets `fn worker_clock(&self) -> Option<fn() ->
   u64>` (default `None`; `RunEnv` of `RecordingHooks` returns `sim_host::host_ticks`), read in `Engine::start` when
   the profiled flag changes and stored in the pool's shared state. The pool has one `AtomicU64` of busy ticks;
   `work` reads the clock around `compile(&job)` iff the job's plan has a slot and a clock is set, and adds with one
   relaxed `fetch_add`. `Engine::take` (point 2) returns and zeroes the busy ticks; the machine converts them with
   the window's calibrated rate and reports worker time apart, never in `host_ns` (tiered-execution.md:60). The job
   count is `Engine::compile_jobs`, not counted again. Main-thread background compilation (`workers = 0`) is
   already the `Install` frame (2a). *Why:* one total instead of one per thread: jobs are tens of µs or more apart,
   so there is no contention to avoid, and no view shows a per-thread split. *Cost off:* one branch per job on the
   worker thread, none on the main thread. *Interface:* `Env::worker_clock` and the busy ticks in `Engine::take`
   (engine ↔ machine); this replaces §6's per-thread counters.

Findings beyond the seven:
- **F1 No ram/flash split of fast accesses.** The page tables are per kind and a load entry carries no `READONLY`
  (runtime/memory.rs header), and a store to flash never takes the fast path. So the 2026-10-28 "region index from
  `PAGE_READONLY`, already loaded" does not exist; a split of fast loads would cost an address compare per access.
  Dropped: no view shows it (view 3 has fast/slow per function).
- **F2 Fetch counts** (§2 F "Fetch", view 6 "fetch fast/through") are in no step. Proposed: 3b, with view 6.
- **F3 No harvest at invalidation.** Since slots are never reused within an arena, a dead block's count waits in
  its slot for the next reset or take (zeroed in place); no hook in cache.rs is needed (§3.4).

Split of step 3a (each part gate-green on its own, ≤ ~800 changed lines):
- **3a-1 engine counting only.** `Env::PROFILED` and `ProfileHooks::PROFILED`; the translation variant (flag beside
  `Engine::translation`, flush at start/stop) and the slot as job flag; the arena, slots and per-PC totals; compiled
  entry counters (block and member heads, before the charge and budget check) and fast-path counters; harvest at
  code reset; `Engine::take` (counts). No profile keys yet. Tests (sim-engine, with a `PROFILED = true` test `Env`):
  CLIF identity off, harvest across garbage-limit flush, failed install and invalidation, take zeroes in place,
  compiled entries plus interpreted runs = `Stats::blocks` (Exact), counts equal in `compile_first` and the
  deterministic hybrid. Perf figures.
- **3a-2 profile keys, PC, interpreter, workers.** `Component::Access` and the keys (entries as `Jit` calls, the run
  frame's `close_counted(0)`, fast counts); the `slow_pc` frame field and its store in `slow_call`, `Slow::pc`,
  `EngineProbe::At`; the interpreter's counting ops (fast counts, PC straight into `Slow`); worker busy
  (`Env::worker_clock`, busy ticks in `Engine::take`). From here MMIO and helper frames root at the instruction.
  Tests: keys sum to `Stats::blocks`, frames rooted at the instruction in JIT and interpreter, fast counts equal
  across the three test tiers, worker busy > 0 with a pool and 0 without. Perf figures (incl. `interpreted/*`).
- **3a-3 slow-path reasons.** `EngineProbe::Served`, the machine's booking in `cpu_access`/`generic_access` and
  `P::count`; view 3's function table with fast/slow counts and reasons (by PC until `Symbol`s come). Tests:
  reasons sum to `slow_loads`/`slow_stores` on S2-const, S3-timer, `tim_dma` and `deferred_writers` (grants, incl.
  a routed access that falls through), a run with a DWT watchpoint tap gives `tap`. Perf figures.

## 4. MMIO path (decision b, I1, I2)
- **Routed path** (`cpu_access::<P>`, system.rs:615-652; `routed::<P>`): production `RouteCache::find`
  (route.rs:91-100) and the production block-end rule, also while profiling. `InstanceOf::routed_read/_write`
  inline gate, booking and the register handler behind one `dyn` call (slot.rs:85-98) with the fixed register host
  (host.rs:229), so the recorder cannot split them. Frames: `mmio` (self = lookup and framework) → register key →
  one frame `model:<name>::<handler> (incl. gate, booking)` around the `dyn` call. Two probe pairs per access.
- **Generic path** (`generic_access::<P>`; human 2026-10-29 (iii)): one plain `mmio` frame, no layer frames, no model frame. Its register key is the window's slot and the decoded register (`register_of` on the window's own path, ignoring the Watch and the gate, so a tapped or gated window keeps its key; looked up by the probe only while recording); an access that resolves to no register (memory, a front or policy that is not transparent) has the frame without a key. The frame is counted by the admitted accesses. The routed path's outer `mmio` frame has the same key and no calls of its own (the model frame counts), so a register's count has one source per path.
- **Count:** the per-register count is the increase of `Counters::mmio` across the model frame (0 or 1), so it is
  the admitted-only definition (m9) by construction, on both paths.
- **Reasons (3a-3, §3.5 point 6):** the engine books what `Handler` serves itself (`EngineProbe::Served`:
  `crossing`, `code`); `cpu_access` books every access it receives once (`mmio`, `unmapped`, `readonly`, `tap` from
  `Watch::answer`, `grant` from `Grants::pending`, `stack` for any other element), only in the profiled hooks. They are counts (`Access` keys),
  not frames: the time stays in the `mmio` frames above. So reasons sum to `Stats::slow_loads`/`slow_stores`.

## 5. Zero-cost proof
- **Perf figures** (steps 2a, 2b, 2c, 3a): HEAD vs REF on callgrind Ir for every `machine/*`, `dispatch/*` and
  `interpreted/*` workload (deterministic, specs/process/gates.md:234-287) within **+0.1 %**; the step commit
  lists them. Step 2a's figure is the per-slice branch with empty probes (§3.1).
- **Code identity:** the lowered CLIF (not code bytes: entry-cell and arena addresses are baked constants, m3) of a
  block translated with profiling off equals the CLIF of the same block before a start/stop cycle.
- **Coverage:** the rule of §3.1; the coverage gate sees each probe site covered.

## 6. Data model
- **Crate `sim-profile`** (new; deps sim-types, prost 0.14 with `derive` only, flate2 with miniz_oxide): key
  and value types, the aggregate, the pprof writer and reader, and the `show` renderer. Layer edges
  (tools/layers/layers.toml, human approval, :2): `"sim-profile" = ["sim-types"]`, `"sim-cli" = ["sim-types",
  "sim-profile"]`, and `sim-profile` added to `sim-machine` (:18) and `sim-board-stm32u585` (:24; it renders
  `--profile-views`, m4). sim-engine keeps no edge to it.
- **Key:** `StackKey { root: u8, guest_pc: u32, exception: u16, component: u8, slot: u16, handler: u16,
  extra: u16 }` (no layer field). `root`: PC, `(time)` or `idle`. `extra`: register index, nvic transition (`Transition`: event,
  entry, return, tailchain; the exception number is `exception`), slow-path reason, access kind or helper id. Values: `[host_ticks, calls, est_ticks, bytes, alloc_calls, alloc_bytes]`, per key in first-seen order in a
  vector, found through a flat 256-place table of slot hints (indexed by a multiplicative hash of the packed key,
  verified on every hit, so collisions and evictions only cost a lookup) in front of a `HashMap<PackedKey, slot>`
  with a fixed hasher (determinism.md). `entries()` is sorted by packed key, so the result depends on neither the hash
  nor the insertion order. The frame stack is a fixed `[Open; DEPTH]` plus one depth counter; frames opened beyond
  DEPTH are counted but not recorded (A-profile-dense-keys, e865ba9). PCs stay raw: block start PCs and slow-path PCs (m2); folding to functions
  happens in `show`.
- **Symbols:** a new sim-types `Symbol { name, addr, size }`. The board's `load` converts the firmware's function
  symbols (`Image::symbols`, crates/sim-loader/src/image.rs:194) and hands them over with
  `Profiler::set_firmware(name, build_id, &[Symbol])` (sim-machine cannot see sim-loader, layers.toml:18). As built
  in 1b (2026-10-29): `set_firmware(name, build_id, range)` with the loaded-segment range; `Symbol` and the symbol
  argument come with their first user in 2a/2b (no dead public API).
- **Threads:** the main thread owns the map, no locking. `Pool` threads add the busy ticks of profiling jobs
  (injected clock) to one shared `AtomicU64`, taken with `Engine::take` (§3.5 point 7, proposed; the 2026-10-28 text
  had one pair per thread). Worker time is reported as worker time, never added to main-thread time
  (tiered-execution.md:60 "Benchmark metric").
- **Merge:** `Profile::merge` adds values with the same key: several start/stop windows of one machine, folding
  the engine's counters, and `show --view diff` (subtracts).
- **Determinism:** profiling never changes guest behavior. Its only effect is the code reset at the first run after
  start/stop, which is guest-invisible. Routing and run exits are the production ones (§4).

## 7. pprof mapping
- **Format:** google/pprof `profile.proto`, vendored with its Apache-2.0 notice into `crates/sim-profile/proto/`
  and recorded in sources/manifest.toml. The prost-derive structs (about 9 messages) are checked in
  (`src/pprof.rs`), generated once without protoc in a throwaway dev step; no build script. Written with flate2.
- **Sample types:** `host_ns/nanoseconds` (measured + estimated, §3.4), `calls/count`,
  `estimated_host_ns/nanoseconds`, `bytes/bytes`, `alloc_objects/count`, `alloc_space/bytes` (heap allocations, §3.2).
  `default_sample_type = host_ns`.
- **Pseudo-stack, guest first** (pprof lists leaves first, so the root is the last `location_id`): root
  (`guest:<function>`, `guest:(time)`, `idle`) → component (`jit`, `interp`, `mmio`, `helper`, `translate`,
  `nvic`, `timers`, `reconcile`; `access` for counted accesses, §3.5 point 2) → for MMIO `reg:<model>.<register> <r|w>` → routed path only `model:<name>::<handler>`. Examples:
  - routed: `guest:uart_send ← mmio ← reg:soc.usart1.ISR r ← model:soc.usart1::read ISR (incl. gate, booking)`
  - generic: `guest:dma_setup ← mmio ← reg:soc.gpdma1.C0CR w`
  - time: `guest:(time) ← timers ← model:soc.tim2::timer#0`
  - IRQ: `guest:TIM2_IRQHandler ← nvic ← entry` (label `exception=61`)

  Memory (D) samples are `memory ← <category> [← model:<name>]` with `bytes`. Engine figures are
  `framework ← engine ← <counter>` with `calls`.
- **Mapping:** mapping 1 is the firmware ELF (filename, build_id = ELF build-id or SHA-256, memory range = loaded
  segments). Guest locations: `mapping_id = 1`, `address = PC`, one `Line` naming the function. Framework frames
  and `(time)`/`idle` have no mapping.
- **Context (E)** goes into `comment[]` (`sim-version=…`, `commit=…`, `engine=…`, `host-cpu=…`, `cores=…`,
  `firmware=…`, `emulated-ns=…`, `idle-ns=…`, `overhead-ns=…`, `clock-resolution-ns=…`,
  `models=<slot>:<name>,…`) and `time_nanos`/`duration_nanos`. Reason, kind and exception are also sample labels,
  so `go tool pprof -tagfocus` works.
- **Size (estimate, m7):** aggregated, so independent of run length. Samples ≈ blocks run × (1 time with the
  entry count + up to 2 fast counts, §3.5) (≈ 2-3 k × 3) + slow-path PCs × registers (≈ 300 × 1-2) + handlers (≈ 50 models × 20) + IRQs + memory
  (≈ 20): ≲ 20 k samples × ≈ 30-40 B ≈ 0.5-0.8 MB raw, ≈ 100-250 KB gzipped. Steps 1a and 3a measure it.

## 8. CLI and library API (decision d)
- **Library** (sim-machine control API, external-interfaces.md:383-399): `machine.profiler()` returns
  `Profiler<'_>` with `start()`, `stop()`, `write(path) -> io::Result<()>`, `collect() -> Profile` (m8; not
  "snapshot", usage.md §2), and `set_firmware(name, build_id, symbols)`. `start` while on and `stop` while off do
  nothing. `write` includes the memory figures (D) of that moment and works while on.
- **Board binaries** (both `u585-cpu-only` and `u585-bench`, cli.rs options :62-96):
  `--profile=out.pb.gz [--profile-views=summary,hotspots,…]`. The file is written at the end of the run and on
  Ctrl-C; `--profile-views` also prints those views to stderr. With `--profile`, a `ctrlc` handler is installed:
  the first SIGINT/SIGTERM sets a flag that the run loop checks between its 100 ms slices (cli.rs:17, 211-214);
  on the flag the profile is written and the process exits with 130. A second Ctrl-C exits at once with 130.
  Without `--profile` signal handling is unchanged. "End of run time" applies to library `run_for` users and a
  future `--time=` flag.
- **`sim-cli`** (new thin crate, bin `sim`, the future home of `sim run`, usage.md:39): `sim profile show <file>
  [--view summary|hotspots|mmio|models|irq|engine|memory|diff] [--by function|pc|model|register|layer] [--top N]
  [--diff <other>]`. Without `--view`: the summary plus the top 10 of views 2, 3 and 4. Plain text with ASCII
  bars, 100 columns. Default `--by function` folds PCs with the symbols; `--by pc` shows block starts and slow PCs.

## 9. `show` views
1 Summary · 2 Firmware hotspots · 3 Memory accesses · 4 Models (model → handler kind → handler; calls, total, per
call; timer callbacks fired; reconcile rounds per instant, top changing outputs) · 5 Interrupts (line, rate/s,
entry, handler (§3.3), return; "ISR callees not included") · 6 Engine internals (blocks, interpreted,
translations, code resets, install, main-thread background compile, worker busy, fetch fast/through) · 7 Memory
(D by category, per model) · 8 Diff (any view with Δ and Δ% columns; keys on one side only: `new`/`gone`).

Example, view 1 (numbers illustrative):
```
sim profile  out.pb.gz   sim 0.4.0 (a6a812c)   host AMD Ryzen 7 7840U, 16 cores
firmware s3_timer.elf (38 412 B, build-id 3f9c1e…)   models 27   engine production (1 worker)
emulated 2.000 s in 0.412 s host   real-time factor 4.85x (4.92x without idle)   profiling overhead ≈ 3.1 %

host time, main thread            ms      %
  guest code  jit (est. split)  196.9   47.8  ########################
              interp              9.3    2.3  #
  helpers                         4.8    1.2  #
  translation                    12.0    2.9  ##
  mmio path (framework)          61.2   14.9  ########
  models                         70.4   17.1  #########
  timers / agenda                18.1    4.4  ##
  nvic (delivery, entry, return) 23.6    5.7  ###
  reconcile                       9.9    2.4  #
  idle (halted, host input)       5.8    1.4  #
  other                           0.0    0.0
engine  blocks 21.4 M (interpreted 0.31 M)  translations 1 912  code resets 1  worker busy 0.37 s

heap allocations, main thread         calls         KiB   (shown when the run recorded any; same rows)
  guest code  jit (est. split)       12      3.0
  translation                    18.3 k  7312.4
  models                              5      2.0
```
View 2, `--top 5` (self = the function's own JIT/interp time; caused = MMIO, helpers, models, NVIC rooted at it):
```
function            self ms   caused ms  total ms     %   mmio acc  irq entries
TIM2_IRQHandler     12.1 est.    74.9      87.0    21.1     1.20 M      400 k
uart_send            8.4 est.    31.0      39.4     9.6     0.61 M          -
main_loop          140.2 est.     4.1     144.3    35.0     0.02 M          -
(time)                  -        27.4      27.4     6.7          -          -
SystemInit           0.3 est.     2.2       2.5     0.6     0.01 M          -

guest:TIM2_IRQHandler                       87.0  ######################
  mmio                                      41.7  ###########
    reg:soc.tim2.SR w                       22.9  ######
      model:soc.tim2::write SR (incl. gate) 16.0  ####
  nvic (entry/return)                       16.6  ####
  jit (est.)                                12.1  ###
```
View 3 as built in 2b (`--view mmio`): the register table and the slow-path frame table (the function table with
fast/slow counts and reasons comes with 3a and the reasons; `--by` options with `Symbol`s come with their first user).
View 3 (`--by register`, then `--by function`; no layer rows, the generic path is one plain frame, §4):
```
register            r/w   count   ns/acc  total ms  top PCs (count)
soc.tim2.SR         w    400 k     57.2     22.9   0x08000412 (400 k)
soc.usart1.ISR      r    610 k     38.0     23.2   0x080003a8 (590 k), 0x080003c2 (20 k)

function          loads fast/slow        stores fast/slow    slow reasons
main_loop         9.8 M / 0.01 M (0.1%)  4.1 M / 0           mmio 100 %
uart_send         1.2 M / 0.61 M (34%)   0.3 M / 0.61 M      mmio 99 %, crossing 1 %

slow-path frames                      calls   ns/call  total ms
  routed  mmio (lookup, framework)    2.3 M      6.3    14.5
  routed  model (incl. gate, booking) 2.3 M     29.3    67.4
  generic mmio (lookup, gate, model)  0.1 M     80.0     8.0
```

## 10. Tests
- **Deterministic counts** (sim-board tests, `compile_first`, `interpret_only` and the deterministic hybrid
  `production().with_workers(0)`): S2-const and S3-timer with profiling on. Asserts: per-register MMIO counts sum
  to `Counters::mmio`; slow loads and stores per reason sum to `Stats::slow_loads`/`slow_stores`; timer callbacks
  plus probe wakeups equal `Counters::timers`; block counts equal `Stats::blocks` under `BlockStats::Exact`; IRQ
  entries equal returns ± the active ones at stop. Tier-independent counts are equal across all three. Timing
  values are never asserted.
- **Guest-invisible:** S1-S4, `tim_dma` and `deferred_writers` give the same outputs with profiling on, off, and
  toggled every 10 ms (as the `set_direct_mem` equivalence, machine-description.md §4).
- **Both instantiations** (§3.1 coverage rule): the engine tests that exercise interpret, translate, install, slow
  paths and helpers also run with a `PROFILED = true` test `Env` and check the probe events; machine probe sites
  each have a profiling test. Reviewer checklist: no `if P::PROFILED { … } else { … }`.
- **Harvest:** a block invalidated by a code write, a garbage-limit flush and a failed install keep their counts.
- **Golden text:** a synthetic `Profile` with fixed values through each view and `--top`/`--by` variant, compared
  with golden files (protected after acceptance).
- **pprof:** round-trip (write, prost decode, same aggregate); structural checks (`string_table[0] == ""`, every id
  resolves, root is the last location, `default_sample_type` set, gzip magic); a fixture written by an external
  pprof writer (a small Go `runtime/pprof` profile, recorded in sources/manifest.toml) is read and rendered (m12);
  S3-timer for 1 s and 10 s give the same file size ±5 %.
- **Zero cost:** CLIF identity and perf figures (§5).
- **Probes:** frame-stack unit tests (nested self time, unbalanced close as a debug assert, depth cap); IRQ
  active-set diff on preemption, nested return and tail-chaining.

## 11. Migration (each step gate-green, ≤ ~800 changed lines)
- **1a Crate and pprof:** `sim-profile` (layers.toml edges, deps in dependencies.md), vendored proto, generated
  structs, `StackKey`/`Profile`/merge, writer and reader, round-trip, structural and external-fixture tests.
- **1b API and CLI** (merged 1720c3f; `Symbol` moved to 2a/2b, see §6 Symbols): `Machine::profiler()` (start/stop/write/collect/set_firmware), context
  E, `Stats`/`Counters` as engine samples, wall-clock real-time factor; `--profile`/`--profile-views` on both board
  binaries with `ctrlc`; crate `sim-cli` with `sim profile show` (summary); golden summary.
- **2a Probe infrastructure, empty:** `Env::PROFILED` (as built: not added, moved to 3a-1) and hooks, `ProfileHooks`/`NoopHooks`/`RecordingHooks`, `P` through
  `slice`/`execute`/`RunEnv`/`System`, the per-slice choice, `host_ticks`, frame stack, overhead calibration, empty
  probe sites; the both-variants test setup. Perf figures with empty probes decide §15 Q2.
- **2b MMIO and slow paths:** routed frames and the one plain generic frame (§4; no layer frames, decided 2026-10-29 (iii)),
  register keys and counts, helper frames, roots `(time)` and `idle`, view 3. MMIO and helper frames are rooted at the
  run's start PC (`P::pc` in `execute`); the slow-branch PC cell and the slow-path reasons (`Handler`, machine) move to
  3a (decided 2026-10-29 (a)).
- **2c IRQs (as built):** `Cpu::active_set` (`sim_types::ActiveSet`), read through the hooks `event_begin`/`event_end` (closures,
  called only while a window is open; `NoopHooks` ignores them), the diff in `core_event` (`Frames::end_event`: entry,
  return and tail-chain; the `nvic` frame is rekeyed to the transition that took the time, rooted at the vector target;
  the others are counted), `StackKey::exception` stamped on every frame opened while an exception is active (the
  `exception` label), view 5 (`--view irq`: entries, rate, entry and return ns, caused ms; the handler's own JIT time
  is a column of 3b). A window opened inside a handler has no entry for it: its return is rooted at the event's PC.
  Delivery frames (the `net` deliveries into the core's `irq` input, inside the instant) move to 4 with the other
  frames of `System::instant`: they need the settle chain generic over the hooks, as timers and models do. Their time
  is in `reconcile` until then. `sim_profile::Layer` and `StackKey.layer` are removed.
- **3a Counters** (split and amended in §3.5, proposed): **3a-1** engine counting only: `Env::PROFILED`, the translation
  variant and the job flag, slots, entry and fast-path counters, harvest, `Engine::take`; **3a-2** `Component::Access`
  and the profile keys, the slow-branch PC cell (lowering, interpreter; from then on MMIO and helper frames root at
  the instruction), the interpreter's counting ops, worker busy; **3a-3** slow-path reasons, view 3's function table. Main-thread background compile is the
  `Install` frame of 2a.
- **3b Estimate:** the split, `host_ns`/`estimated_host_ns`, the calibration check (review doc), views 2 and 6.
- **4 Models, timers, reconcile:** handler frames, timer callbacks (§15 Q1), settle rounds, changing outputs,
  view 4.
- **5 Memory:** D sources, `Instance::state_bytes`, view 7; reuse A-memory-metrics' readers where they exist.
- **6 Diff:** view 8.

## 12. Signed-off docs to amend (m11; sign-off text in this note)
- README.md:54 and deferred.md:24: profiling is no longer deferred (v1.1, this note); README.md "Files" (:27) adds
  profiling.md.
- engine.md "Hooks" (:127): "`Env::PROFILED` (default `false`) and default-empty probe hooks; a profiling
  translation variant adds block/fast-path counters (3a) and slow-branch PC stores (3a, not 2b) (profiling.md §3)".
- tiered-execution.md "Interpreter" (:50): "profiling programs use counting op variants"; "Benchmark metric"
  (:60): "worker time is reported apart, also by the profiler".
- jit-memory.md §7 (:76): "counter arena (chunked, never moves; slot addresses baked constants) and the profiling
  PC field of the runtime frame, both used by profiling translations only; slots harvested at every code reset"
  (wording after §3.5, when signed off).
- workspace.md and dependencies.md:6: crates `sim-profile` and `sim-cli`; prost (derive), flate2 (miniz_oxide),
  ctrlc through the dependency policy (dependencies.md:31).
- usage.md:39: the `sim` binary exists (crate `sim-cli`) with `profile show`; `--profile` comes with `sim run`.
- benchmarking.md:260: pointer: `./x profile` is the internal tool, `sim profile` the shipped one.

## 13. Risks
- **Probe distortion.** A probe pair (≈ 20-40 ns) is comparable to a routed MMIO access (≈ 150-250 ns host), so
  per-access figures are inflated. They are reported, the overhead is calibrated, the off path is unaffected.
- **The profiled run is not the production run.** Translations carry counters and PC stores, and probes run.
  Routing and run exits are the production ones, so shares of framework vs models stay comparable; the absolute
  real-time factor is lower.
- **Code size.** The `RecordingHooks` copy of the machine's slice, instant and access functions grows the binary and
  compile time; step 2a reports both.
- **Estimate error.** Code bytes are a proxy for cost; chained loops with cache misses break proportionality.
  Mitigation: "est." marking, calibration check, measured aggregate.
- **Clock quality.** `CNTVCT_EL0` runs at 24 MHz on some hosts (≈ 42 ns resolution): sums have no bias, single
  short events are quantized. The resolution is in the summary. Without `constant_tsc` the fallback is `Instant`.
- **Hybrid with workers is non-deterministic** in which tier runs a block; tests use `compile_first`,
  `interpret_only` and `production().with_workers(0)`.
- **Dependencies.** prost, flate2 and ctrlc go through the dependency policy (dependencies.md:31-39).

## 14. Relation to other items
`./x profile` stays the internal callgrind tool (benchmarking.md:260-286) with its own bucket rules.
A-memory-metrics measures code/cache sizes and the peak heap in the gate (peak RSS was dropped, human 2026-10-28); D reuses its readers. jit-config.md §2:
profiling works with every `Tiering` preset; workers get the flag per job (§3.1). A-cost-in-frontend (queued)
changes block costs, not the probes.

## 15. Decided 2026-10-28, and open questions
Decided (human, 2026-10-28; not re-opened): (a) zero cost by one generic implementation over `P: ProfileHooks`, chosen
per slice in `EngineExecutor` (§3.1), with the coverage rule and step 2a; (b) routed MMIO = one model frame incl.
gate and booking, split only on the generic path (§4); (c) roots `guest:(time)` and vector target, IRQs by
active-set diff, `StackKey::exception` (§3.3); (d) `--profile` on both board binaries, `sim profile show` in
`sim-cli`, crate `sim-profile` with its edges, Ctrl-C twice = exit 130 via `ctrlc`, sim-types `Symbol` via
`set_firmware` (§6, §8). Review answers adopted: no info word in `BusCx`, PC cell in the slow branch instead (Q4);
`timer#<i>` frames until `#[handlers]` emits `TIMER_NAMES` (Q7); `grant`, `tap`, `layer` as separate reasons (Q9).

Open (new in rev 2, each with a recommendation):
1. **Per-timer counts (m10).** Schedule and restart counts live in sim-periph (`TimerQueue::update`/`pop_due`,
   timer.rs:239, 421), behind the `dyn Instance<H>` slot table with one fixed host family (slot.rs:24,
   host.rs:229). `P` cannot reach them without a second host family (every model compiled twice) or a runtime
   check. Even "which timer fired" is inside `fire_timer` (returns `bool`). **Rec:** v1 counts callbacks fired
   per model and times them at the machine (`fire_next::<P>`, exact); `fire_timer` returns the fired timer's
   index (`Option<u16>`, a production change judged by the perf stage), which gives per-timer frames
   (`timer#<i>`) and fired counts. Schedule/restart counts are left out of v1. Alternative: always-on counters
   in `TimerQueue` (≈ 1 Ir per update, breaks "machine code identical when off").
2. **Per-slice check above budget.** If step 2a measures the one branch per slice above +0.1 %. **Rec:** move it
   into `Machine::run_for`'s loop (one check per call; `Executor` gets `slice_profiled`), which keeps start/stop
   between runs. Decide only on the 2a figure.
