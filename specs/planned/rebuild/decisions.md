# Design: ground-up rebuild (workspace re-write)

## Current state (read this first after a compaction)
- All design files are in specs/planned/rebuild/ (README.md is the index); this file holds every decision.
- Running agents: none. The design is five principles (principles.md, R44); the drafts, spikes, and facts are
  evidence. The process-and-tooling milestone (R45, R46) is done; its process and most of its tooling are replaced by
  R65. The tag legacy-final is deleted (R67); commit d646a121f holds the whole legacy tree. The ten study/rebuild-*
  branches stay.
- Open questions for the human: none; the merge into main waits for the human (MT-Q1).
- Next step (R66, R70): the milestone cortex-m-core is done, eight features on re-write
  (specs/planned/cortex-m-core/README.md); the human merges it into main and picks the next milestone. The next milestone
  (R74, R75): specs/planned/handler-tier/, instruction descriptions and the handler tier; feature 1 (the
  description language) is done; R76 re-opened the design: the milestone is the direct x86-64 translator
  (specs/planned/handler-tier/README.md, rewritten); its features 1 and 2 are done; feature 3 (the
  instructions the benchmarks need, benchmark-instructions.md, agreed in b1a61cc35) is with its author, phase 2. The lead runs features 3 to 5
  unsupervised (R77, R78); its decisions go under "Lead decisions under R77".
- Disk at 73 % (256 GB free) on 2026-11-24.

## Decision log

## Decisions (human, 2026-11-21)
- R1: Rebuild from first principles: derive the design from how the real SoC and firmware work, using the
  knowledge gathered so far (reactive-state, hardware facts, specs, failed approaches), not from the current code.
  Prototype, no users: free to change anything, including the JIT engine and the core.
- R2: Timing accuracy level B: CPU cost per instruction class (pluggable, calibratable table); everything the
  firmware can observe (register values at read, interrupt boundary, DMA beats, protocol timing) is exact
  against that time model; deterministic.
- R3: Generic framework for arbitrary microcontroller-class SoCs (any core ISA, for example RISC-V);
  STM32U585 is the first implementation. Chip specifics come from data or generated code, never hard-coded in
  the framework.
- R4: Hosts x86-64 and arm64 on Linux, macOS, Windows; speed measured on x86-64 Linux only. Consequences: no host
  faults or signals for MMIO, W^X-safe code generation, engine page size independent of the host.

- R5: The rebuild becomes the default in this repo: the existing code moves to `legacy/` (reference only, not
  built by the gate), knowledge and tooling stay at the root. Done in d8aa0c89a: chip specs in specs/hardware/,
  linked back into the legacy crates; legacy still builds. Step 1 done: facts/{chip,firmware,host,lessons,process}.md.
  The human stops the reactive-state workspace once there is a way forward.
- R6: The process is re-derived from first principles too, from where time and attention went so far, not
  patched. Until then no merge to main.
- R7: 100 % region coverage and the doc style checks stay, but need not run in full every time: they run on the
  parts a change touches.

- R8 (T1): wait states and cache timing are part of the time model.
- R9 (T2): optimizations at the level of single instructions and accesses only; no loop or cross-instruction
  pattern detection (also the human's earlier position: poll fast-forward is a heuristic).
- R10 (T3): targets that are guesses get a spike before the concept is agreed (draft-targets.md section 2).
- R11: the guidelines stay: coding guidelines (Open/Closed, one mechanism per concept, Rust API checklist, ...),
  testing guidelines, tooling and writing style. Proposal P4 pending: carry them over unchanged, strip only what
  describes legacy mechanisms.
- R11 is decided (P4 yes): guidelines carried over unchanged; only passages on legacy mechanisms are rewritten.
- R14 (P2 yes): speed = absolute targets per pattern + 2 % regression on affected workloads between slices, full
  set at milestones. Human's remark: no churn chasing numbers; the design and plan must already show, by spike
  measurement, that the numbers are met. A miss during building is a design finding, not a tuning loop.
- R15 (human): speed counts only the execution thread: its instructions, plus every time it waits (for compiled
  code, for a worker). Everything that can run on another core is offloaded (translation, optimization, host I/O,
  tracing output). Compile speed matters only through how long the execution thread runs slower code or waits.
- Correction (human question): the machine's structure is constant (targets, which checks lie on which master's
  path, routes, bus width), its configuration is not (MPU/SAU regions, privilege, security filters, clock gates,
  cache enable, wait states, PCLK dividers), and each master has its own path (core: SAU, MPU, caches; DMA: target
  guard only; debugger: no MPU). Some register kinds depend on a mode. Open: how often configuration changes in real
  firmware (an RTOS with an MPU reprograms it per context switch).
- R16: benchmark list agreed (draft-benchmarks.md): bench peripherals, six pattern images with phases, four system
  images, start-up, compute; input from inside the machine (no host stimulus); wall-clock waits in `./x bench` only.
- R17 (option 3): spikes run on a bench board in the rebuild's own structure. Spikes whose question is only about
  generated code may run in `legacy/` until the bench board exists.
- R18 (human, amends R9): optimizations across instructions are allowed for patterns proven common and recurring;
  rule in draft-execution.md section 9 (evidence, matched by meaning, exact on a miss, own oracle, after the base).
  Human: design for them, implement none yet. "Design for" means documented, not built (coding guidelines, "Simple
  over clever"): the design names where such a pass sits and which facts it needs from the IR, and the other axes
  keep those facts available; no code, hook, or extension point exists until a candidate is decided.
- R19 (E-Q1..3): code generator chosen by spike numbers; E2 spike in legacy's engine (E2a, E2c, E2b reference, E2d
  hand-emitted call site); first tier and compile unit open until numbers.
- E2 case-list review (fresh reviewer): 13 missing cases; 1-2, 5-7, 9-13 and 3b sent to the spike; stalls across
  the deadline or of unknown length, DMA during a stall, posted writes with DSB go to the access-path axis.
- R17 refined (human: "isn't the spike throwaway?"): spikes are throwaway, so they need no model API; each spike
  builds the bench peripherals in the form of the mechanism it measures. Durable from now on: the bench firmware,
  the runner with phases, and the behavior spec (draft-bench-board.md). The board's models are built in final form
  in the first slice.
- R20 (ST-Q2, ST-Q3 yes): served values with an expiry, computed on the first read after a change (S-2b); read
  views declare the state they read statically, checked by the compiler (S-3b).
- R23 (ST-Q1, ST-Q4 yes): world clock as in draft-state-time.md T-1; the served-value spike runs after E2, with
  its case list reviewed first.
- Served-value case-list review: 15 findings folded into draft-state-time.md S-5 and the case list. Mechanism
  changes: pure view per readable word plus a separate read-effect action (ST-Q5, public API, open); a state-
  dependent read effect; dependencies = fields + inputs + clock, expired by their single writer; catch-up before
  the view past an expiry; a mark per field store at writes; acting writes expire dependents lazily.
- E2 spike done (spikes/e2-slowpath.md, branch study/rebuild-e2-slowpath, worktree removed, results in
  spikes/e2-results/). Mechanism per call, const read, 4 live (System V): E2a 39, E2b 22, E2c 81, E2d 15; test
  handler 60. Compute tax: E2a 0, E2b +2.5..9 %, E2c 0 but +41 per call. Answer cases on the hot path: Cranelift
  +5..9, hand-emitted +3. Compile per access site: Cranelift 660 k (3/4 cold answer blocks), hand-emitted 3 k.
  Cranelift 0.136 bug: a `preserve_all` function loses its return value. Windows: the handler itself 88 vs 60.
  E-Q4 (human): (b), run the backend spike: a minimal hand-written x86-64 backend beside Cranelift, compute and
  slow paths compared (worktree wt-rebuild-backend, branch study/rebuild-backend from the E2 branch; report
  spikes/backend.md); its scope reviewed in parallel. Cranelift bug: not reported upstream (human). Scope review: 12 findings sent to the spike (fairness: contract
  improvements to both columns; translation split and synchronous-compile column; helpers, Resume, hooks, image
  inline path; coverage by executed cycles incl. corpus; allocator joins and IT; position independence; wall clock;
  platform parity table; totals and FP estimate; arm64 subset on Unicorn if time; differential fuzz and test burden). Human: x86-64 Linux is enough for the spike;
  arm64 and Windows parts dropped from it.
- Backend spike done (spikes/backend.md, branch study/rebuild-backend 088bad253, worktree kept for a follow-up).
  Native x86-64: 2.5 k lines; all oracles pass (L1, jit tests, 3 fuzzers x 30 k, 44 images byte-identical).
  Compute, regions off: -2.5 to -6 % Ir; Cranelift regions on beat native singles (crc32 137 k vs 190 k);
  native singles + Cranelift regions best on CoreMark (202.9 k vs 211.1 k). MMIO: p1 -11.7 %, s2 -19 Ir/access
  vs E2a, no compute tax. Compile 7.4x cheaper per translation (backend 18x); CoreMark end-to-end wall -34 %.
  Wall steady: faster except matmult +7 % (unexplained). opt_level=speed: worse, +37 % compile. Fork: the gains
  are (b) deep (ABI, regalloc2 shrink-wrapping, ISLE folds) or (c) compile speed. Complete x86-64: about 4-4.5 k
  product + 2-3 k test lines; arm64 +2-2.5 k; Windows +0.2-0.4 k; Arm FP semantics 1.5-2.5 k either way.
  Pre-existing defect: chain::fuzz_programs fails at 30 k cases under Cranelift too (backlog).
  Open for the human: E-Q6 (A Cranelift+E2a, B own backend, C both). Human: run the follow-up first (native
  regions without cross-member allocation; the matmult wall-clock cause), then decide B or C.
  Follow-up done (backend.md "Follow-up", 82ec68799): native regions about 185 lines; all oracles pass. Regions on,
  native vs Cranelift: s1 -6.1 %, crc32 -3.3 %, matmult -4.9 %, huffbench -5.9 %, p1 -10.9 %, s2 -2.1 %; region
  compile 14-21x cheaper. Matmult wall: equal cycles (+0.3 %), the 7 % was host contention; native's memory-form
  budget compare doesn't macro-fuse on Zen 4 (register form would fix). Open: the fix round's cycle effect on
  matmult (+5 % cycles in one noisy run), needs a quiet host. Remaining gap item: page-table pointer reloaded per
  region member (allocation across members).
- Pipeline (human: re-derive the whole pipeline, not only the backend; MMIO is half of what it compiles):
  draft-pipeline.md. B stays provisional. Open PL-Q1..4: IR kept and reshaped (address knowledge, access shapes,
  instants, shared answer exits); access resolution as its own stage with dependencies invalidated by their single
  writer; configuration baked at boot, MPU by test or context id (measured); measurement order.
  PL-Q1 (human yes): keep the IR, mainly to decouple guest ISA and host. PL-Q4 (human yes): measurement order as in
  draft-pipeline.md section 5. PL-Q2, PL-Q3 (human yes, as explained): access resolution
  with recorded dependencies, invalidated by their single writer; configuration baked at boot, MPU by test or
  context id, measured. Copy-and-patch of compiled Rust framework code
  (human idea): not now; after the served-value spike shows the call overhead's share of a model call.
- Backend form: the spike's backend is classic (selection, allocation, encoding); copy-and-patch was chosen out
  by me without asking. Human: add a copy-and-patch column to the next spike (read "yes" as that; to confirm).
- Running (human yes): spike "pinned" (wt-rebuild-pinned, study/rebuild-pinned: guest-state traffic share, then
  budget register, pinned guest registers, sync points; report spikes/pinned.md) and spike "stencil"
  (wt-rebuild-cnp, study/rebuild-cnp: copy-and-patch backend against Native; report spikes/stencil.md); one
  reviewer on both briefs in parallel. wt-rebuild-backend removed (branch kept).
  Review: 10 + 9 findings sent to the spikes. The pinned spike touches a human decision of 2026-10-29
  (FAILED_APPROACHES.md:263-270: guest registers and flags across chained blocks closed, for Cranelift-specific
  reasons). Surfaced to the human; the study continues and reports per closing reason whether it still holds.
  Pinned spike done (spikes/pinned.md, branch study/rebuild-pinned e8ec936d4/8adac8823, worktree removed).
  Guest-state traffic 22-29 % of generated code on compute (16 % p1, 7.5 % s2), more than half flag stores;
  budget 1.5 instructions per entry. Budget in r15: 0 Ir, +31 % fused pairs, +1-2 Ir per slow call, +7 per
  unchained dispatch; the +10 % lesson doesn't return (s1 +0.1 %, s4 0.0 %, Zephyr +0.2 %, Cube +0.06 %).
  Guest pins: only when computed into the pin; flag N alone -1.1..-2.9 %; r0-r3 matmult -9.3 %, huffbench
  -6.7 %, crc32 +1.1 % (+5.6 % with budget). x86-64 pressure caps N at about 1 (5 callee-saved left); arm64
  estimated room for 7. Cycles not established (busy host). Closing reasons of 2026-10-29: "6 argument
  registers" and "stores at exits" no longer hold; the limit is register pressure. Not tried: lazy flags, or
  packing NZCV into one word (4 stores to 1).
- MMIO as first-class (human, assuming B): ideas in draft-mmio-concept.md (registers as host memory in guest
  layout with a shadow page; expiry folded into the deadline; "now" from the budget register; write forms; effects
  as a queue the model drains; every master compiled, DMA and exception entry included; interrupt lines as served
  values; declared registers plus engines as the model API; cache layout; one invalidation mechanism).
  MC-Q1, MC-Q2 (human, as recommended): read path (1-3) first, then write path (4-5), then masters and interrupts
  (6-7); the served-value spike measures read and write paths as one design on the reads, writes, and interrupts
  images. Spike "mmio" started: worktree wt-rebuild-mmio, branch study/rebuild-mmio from study/rebuild-pinned
  (native backend + budget register); report spikes/mmio.md; brief reviewed in parallel.
  Human question "is memoization/tracking worth it?": the mmio spike reports a memoization section: no memo
  (view called on every read) as baseline, the cost of write marks unwatched and watched, per field and per word,
  and the catch-up cost of the first read after an expiry.
  Brief review: 12 findings, design holes H1-H12 in draft-mmio-concept.md (fold against writes, deadline minimum,
  one "now", post write sets, consequences outside the model, drain order, interrupts from drains, hidden write
  effects, APB lanes, open forms at run-time addresses, several peripherals per page, other readers). Spike scope
  narrowed: read path built and measured (with H3, H9-H12 folded in), direct writes as the write baseline, fold
  measured only as upside data; queue and general write forms not built until the design answers H1-H8.
  Human: tracking is also there to avoid work nobody observes. Idea 11 in draft-mmio-concept.md (outputs carry an
  observed bit kept by consumers; producers schedule only observed consequences; interest changes are observation
  points). Added to the mmio spike as a measured case.
- Running in parallel (human yes): spikes "flags" (wt-rebuild-flags: packed NZCV, lazy flags, cross-unit dead
  stores; spikes/flags.md), "startup" (wt-rebuild-startup: executions per block, tier configurations, interpreter
  roles replaced; spikes/startup.md), "irq" (wt-rebuild-irq: interrupt breakdown, two largest wins; spikes/irq.md);
  one reviewer on the three briefs. Plus mmio and cnp still running.
  Review: 8 findings per spike, all sent. Notable: flags must be one state contract for every reader (interpreter,
  evaluator, helpers, exception entry, snapshots), priced per host (arm64 NZCV = APSR layout); startup waits aren't
  Ir, and dropping the interpreter removes the L5 reference and the region former's trigger; irq's "line change as
  deadline" is mmio idea 7 (one owner: mmio, not built in irq); compiled exception entry must cover every
  pseudocode branch or it's two mechanisms (else reported as a design hole).
- Budget register cycles (human question: why a quiet host?): Ir is exact under load; only the register's cycle gain
  (macro-fusion) needs hardware counters. Proposal: take it (Ir-neutral, fusion up, guard fine), verify cycles at
  the first milestone's wall-clock run. R28 (human yes): the budget lives in a pinned host register; its cycle
  effect is verified at the first milestone's interleaved wall-clock run, one backend switch if it's worse.
- Stencil spike done (spikes/stencil.md, branch study/rebuild-cnp 077c3ed57, worktree removed). Feasible on stable
  Rust (extern "sysv64" stencils, tail call stripped, holes as extern statics; extractor rejects other relocations).
  64 067 stencils, 2.94 MB blob, about 4 min extra build. Against Native: compute +26..+60 % Ir, p1 +6.6 %, s2
  +1.4 %; compile per block equal (55.6 k vs 56.8 k; the 48 k around the backend dominates); code +37 %;
  cycles +25..+69 % (noisy host). Losses: flags can't cross stencils, holes don't fold into immediates, 4 carriers.
  R29 (E-Q6, human "ok"): B in the classic form: our own backend per host (instruction selection, register
  allocation, own encoder); Cranelift and copy-and-patch out.
- Crates (human question): the next backend step measures `dynasm-rs` (x86-64 + aarch64) against our own encoder
  (human yes). Own selection and allocator stay; `regalloc2` too slow. `object`/`goblin` for ELF and `gdbstub`
  decided at their slices. gdbstub was rejected in legacy (dependencies.md "Decisions", FAILED_APPROACHES.md:320):
  its Target owns the system between events and couldn't hold legacy's per-event `&mut dyn DebugAccess`; and its
  dependency `managed` is 0BSD, not on the license list. The first is legacy's design; the second a human license
  decision. Both to revisit at the debugger slice.
- Process (human): an overall design first, then iterative slices: CoreMark (compute only) first, then peripheral
  by peripheral. Refinements proposed: the design fixes every contract later slices need (IR access ops, access
  resolution, frame contract, invalidation), built in final form in slice 1; each framework mechanism arrives
  with its first peripheral. Proposed order: 1 CoreMark, 2 NVIC+SysTick, 3 GPIO, 4 USART, 5 TIM, 6 RCC+PWR,
  7 GPDMA, 8 FLASH+ICACHE; arm64 backend as its own slice.
  R30 (PR-Q1, human): RCC/PWR and then TIM right after NVIC/SysTick (crucial for board start-up): 1 CoreMark,
  2 NVIC+SysTick, 3 RCC+PWR, 4 TIM, 5 GPIO, 6 USART, 7 GPDMA, 8 FLASH+ICACHE. R31 (PR-Q2): public API word for
  word per slice; each slice keeps future peripherals' needs in mind, or redesigns the API when needed.
  R32 (PR-Q3): CoreMark is the first milestone (full gate, merge to main).
  Next (human): the gates and checks, designing and planning, sub-agent use; online research on agent software
  factories; the rebuild cost of compiling Rust in several workspaces.
  Build facts: sccache already in the env (RUSTC_WRAPPER, /cache/sccache) but the cache is full (51 G of a 50 GiB
  max: eviction); no base directory, so worktree paths split cache keys for workspace crates; dev-profile
  incremental builds aren't cacheable by sccache; each tree builds dev/test, props, gate, release (fat LTO),
  llvm-cov instrumented, and the fw workspace; legacy worktree targets reached 85-169 GB. Research agent on agent
  software factories running (facts/agent-factories.md).
  Env container (human: can we get rid of it?): the session already runs in an Ubuntu toolbox `dev`, so `./x env`
  nests a second container. Present outside it: Rust 1.99.0, cmake, gcc, perf, valgrind, cargo-deny,
  arm-none-eabi-gcc; missing: sccache, mold, nextest, llvm-cov, mutants, machete, Vale, QEMU. Proposal: Rust
  builds, tests, coverage, lints, callgrind natively in the toolbox (cargo tools pinned in a lock file, installed
  locally); a container only for firmware corpus builds, QEMU/Renode, Playwright, and other downloaded code; the
  speed baseline records the valgrind version. Goes into the process proposal.
  Research done (facts/agent-factories.md). Process proposal v2 written (draft-process.md): oracle tests first by
  another agent, protected by a hook; one review round against the spec with style left to tools; short slice
  plans without plan reviews; gate tiers (part, slice, milestone); native builds, container only for corpus/
  QEMU/Renode/Playwright; sccache fixed, fewer profiles and worktrees; AGENTS.md as a short map, guidelines per
  role, exception-free rules as hooks; design moved to specs/ on the branch. Open PR2-Q1..Q6.
  Human: names task / feature / milestone (replacing part / slice). PR2-Q1 yes (oracle tests first by another
  agent, committed, checked unchanged by the fast gate; review rounds by finding size; skip style). PR2-Q3 yes
  (gate tiers). PR2-Q4 yes (native builds; cache and profile fixes measured first). PR2-Q5 yes (AGENTS.md a short
  map; guidelines per role; specialized agents get task-specific instructions). PR2-Q2 and PR2-Q6 asked back
  (explained). New: clean up or move every document and code path of the repository; plan detail vs implementer
  freedom (answered: detailed where tasks meet, free inside a task).
  Human: only AGENTS.md, no CLAUDE.md; FAILED_APPROACHES.md cleaned up too. PR2-Q2: a feature plan gets one read by
  a fresh reviewer; more rounds only when it finds major issues (the size rule). PR2-Q6 yes: the design moves to
  specs/planned/rebuild/ (done; this file is now the source of truth, the scratchpad copies go when the running
  spikes finish). The cleanup table is agreed and becomes the first feature, "process and tooling".
  Human concern: the guidelines aren't followed during design (Open/Closed, one mechanism per concept, reuse before
  writing, invariants as types). Answer: guideline-check.md.
- Human yes: rework the drafts along guideline-check.md, starting with one dependency mechanism: dependencies.md
  (sources with one writer; dependents: served values, compiled units, planned consequences; static registration
  for views; one load on a write without dependents; replaces write marks, clock/input expiry, access-resolution
  dependencies, observed bits, code-write invalidation).
- MMIO spike done (spikes/mmio.md, branch study/rebuild-mmio c6f09d535, worktree removed). Served reads meet target:
  constant word behind S-6 guard 9 instructions (RAM 6), linear 19; per poll loop 38.6 Ir vs 36 RAM. GCC keeps
  peripheral bases in registers, so S-6 is the main read path. Handler-call paths miss: E 291 Ir (150), E' 254 (10,
  needs write forms), D about 6.7 k per pop (a run exit per FIFO item), timer interrupt 10.5-13.4 k (5 k); the call
  is about 15, entry plus bookkeeping about 200. Memoization wins 6-12x on polls, ties on the weak point, loses
  where every read follows a watched write (GPIO 762 vs 534). Mark unwatched 13 Ir; watched 221 because it scanned
  the device's words (direct expire 25: the static table of dependencies.md). Idea 2 saves 4 Ir per read, costs a
  run exit per acting write; can't hold words with state-dependent read effects. Interest: -22 % Ir with the line
  off; design holes: an observed producer schedules its next change whatever its level; a lazy one must answer
  "did the line rise since t" or a pulse is missed. Oracle caught 3 real bugs. Guard: CoreMark +0.94 %, Cube
  +3.2 % (unattributed).
- R33 (human, 2026-11-21, input for rework item 3): the model API (public API) is designed to be ergonomic for
  agents, who write most model code, not only for humans. It has no special syntax for particular peripherals,
  only generic APIs: building blocks from which a model expresses its peripheral's special behavior.
- R34 (human): model roles as traits a model implements, named `MemoryMapped` (answers bus accesses at its
  windows), `Memory`, `BusMaster`, `MemoryAccessStage` (checks, delays or transforms accesses on a route), `Core`.
  Ports (lines, clocks, pins, requests) are connections, not roles. Open with the human: whether handlers take a
  narrowed context (declared reads and writes) or `&self`/`&mut self`; dynamic dependencies (`if x { y }`).
- Flags spike done (spikes/flags.md, branch study/rebuild-flags 8bd8825a4, worktree removed). Flags almost never
  cross a unit: no integer row loads a flag in generated code; 95-100 % of flag stores sit at unit ends and are all
  overwritten before a read (CoreMark 17 134 of 17 138). Dropping them (unsound bound): -8.7 % CoreMark, -7.8 %
  crc32, -8.5 % matmult, -10.4 % huffbench. A sound cross-unit hint reaches 0-40 % of those. Best real gain: lazy
  conditions in the Thumb front end (a condition after CMP/SUBS is a compare of the operands; IT skip as the
  inverse compare): -2.1 % CoreMark, -6.1 % huffbench, -3.5 % nbody; with the N pin -4.6 %, -9.2 %, -6.0 %.
  Sinking in-unit stores into slow paths: -0.2..-1.1 %. Packed NZCV loses on x86-64 (+9 % crc32 on paper), wins
  4 per full write on arm64. All oracles byte-identical. Proposal for the design: keep the representation (N, Z as
  result words, C, V as bytes); conditions from operands within a unit; the N pin; a cross-unit hint optional.
- R35 (human): ST-Q3 (S-3b, static declared read sets) reopened: it was chosen without seeing its cost to the model
  API (a narrowed context per view). Revisited with its options (record reads while a view runs, static, model-wide
  expiry); the lessons say "track dynamically what readers read; do not ask writers to declare what they write",
  which also rules out advance.md's declared write sets of planned entries. `RunClock` gets another name: "clock"
  already means a clock of the clock tree. Human: `CycleBudget` (now.md renamed).
  Human ok: option A (S-3d): reads recorded while a view runs (one OR per field read into the model's read mask),
  measured in the next spike; fields read and written as `*self.x` (`Deref` records, `DerefMut` notifies); views
  `&self`, handlers `&mut self`, no declarations; served values capped at the model's next pending entry instead
  of declared write sets (dependencies.md, advance.md, state-time.md S-3 updated).
- R36 (human): peripherals are lazy by construction: model code never sees a time or a current value; views are
  timeless and return values or timelines; handlers run on discrete causes (bus write, read effect, pushed input,
  one-shot timeline crossing) and change timelines relative to now; no recurring triggers; only timeline types
  evaluate. One term: "timeline" (not "block"). (The rebase was replaced by R37's `Now` and then by the operation record, round 2.)
  Holes left: bus-master writes to RAM, DMA arbitration (DMA feature spike), the rebase cost (next spike).
- R37 (human): deferred work is declarative, `#[when(expr)]` on the handler (a `Timeline<bool>` expression; the
  handler runs when it becomes true; kept current by dependencies, no plan or cancel). Handlers that need the
  framework take `cx: &mut Ctx`, whose only service is `cx.now()`, an opaque `Now` token for timeline operations
  (replaces the rebase). Warnings stay, but not through `Ctx` (mechanism open). H-A yes: discrete hardware state a
  handler decides on is a field set by a `#[when]` handler. DMA is its own mechanism, transfers (legacy planned
  `transfers.md`); the DMA spike runs before model-api.md is agreed. The walk's findings H-A to H-N are folded into
  model-api.md, advance.md, now.md, dependencies.md.
- R38 (human, the review round 1 questions, review/synthesis.md): all as recommended, except:
  - Q5: the core and its tightly coupled interrupt controller stay one model, as in legacy (FAILED_APPROACHES.md
    "A-core-scs-split": the exception pseudocode needs the NVIC/SCB state updated several times within one step:
    exception return, deactivate, tail-chain check, take; fault escalation; late arrival). So the `Core` role owns
    what its architecture's exception model needs synchronously (Arm: NVIC and SCB; RISC-V: the core-local CLINT or
    CLIC), interrupt lines are inputs of the core, and an external controller (a RISC-V PLIC) is an ordinary model
    with ports. Exception entry: Rust pseudocode inside the run (irq spike), compiled only if the 5 k target needs it.
  - Q9: allow MPL-2.0 for `dynasm-rs` if the license list doesn't have it yet; measure it and `iced-x86`.
  As recommended: Q1 the framework-core spike runs before the human agrees; Q2 `#[when]` takes one-shot crossings
  only (by type); Q3 triggers due at t run before the accesses at t (the accepted specs); Q4 a stream port for items
  with data, each item an argument of the handler; Q6 peripheral-specific timeline types in peripheral crates behind
  a sealed trait, only inline types (`Constant`, `Linear`) in the framework; Q7 decided: the interpreter as first
  tier with a threshold (startup spike), the flags proposal (flags spike: representation kept, conditions from
  operands, the N pin), ST-Q5 (pure views, read effects separate); Q8 reuse legacy's timeline library and `Ratio`, the
  L1 harness, format and `oracle-unicorn`, the SVD reader, the FP and exception pseudocode, `object`, each reviewed as
  it moves; Q10 the legacy crate policy and the `sim-iface` interface types carry over unchanged; Q11 restate the
  start-up target, add targets for F, G, I-M and `config` after the core spike, explain H mem's compile.
- Design review round 1, fixes (uncommitted; sizes per the review rule):
  - A, the operation record (large): dependencies.md rewritten: read and write masks per operation, multi-word,
    notification deferred to the operation's end, inputs read-only, member kinds checked by `#[model]`, `mem` bans,
    the exception's reason corrected (completeness), `masks-complete`.
  - B, order within one instant (medium): advance.md: a read sees what is due at its instant, a write comes before
    it (the accepted specs, R38 Q3), cascades bounded.
  - C, data between models (large): advance.md and model-api.md: one delivery mechanism (outputs delivered to
    read-only inputs, timelines with their end, pulls with one compare), streams for items, the agenda as the core's
    and the host's observations only.
  - D, expiry granularity (medium): caps per trigger from the handlers' last write masks; per-channel transfer progress.
  - E, timelines (large): model-api.md: legacy's library and `Ratio` reused, `Timeline<T>` one framework type with a
    closed set of forms (a view may switch forms), clocks passed so their reads are recorded, `after(&mark, n)`,
    sealed evaluation, operations return nothing about time.
  - F, transfers (medium): the runner inside the master's advance, progress as a timeline with `#[when]` handlers,
    arbitration state the runner's, `until`, pacing isn't interest.
  - G, the `Core` role (medium): model-api.md "The `Core` role"; the core and its tightly coupled interrupt
    controller one model (R38 Q5).
  - H, pipeline pieces (medium): pipeline.md: access attributes with their reason, faults with the core's payload,
    width and lanes on the route, aliases, P9 traps and helpers, semihosting, executable memory, stops in one row.
  - I, costs (sequence): targets.md "Where each target stands"; the framework-core spike before agreement.
  - J, reuse and hygiene (small to medium): reuse.md; invariants-not-enforced sections; hot paths named; stale terms
    and rows (pipeline.md, now.md, targets.md, benchmarks.md, guideline-check.md, README.md).
  - R39 (human): `Ctx` and `Now` (R37) are dropped: with the instant in the operation record they have no service
    left; handlers are plain `&mut self` with typed arguments (model-api.md).
  - Not fixed in round 1: how a model reports warnings; descriptor rings with an owner bit (named in model-api.md
    "Transfers"); memory access stages (FLASH and ICACHE features).
- R40 (human, 2026-11-22, "as recommended" to the 14 questions of review round 2, review/round2/synthesis.md):
  1. timeline forms are closed in the framework, superseding R22; a behavior the forms can't compose becomes a new
     framework form with its brute-force oracle;
  2. order within one instant (R38 Q3 restated): all writes first (every master, in master-port order), then what is
     due at the instant (triggers, transfer steps), then all reads and their read effects;
  3. R15 amended: compiling on the execution thread after the interpreter threshold counts as execution-thread
     work; workers stay for compile-ahead (R25);
  4. the `sim-iface` interface types are reshaped: no methods that hand model code an instant (`BitTime::at`);
  5. the protected L3 tests of the 8 accepted specs are ported to the new `Harness` by a reconciler, requirement IDs
     and assertions unchanged, checked mechanically;
  6. `map` and `zip` take closures over the value the framework hands them, never over model state; a form with a
     closure is served as a constant until its next change, never inline;
  7. a crossing on an input re-arms only after the model's handler ran; repeated edges of a periodic input go through
     `EdgeCount` or `Latch`;
  8. the interrupt target is 6 to 7 k with Rust entry and return; compiled entry is a later option;
  9. agreement rests on bench workloads; real models come with the CoreMark milestone and the NVIC feature;
  10. wait-state and cache costs are deferred to the FLASH and ICACHE features, each with a spike before its plan
      (a decision against R10);
  11. `#[model]` derives each handler's may-write set from its body; a handler calling a `&mut self` method the macro
      can't see counts as writing every field of its model;
  12. an acknowledge is a mark the transfer runner sets on the request timeline, not a stream item (changes R38 Q4
      for acknowledges; streams stay for data items);
  13. the core is exempt from R36, a named exception;
  14. next: the framework-core spike with round 2's findings as its case list, instead of a third paper round; the
      design is fixed from its results and reviewed once more before the human agrees.
- Framework-core spike done (spikes/core.md, branch study/rebuild-core 57b482a9e, worktree kept for a follow-up).
  Mechanisms 1 to 10 built in the design's shape; one hash in 18 configurations (eager reference, 1-cycle slices,
  served off, interpreter, compile-first, no S-6, snapshots mid-transfer), 37 spec self-checks pass, 12 real bugs
  found and each turned into a design rule. Met: A 38, B 44, C hit 18.5, C first read after W1C 196 per access, E'
  about 5 over RAM, E unconnected 152, hub 1 field 170, width flat (1 517 at 2 and 16 channels), D catch-up flat,
  interrupts T 4.4 k, C 5.3 k, T3 4.1 k, G 4.6 k, J 4.4 k (fail 7 k; 3 run ends each), CoreMark +0.006 %, no framework
  allocation. Missed by the mechanism itself: D 467 (150: the FIFO's arrivals taken in three times per pop), E with 16
  pins 542 (about 125 per changed pin: a view and a delivery per pin), hub 16 fields 565 (fail 500), view re-run 74
  (60), end of operation 10 (7). Transfers: a counter-paced beat ends no run, TC one run end per block; H periph 5.9 k
  per beat (2.3 k the guest's poll); F and TC dominated by the JIT recompiling per iteration (F 206 k, 24 k with
  compile-first and S-6 off), which also explains H mem's 117 k; H mem 1.6 M per block without a bulk path. Design
  changes listed by draft in spikes/core.md "What the design must change".
- Framework-core follow-up done (spikes/core.md "Follow-up", commits 98d80af86 to dc9ea92fb): D 467 to 341 (arrivals
  taken in once per operation; remains three short operations and the guest loop), E 161 unconnected, 175 with 1
  pin, 333 with 16 (pins as register fields, about 85 per changed pin, 50 of it the host attachment), hub 170 at 1
  and 16 fields (interest: a disabled core line runs no view), no steady-state recompile (the earlier F and TC
  numbers were S-6 learning flushing the whole cache; engine rule: invalidate only the learning site's unit, or
  learn a unit's sites in one batch): F 21 k, F list 18 k, TC 53 k; H mem 37.5 k per block with a bulk RAM-to-RAM
  path (exact against per beat). 22 configurations one hash; CoreMark -0.04 %; T 4.5 k, C 5.4 k. Design limit
  found: with interest off a pulse that rises and falls on a disabled line isn't pended (bench lines are levels); a
  disabled Arm interrupt still pends on a pulse, so interest off must keep a `Latch` over the line.
- R41 (human, 2026-11-22): targets restated to the measured floors of the design's mechanisms (core spike and its
  follow-up): D pop at most 350 (was 150), E acting write at most 175 plus about 85 per changed connected pin (was
  150). A D closer to 150 would need another mechanism (take-in, view, and effect as one operation) and its own spike.
- Design fixes after review round 2 and the core spike (uncommitted; sizes per the review rule): dependencies.md
  (constant ids, parts struct-of-arrays, `StoreReg` with changed-field recording, expired copies, `OpToken` and no
  stack, dedup by dependent id, interest with a `Latch` for pulses: medium); advance.md (the three phases as `Ord`,
  take-in once per operation, delivery into a lagging consumer, tournament trees, streams, the agenda by interrupt
  line, Mechanisms and invariant sections: medium); model-api.md (the timeline representation and `and_then`,
  `StoreReg` and parts, field outputs, transfers as built, model-owned RAM as `Window`, stages that remap, the bus
  error mapped by the core, the core's reset, debug and semihosting entries: medium); now.md (the built
  `CycleBudget` rules: small); pipeline.md (memory type attribute, storage-word shapes, the S-6 rule: small);
  reuse.md (seven rows corrected or added: medium); targets.md (measured statuses, R41: small); guideline-check.md
  (R22 superseded, stale rows: small). Not fixed: transfers with stream endpoints and descriptor rings, how a model
  reports warnings, memory access stages' cost (FLASH and ICACHE features).
- Design fixes after review round 3 (uncommitted): medium: interest off only while an interrupt is pending and
  inactive (dependencies.md "Interest", the Arm rule; the hub row to measure again); caps by derived may-write sets
  and by inputs' delivered ends (dependencies.md, advance.md); the store expiry as a dependent; streams staged to
  the operation's end with a bound of 8 per operation; agenda keys for `rxev`, reset, and trigger-driven host
  outputs; delivered inputs in the snapshot; `Window` as a member kind with page flags; stage answers (pass with
  latency or crossing, refuse with the stage's identity, RAZ/WI with an event, transform address or data); the
  timeline types' operations for R33; field outputs only where the level is the field (GPIO output mode); `and` and
  `or` with a closure run inside the view. Small: the budget stop, `stall_until`, `SimDuration`, the core's R36
  exemption written, `UartRx`, the block handler example, `sim-iface` reshaped, reuse rows, numbers, slice names,
  the per-access note, the S-6 rule chosen, proposed targets for F, G, I to M (to the human with the design).
- R42 (human, 2026-11-22, "go ahead" to both recommendations after review round 4): the hub write's fail number
  is restated to 600 (584 measured with interest on, the closest the spike came to the corrected interest rule; a
  configuration write, rare); no fifth paper round: the round-4 findings are fixed in one pass, the two that belong
  to a peripheral (GPIO field outputs by pin mode, TIM input capture of a periodic input) become required tests and
  design items of those features, every open finding is recorded as a required test of its feature, and the design
  goes to the human for agreement.
- R43 (human, 2026-11-22): two sources of change, each with one mechanism: discrete changes of state are plain
  fields with dependency tracking and `#[when]` triggers (served until the horizon); only a running count, and what
  derives from it, is a timeline (`Val`, `Lin`, `Per`; `Counter`, `EdgeCount`, `Elapsed`, a FIFO's drain count,
  `Sampler`). `Step`, `Flag`, `Latch`, `Delayed`, and the register-composition builder are gone: a ready flag or a
  delayed drive is a field a trigger sets, a flag is a count since a mark, and a view returns the register's
  generated struct (struct update syntax fills storage fields from the `StoreReg`), or a `Timeline` of it when a
  field derives from a count (model-api.md "Two sources of change", "Timelines", "Views").
- R44 (human, 2026-11-22): the design is simplified to five principles (principles.md): correct first, generic,
  MMIO a first-class concept, measured not assumed, the guidelines hold. No API contracts yet: laziness, dependency
  tracking, transfers, the interpreter tier, and the other mechanisms of the drafts are derived from measurements
  when a feature first needs them; the drafts (model-api.md, dependencies.md, advance.md, now.md, pipeline.md,
  reuse.md) and the spikes are evidence, not a contract. The work proceeds step by step: the core first (the
  CoreMark milestone), then peripheral by peripheral.
- R45 (human, 2026-11-22): commit the principles and the evidence, the rebuild commits squashed into one; "process
  and tooling" is a milestone of its own, in full (the cleanup table, AGENTS.md as a short map, FAILED_APPROACHES.md
  and the backlog cleaned, native builds with the sccache fixes and fewer profiles, the gate), before the CoreMark
  milestone.
- R46 (human, 2026-11-22): the milestone plan milestone-process-tooling.md is agreed: the human decides when
  `re-write` merges into `main`; the features in order, the process first; `legacy/` is tagged `legacy-final` and
  shrinks feature by feature, each deleting what it replaced; `ops/` goes: the backlog to `specs/backlog/` (next to
  `specs/planned/` and `specs/architecture/`), rewritten onto the rebuild's milestones, the capture queue to
  `specs/hardware/capture-queue.md`.
- R47 (human, 2026-11-22, with feature 1): the lead runs work in parallel wherever it is independent: tasks on
  different files in temporary worktrees, test writers next to implementers, review shares, extractors, fetches
  and spikes ahead of their feature, gates in the background; no locks between agents (process.md section 7,
  "Parallel work").
- Feature 1, review 1 of process.md v3 (11 findings), all fixed: large: no review above the task, so a feature
  review (and the same at the milestone) takes over the last review's duties (cross-task reading, surviving mutants,
  five sampled requirements, advisories). Medium: legacy deletion named in the plan (R46); the backlog, exit 3,
  dead ends, the capture queue, the Mechanisms section, the read against the code, and `docs/` word for word kept;
  the plan read an explicit exception to the medium rule; who runs which gate, rebase before the gate; the speed
  baseline updated by the merger, not by tasks; limits as numbers (two gates, 100 GB free disk) and the "no step of
  its own" rule restated. Small: test writer commits first, plan path, hooks named, an evidence row's source, one
  workspace per milestone; a "Replaced" paragraph. Next: a full second read (the large fix).
- Feature 1, review 2 (full; 12 findings), all fixed: large (a decision): cheaper-model implementers contradicted
  R13, so implementers are Opus and the trial is PR3-Q1. Medium: the gate limit enforced by `./x gate` itself and
  the disk floor by the worktree command (PR3-Q2); the task gate's speed check within the design's stated cost;
  the oracle-test check's range and where test writers commit, and test questions to the test writer or a
  reconciler; the implementer writes its unit tests and self-reviews, a missing oracle test goes to the test
  writer; tasks wait for the human's agreement of public API and docs; the feature gate again after the feature
  review's fixes; kept or dropped named (Limits list, public API definition, self-review, Cost:, phases). Small:
  section 10 lists the new rules and PR3-Q1/Q2, sources, R11 with the legacy passages. Four holes lay in review-1
  fixes, the rest not, so the R42 end rule doesn't apply yet. Next: a fresh reviewer reads the medium fixes.
- Feature 1, review 3 (the medium fixes of review 2; 6 findings, all in review-2 fixes), fixed: the speed check
  back to R14 (2 %, a larger slowdown to the human even when the design states it); the oracle check as a `git
  diff` from the commit of the plan's `Oracle tests:` line, written by the lead; test questions to a fresh
  reconciler (exit 2); surviving mutants per the testing guidelines; the guidelines' process pointers updated in
  feature 4; the gate slot and worktree floor added to milestone feature 3 (for the human with PR3-Q2). The
  first round to find holes only in the previous round's fixes (R42 needs two in a row).
- Feature 1, review 4 (the review-3 fixes; 6 findings, in review-3 fixes): the second round in a row to find holes
  only in the previous fixes, so the rounds end (R42) and the findings are applied without another read: only the
  lead writes `Oracle tests:` lines (the check fails on a change to the plan file) and updates every line a later
  oracle commit touches; the limits in implementers' briefs until feature 3; the guidelines' process pointers move
  with `ops/` in feature 5; 2 % at the feature tier; mutants only in the in-scope crate groups. Next: the human
  agrees process.md v3, PR3-Q1, PR3-Q2, and the change to milestone features 3 and 5.
- Human (2026-11-23) on process.md v3: (1) the process should be as lean as possible but catch design issues
  early; PR3-Q1 yes (a cheaper implementer on trial over the first feature, measured); PR3-Q2 asked back: why
  the limits?
- Human (2026-11-23): drop the limits (no fixed limit on parallel agents or gates; feature 2 measures two and four
  gates at once, and a limit returns only if measured) and do the lean pass: process.md v4 (159 lines, from 297)
  says what happens and who decides, with the early design catches in its own section; the how-to moved to
  process-howto.md for feature 4; milestone features 2, 3, and 4 updated. A large change: one full read next.
- Feature 1, review of v4 (full; 10 findings: 5 medium, 5 small), fixed: the read covers the plan, the coding
  guidelines' "Design quality and dead code" by name, and FAILED_APPROACHES.md, as an exception to the medium
  rule; spikes run a reviewed case list; requirement tests by the extractors and reconciler for a peripheral; the
  design in specs/ (PR2-Q6); a change to a principle to the human; the spike before the plan in the diagram; merge
  conflicts, gates in the background, questions only on changed decisions, captures by the human, leftovers before
  the feature ends restored; hooks in milestone feature 4; the evidence table moved to facts/process.md; the
  how-to's duplicates removed. Next: a fresh reviewer reads the medium fixes.
- Feature 1, read of the v4 fixes (2 findings, both in those fixes), fixed: the reconciler commits a peripheral's
  requirement tests and its commit counts for the `Oracle tests:` line (medium); the evidence table's header row
  (small). Next: a fresh reviewer reads that medium fix.
- Feature 1, read of that fix: accepted; two small text fixes (the diagram and the roles table name the
  reconciler for a peripheral's requirement tests). The review ends: no large fix open, every medium fix read.
- R48 (human, 2026-11-23, "ok"): process.md version 4 is agreed, with process-howto.md as the input for feature 4
  and the changes to milestone-process-tooling.md features 1 to 5. Feature 1 is done.
- R49 (human, 2026-11-23): feature 2 is scoped to the Rust build (build and test builds of the legacy workspace,
  measured in the container and natively); the gate's other tools, its container paths, the target triples, and
  the speed baseline move to feature 3. Native runs are capped by a systemd scope, not a container (human: "the new
  gate does not use the container"). Feature 2 plan v2 after the read of v1 (4 large, 5 medium findings).
- Feature 2, read of plan v2: 4 large findings, all in the native shared-cache mechanism (base dirs strip only a
  prefix; one shared server breaks the scope and "nothing left running"; target-path build state; plain cargo gets
  none of the settings), 3 medium (parallel rows not runnable as written; reuse: the tools are already pinned in
  env/versions.toml, and `git worktree remove` already deletes the in-tree target/, so task 4 goes; profiles not
  all measured), small line references. Per process.md 3.2 and 6, the unsettled mechanism gets a spike, not a
  third read: spike-native-cache.md (running), then plan v3 from its results.
- Native-cache spike done (spike-native-cache.md; worktrees and caches removed, nothing running): native dev build
  of the legacy workspace 91-97 s cold, 14 GB target/; a second worktree hits 69 % with one shared cache and saves
  ~3 %; SCCACHE_BASEDIRS does nothing for Rust in sccache 0.18; a fixed path per build (mount namespace) gives 100 %
  hits but saves only 10 % (dev) and 15 % (gate profile), because 216 test, bin, bench, and proc-macro units link and
  are never cached; one sccache server per command inside its systemd scope works and leaves nothing running; anon
  peak 5-8 GB per build at 8 jobs; two cold builds at once take twice as long as one.
- R50 (human, 2026-11-23, "plain native", recommended): feature 2 keeps plain native cargo without sccache or a
  namespace; `x` runs builds in a systemd scope; fewer test binaries per crate goes to the CoreMark milestone's
  design. Plan v3 written; its one read next.
- Feature 2, read of plan v3: no large finding (6 medium, 3 small), fixed without a second read (process.md 3.4):
  where native settings live (target-dir target/native, a repository linker script for mold, CARGO_HOME default,
  PKG_CONFIG_PATH only via ./x cargo), x's share functions reused, the scope stopped on SIGINT/SIGTERM, comparable
  rows (no sccache, fresh target, 14 jobs, anon peak, pinned to 95a1fcc85, container pair too), Unicorn's own rows,
  the "where a Rust build runs" mechanism row. Tasks start: task 1 and the test writer of tasks 2 and 4 at once.
- R51 (human, 2026-11-23): agents run tools only through `./x` ("or even better only ./x"), never `python3`;
  `./x` runs its own Python through `uv`; where `./x` has no command yet, `uv run --no-project`. Feature 3 gives
  `./x` a `uv` shebang and a command for the tool tests. Relayed to the two running agents; goes into every agent
  file (process-howto.md "All roles").
- Feature 2 tasks 2 and 4 done: oracle tests 012a7b5e9 (17), implementation a45029b85, task review (2 medium: no
  swap in the scope, PKG_CONFIG_PATH prepended; 2 small) fixed in 37eb5eb89, fixes read and accepted; oracle tests
  unchanged; 47 tool tests pass. No task gate exists yet (feature 3), so the tool tests stand in for it.
- Feature 2 task 1 done (measurements.md, d75c706c8): container and native equal within the noise (232 vs 251 s one
  build, 364 vs 351 s two at once, load 15-63 from other workspaces), 6-7 GiB anon peak, 20 GB target with
  incremental on. R52 (human, 2026-11-23): build Unicorn's C library once anyway (about 5 % of a build); the
  test writer of task 3 runs.
- Feature 2 tasks 3 and 5 done: oracle tests aa8a8fa10, 4fa0b80cd, 770a03eb7; implementation 175542384, review
  fixes 3d060a183 (lookup before the first change, explicit install flags, a missing .pc a one-line error);
  measurements fc94a38df: unicorn-engine's build script 43.4 s to 0.05 s, off the critical path of a full build.
  R53 (human, 2026-11-23): keep it for builds that center on oracle-unicorn (about 43 s sooner). The pre-legacy
  tool tests (test_bench, test_firmware) go to feature 3.
- Feature 2 feature review (2 medium: PKG_CONFIG_PATH reran Unicorn's build script on every switch between plain
  cargo and ./x cargo, fixed by one [env] value and a link into target/native; the lookup-order test; 4 small):
  oracle tests a610711f7, fixes 9fc42293a, 69ab12d0a, read and accepted, with one new medium in the race handling of
  replace_dir (1ae0e58a7), whose read found a hole in that fix again: the second round in a row with holes only in
  the previous fix, so the rounds end (R42); the race goes by a flock on the Unicorn build, with its tests.
- Feature 2 done (d6dfec2a6): the flock fix and its tests; oracle tests unchanged since a610711f7; the feature gate
  stand-in (no gate before feature 3): 70 tool tests pass. Measured: native builds equal to the container within the
  noise; Unicorn's build script 43 s to 0.05 s for oracle-unicorn builds.
- R54 (human, 2026-11-23): feature 3 rewrites the full gate now, every statement in the three tiers, natively,
  including the checks of the root Rust workspace, tested on fixtures until the CoreMark milestone creates it
  (recommended: the frame and the checks with users today). First: a map of today's gate (gate-map.md).
- R55 (human, 2026-11-23): GQ1 yes (the legacy-only tools move to legacy/tools/, deleted with the code they serve);
  GQ2 yes (the gate's disk floor 40 GB, revised from feature 3 task 8's measurement).
- R56 (human, 2026-11-24, "native now", against the recommendation to wait for a first user): arm-none-eabi-gcc
  15.2, QEMU, and testfloat run natively from feature 3 on, through ./x tools; the container image stays unchanged
  (its tag is the corpus key). Feature 3 design v2 after the read of v1 (1 large: the image's Rust layers have
  other users; 10 medium; 4 small); one more full read.
- Feature 3 design v3 after the second read (no large; 10 medium, 10 small, 7 in v2's fixes), fixed without a
  further read: allow-lists only from the base, the rest from HEAD; no task edits ENV_FILES (the image tag); a check
  registry (tools/gate/checks/) so tasks 4, 5, 6 touch different files; full file lists; crates_of as the one
  path-to-crate function; the task base after the rebase; links and Vale wider at the task tier; the wall-clock
  base in its own worktree; three firmware case kinds; an assumptions section. Tasks start.
- Feature 3 task 1: oracle tests d8a7645d0 (39); implementation b60469b40; task review (1 medium, 5 small) fixed in
  753d8106f; its read found the error handling incomplete (fixed e2bf423f0); that read found five more holes in the
  same handling: the second read in a row with holes only in the previous fix, so the rounds end (R42) and the five
  land as required tests without a further read. Oracle tests of tasks 2 (41d18e447), 3 (520ac7e04), 5 (f07c5d4f0,
  c92687533) are written; the milestone file names its feature plans (Plan: lines). Task 1 done: cd1a2ea8d.
- Feature 3 task 2 done: oracle tests 41d18e447 (19); implementation 36eb53eac; task review (1 medium: legacy
  fixtures left in tools/; 3 small) fixed in fa31c6781 and fae64b6eb (design text), read and accepted. Noted for the
  feature review: tools/gate/testdata/SOURCES.txt has no entries for native/ and rustfx/.
- DMA spike done (spikes/dma.md, branch study/rebuild-dma 9c8b48276, worktree removed; brief reviewed, 14 findings
  folded in). Every candidate exact against per-beat steps with all SRAM pages slow (19 configurations x 10 phase
  selections, debugger, snapshot, 1-cycle slices). H-C: page flags (store-only on read pages, the code-page byte
  test) win where the CPU rarely touches the transfer's pages: H periph 2.0 k vs 6.5 k Ir per beat, H ring 3.7 k vs
  7.1 k, F list 45 k vs 89 k per block, compute free while no transfer runs; the agenda per step wins where it touches
  them often: L 24 k vs 32 k per frame, a CIRC ring on the stack page 286 k vs 566 k (kernel 71 k). Break-even about
  14 CPU accesses per step interval. H-D: 2.0 k per beat without a run end (1.3 k runner bookkeeping); 250 needs the
  target resolved once per block, O(1) arbitration, no full refresh. H-E: per-channel expiry works; the write loops
  over active channels (3.5/5.8/9.5 k at 2/8/16). Five framework rules found (visibility at s+1, bus position moves
  with requester catch-ups, writes onto translated code are observed, list loads change the page set, bounded
  prediction for observed changes). Folded into model-api.md "Transfers". Human (ok to both recommendations):
  page flags only, the per-transfer switch to the agenda only if real firmware shows the losing cases; the 250 Ir
  target for H periph stays, its three changes built and measured at the DMA feature.
- IRQ spike done (spikes/irq.md, branch study/rebuild-irq 10434280d, worktree removed). A timer interrupt on the
  legacy base is 33.7 k Ir; the guest's code is 228 of it. The rest is machine work around 4 runs, 5 `on_event`
  calls, 10 instants and 10 plans: ISR store with its commit 7.8 k, `on_event` 7.0 k (entry 2.4, return 1.3, NVIC
  0.5), run ends 4.6 k, run loop and plans 4.4 k, timer event 3.4 k, core-call bookkeeping 3.2 k, line change
  2.7 k. Stops taken inside the run (return, entry at CPSIE, WFI) through the same Rust pseudocode: -4.6 %, net
  -1.1 k after the hook's cost; Zephyr kernel.timer -15 % per guest ms; guest state identical on 44 oracle images,
  10 Zephyr/Cube images, 13 L4 cases. Compiled entry and return priced at 4.5-5 k more; floor about 2-3 k. So the
  5 k target is set by the framework's per-event bookkeeping (runs, instants, plans, core calls), not by the
  exception code: input for advance.md (one agenda, no run per event). Its question "move core state out of tracked
  cells" is a legacy seam; the rebuild has no tracked cells, so the core's exception state is plain core state
  that generated code can reach (no human decision needed unless the design review says otherwise).
- Startup spike done (spikes/startup.md, branch study/rebuild-startup dee7a2131, worktree removed). Start-up code is
  cold (hello: 63 % of blocks run once, 56 % of instructions in blocks run < 70 times; S4 75 %/100 %); steady rows
  >= 99.7 % hot. Native compile 57-74 k per block; interpreter build 4-6 k (not 40 k); interpreter 230-450 per
  instruction; break-even 41-94 executions. Best on every row: (d) interpret until N executions, then native
  compile on the execution thread (s1 -30 %, crc32 -41 %, gpio -76 %, hello/S4 +1..+5 % vs lockstep); N 8-70
  within 3 %. Native-only at first execution +58..+64 % at start-up. Keeps compile_first() as the reference.
  Proposal: keep the interpreter as the first tier with a threshold. Not covered: invalidation-heavy images, the
  counter-based region former.
- Handler entries (human): generated by `#[model]` for the backend, a crate interface, never called by authors:
  one entry per register word and access kind with constants inside, flat arguments in registers (at most 4),
  the answer as one u64 in a register, `extern "C"` and no unwinding, small entries with the model logic inlined.
  Stable Rust allows only the platform convention; clobber sets read from the compiled entries is a later option.
  The served-value spike builds its handlers in this shape.
- E3 (compile unit) stays open, now with numbers (regions -13..-30 % compute, native compile 14-21x cheaper);
  options: blocks, loop regions, whole functions. Static whole-image translation dropped (human: an image holds
  data, code runs from RAM and gets overwritten); compile ahead (R25) only through the normal units, so a wrong
  guess costs worker time, never a wrong result.
- Unsafe in the native backend: none (lower/ forbids it; 0 unsafe added by both spikes). With B the naked asm
  adapters (int_adapters.rs) can go. The trust boundary moves from Cranelift + its verifier to our encoder and
  allocator, checked by the oracles and fuzzers.
- E-Q5 (human question): fork Cranelift with sim-specific changes, as a third option. The backend spike classifies
  each Native win as (a) stock Cranelift, (b) a change inside Cranelift, (c) own backend only; a fork spike follows
  only for the (b) items that carry the gap.
- Backend spike: a Cranelift `opt_level=speed` column added (regions off and on), since compile cost now runs off
  the execution thread (human question).
- R25 (H-Q1, H-Q2): compile ahead on workers, and several guest cores, are designed for, not built (documented
  only). R26 (H-Q4): the hot-data rules are design rules that reviews check. R27 (H-Q3): cachegrind L1/LL miss counts are reported on every workload,
  with address randomization off; after a few slices their variation is reviewed, then only the large workloads
  (start-up, system images) get a baseline check with a tolerance above that variation.
- Host resources (human questions): compile ahead on workers; several guest cores designed for, not
  built; cachegrind L1/LL miss counts per workload (deterministic) reported or checked; hot-data rules (one or two
  lines per access, fixed served-value record, no pointer chasing, dense code with cold exits out of line, large
  pages per host, no false sharing with workers). Splitting one single-core machine across threads doesn't pay.
- R24 (human): per-site specialization with a guard (an inline cache, after V8) is an option on the state and
  access-path axes; measured in the served-value spike (draft-state-time.md S-6 and its cases).
- R21 (human): a world clock with a configurable tick (default 1 ps); seconds only as a function of it;
  every clock, and so every model's time, derived from it. Proposal in draft-state-time.md T-1.
- R22 (human): served-value forms are not a closed set of kinds (step, ramp); new forms can be added later
  (Open/Closed). Proposal in draft-state-time.md S-1.
- R12 (P1): no early merge to main; the rebuild stays on this branch until a milestone.
- R13 (P3): cheaper model for mechanical work (text fixes, mechanical checks); Opus for design, implementation,
  logic review.

## Approach (agreed)
1. Fact base: chip, firmware, host costs, lessons (facts/ in this scratchpad).
2. What "correct" means: the firmware's observation points.
3. Measurable targets: cost budget per access pattern, accuracy statement per observation.
4. Design axes: execution level (added by the human: is Cranelift right, are we using it well, what does a
   compiled machine allow), time, state and JIT visibility, model execution and ordering, access path,
   core/IRQ/DMA coupling. Benchmark list first.
5. Paper walkthroughs, spikes on the riskiest mechanisms, design document for the human.

- R57 (human, 2026-11-24): the gate reads the allow-lists (coverage exemptions, boot set) from the working tree and
  flags every change to them in its summary ("allow-list changes"), instead of reading them from the base; this
  removes the bootstrap problem of a first or moved list. The base bug of the wrapped checks is fixed too.
- Feature 3 task 6 rulings (lead): the corpus manifest-failure check of statement 3 goes (the corpus builder already
  refuses a rejected build's manifest; one mechanism); the generated-files check restores every path git sees
  changed plus the outputs (the gate leaves the tree as it found it).
  Task 6 also edited gate.py, test_gate.py, test_merge.py, and legacy/tools/ beyond its file list (each needed:
  the removed statements' code, perf-baseline native, the legacy runner data), and deleted checks/legacy_wrapped.py,
  which task 7 was to remove.
- Feature 3 task 6 done: review (2 medium, 3 small) fixed in ed559ae1a; two reads found holes only in the previous
  fix (the generator stop, SIGTERM), so the rounds ended (R42) and the last two landed as required tests (020af5e12).
  Merged at 742059bc6. An implementer ran `pkill -f '^sleep 30$'` and `git rerere clear` (reported to the human).
- Feature 3 task 7: implementation f1081bbe6, fc26cd88d; the real `./x tools` builds QEMU 11.1.2 and testfloat and
  installs arm-none-eabi-gcc 15.2.1 (118 s, 1.6 GB; a rerun 1 s). Accepted deviations: a tools directory may name
  extra test packages in test-packages.txt (tools/hw: pyusb, pinned from env/python-requirements.lock), so its
  command line adds `--with`; tar archives unpack with the `tar` filter, since the `data` filter rejects an absolute
  symlink in the QEMU source (dead end for FAILED_APPROACHES.md, feature 5). Left over: LINT4-18 checks frozen
  copies, so nothing keeps the legacy model crates' clippy.toml in step (legacy cleanup); docs that describe the
  container gate (feature 4).
- Feature 3 task 7 done: review (4 medium, 1 small) fixed in 02f7243f6, d7affec9c and the test writer's f409ed44c,
  9ad447fef; the read found the root clippy.toml's bans untested (fixed 0386d5aad, accepted); thread_rng banned as
  the guidelines require (87f115eed: rand::thread_rng, rand::rngs::ThreadRng with allow-invalid, rand::rng). All
  tool tests pass natively (677, 94, 20). Next: task 8, the first real gate run, measured per tier.
- Feature 3 task 8 done (measurements.md): task 63 s cold, 2 s warm; feature 168 s; milestone 93 s; 4.3 GiB peak;
  6.2 GB disk (hardware/fw only). Findings: docs defects in the guidelines (14 legacy links, no
  specs/architecture/README.md, 3 Vale alerts; feature 4); the invariants check reads the planned drafts; misleading
  skip reasons (speed, cache-misses, wall-clock); the plans had no Oracle tests lines (the lead wrote them, 02c786eb2).
  The lead first kept the 40 GB disk floor; R58 dropped the disk check.
- R58 (human, 2026-11-24, after the feature review): `./x merge MILESTONE_FILE`, under a CodeHydra lock `main-merge`
  held from bringing main in through the gate to the push, so main can't move and the push always fast-forwards;
  `--plan` required at every tier; a plan with no `Oracle tests:` line fails; the disk check dropped; a task merging
  into the branch is gated again only when its rebase had conflicts (the feature gate is the backstop for a clean
  rebase); `./x merge` into main always gates. The result cache (proposed) is not needed then.
- Feature 3 feature review: 3 shares (A: 4 medium, 3 small; B: 5 medium, 4 small; consistency: 1 medium shared with
  A, 6 text); fixed in ac1a8bbf1 (oracle tests to R58), c54a15ef3 and 9a45ea0c4; all 817 tool tests pass; the
  Oracle tests lines moved to ac1a8bbf1. The feature gate fails only on links (14) and readme (no
  specs/architecture/README.md): the guidelines' texts feature 4 rewrites (an interim the feature 4 gate ends).
  Legacy tool tests that fail in legacy/tools (test_docs_api DOCS_11, 15, 20, 22-24, 45, 46, 49: the old root layout)
  are outside the gate (R5) and are deleted with the legacy code they serve (R55).
- Feature 3 review fixes read twice more: the merge lock's step (token, signals, undo) and empty milestone files
  fixed in ea382c4dd, 236530167; the last read found holes only in that fix again (HEAD moved during a red gate, a
  second signal during restore), so the rounds end (R42) and they land as required tests. The real ch forwards
  SIGINT/SIGTERM/SIGHUP to the step and releases the lock only after it exits (read in ch.cjs).
- Feature 3 done: last fixes 8878e0944, oracle line moved 403d770ad; the feature gate passes on every check except
  links (14) and readme, the guidelines' texts feature 4 rewrites (the recorded interim). 827 tool tests pass.
- R59 (human, 2026-11-24): a feature lead runs a feature for the lead (its design and plan, tasks, reviews, merges,
  feature gate), so the lead's context holds one line per task and the decisions; features use larger tasks where
  the work is text (one author and one reviewer per task; code keeps test writer, implementer, review). Feature 4 is
  the first run under a feature lead, in this workspace.
- R60 (human, 2026-11-24, feature 4 plan): the guideline rewrite (keep principles and gate checks, drop legacy
  mechanism names, no-interior-mutability a reviewer rule) and AGENTS.md's rules agreed; "no /tmp" is only an
  instruction in AGENTS.md (no TMPDIR set by x, no /tmp hook; the stop hook for background tasks stays); CLAUDE.md
  removed (human confirmed, knowing AGENTS.md loads only when no CLAUDE.md applies, so the session settings must load
  it). Lead: process.md and
  process-howto.md are deleted once specs/process/ holds them; ops/ paths stay until feature 5 moves them.
- R61 (human, 2026-11-24): bench/ moves to legacy/bench/ in feature 5; each later milestone or feature takes back
  the benchmark it first needs (CoreMark: coremark-port and the ./x bench rewrite; TIM, GPDMA, RCC/PWR, the first
  peripheral milestone: their scenarios); what none takes back is deleted with legacy/. The firmware corpus stays.
- R62 (human, 2026-11-24, feature 5 plan): the backlog table as proposed (112 items onto coremark, soc-boot,
  hardware-captures, ideas; 35 legacy-only dropped); deny.toml without legacy's duplicate skips; the 17
  FAILED_APPROACHES.md drops; CoreMark takes back embench-port with coremark-port; the link check widened to every
  Markdown file of specs/** and the 143 broken links repointed.
- Feature 4 done: 8 tasks (process, map, agent files, skills, guidelines, stop hook, measurement, and the two flaky
  merge tests fixed), every review and fix read; the feature gate passed in full at adef7711a. Every session now loads
  66 lines at start (872 before). Feature 5 starts its tasks with feature 4's text leftovers.
- Feature 5 done: 8 tasks (bench to legacy, FAILED_APPROACHES.md, the rebuild's texts, hardware specs' 143 links and
  the capture queue, the backlog in specs/backlog/ with ops/ gone, pointers and indexes, the link check's scope, the
  root deny.toml); its feature gate passed at 4a93b4776; the Sonnet implementer on trial (task 4): 0 gate failures, 1
  small finding.
- R63 (human, 2026-11-24): the cheaper implementer is adopted: Opus; small, well-specified tasks go to a cheaper
  model (Sonnet), and a task that fails its gate twice goes to Opus.

- Milestone review: three shares (code: 2 medium; text: 10 small; consistency: 2 medium, 3 small) fixed in
  82fc621b3, 194de63da, 0083f574d, fc0695b81; two reads found holes only in those fixes (env/ and legacy/ as tool
  inputs, the inventory markers), so the rounds ended under R42 (2f5f0187a, 56837a414, 74aa27bfc, de10ac267). The tag
  legacy-final exists locally on d646a121f.
- R64 (human, 2026-11-24, after the milestone's numbers): "our goal was missed, this is not a lean process at all";
  the process needs more than tweaking, it follows the wrong path; compact and start from scratch. Measured over the
  milestone (034bceca4..f311ee2ef, transcripts of this session): 134 agents; active agent-hours: reviews 3.1 h (82
  reviewer agents, the most of any kind), implementers 3.3 h, test writers 1.1 h, feature leads 0.8 h, measurements
  1.2 h, other 1.3 h, lead 1.4 h; Bash about 5.4 h of the about 12 h active (nearly half); model time generating code
  (implementers and test writers) about 2.6 h. Wall clock: feature 2 2 h 40 min, feature 3 about 17 h, features 4 and
  5 about 2 h each, milestone review 30 min. Output: about 3 300 lines of product code, 8 800 of tests and fixtures,
  4 400 of docs; 205 commits. The merge into main is not done (MT-Q1 stays open); the milestone's work stays on
  re-write as evidence. The timing script: facts/session-timing.py (run with the session's transcript directory and the
  milestone's start time).
- R65 (human, 2026-11-24, starting over): start over covers the process and the tooling; the first trial is this
  rewrite itself. Agreed: the lean process of specs/process/README.md (one author per feature, a design read and a
  diff read of one round each, `./x check` while working and `./x gate` once, one commit per feature, the human
  merges milestones with git) and the tooling of planned/lean/proposal.md. In the discussion: the gate checks the
  product, not the tools (the tool tests took 151 s of the last 187 s gate); tools carry tests only for silent false
  passes; Vale, `cargo deny`, `cargo machete`, and the doctests stay (each at most 3 s); mutation testing runs once
  per milestone; Unicorn's version is pinned in env/versions.toml and the legacy `l1` tool is built once from the tag
  legacy-final ("why not also use a cached version?"). The design read (one fresh reviewer, 10 findings) was folded
  in without a second read.
- R66 (human, 2026-11-24, the next milestone): a Cortex-M core that runs the compute benchmarks at 160 MHz
  (specs/planned/cortex-m-core/). Crates: `sim` (time, memory regions, the IR, the `Isa` and `Executor` traits),
  `sim-engine-interpreter` (later `sim-engine-jit` beside it), `sim-isa-armv8m` (the architecture, everything
  DDI0553 defines), `sim-model-cortex-m` (the implementation, everything the M33 TRM adds); the source document of a
  behavior decides its crate. The IR: `u32` temporaries and slots (the pc a slot), 17 computing ops chosen by "the host
  does it in one instruction and composing it costs many ops", `Load`, `Store`, `Charge`; units are graphs of guest
  instructions with `Branch` inside, `Goto` and `Sync` out; system instructions lower to slot writes, halting and
  sleeping are an execution-state slot. In the discussion: no CLI and no semihosting yet (tests read the state);
  integer only, Embench with soft float; a clean design first, the author may copy from legacy where it fits; the
  competitor benchmark against QEMU, Renode, and Unicorn is part of the milestone (`./x bench`, Renode back in
  `./x tools`).
  The model layer (ports, connections, several active models) is not built and gets no target picture: it is
  designed milestone by milestone from the first peripheral on, each step measured; the discussion's sketch (typed
  ports `Value<T>`, `Stream<T>`, `Request<Req, Resp>`, handlers per port, domains, bounds) is not a decision.
  Feature 1's design read (14 findings, one large) answered by the human: `sim::Core<I>` holds the ISA (with its
  costs), its registers (`Isa::State: Registers`), the `AddressSpace`, and the budget; `Executor::run(&mut self, &mut
  Core<I>)`, the executor owning its cache; `Isa::translation_key` and `translate(&impl Code, key)`, `Code::fetch(addr,
  width)`; the L1 vectors that count are the integer ones without an exception outcome; code only from read-only
  regions is this milestone's limit; no op-mix recording; the competitor metrics are host instructions and the
  real-time factor, counted between the benchmark's own triggers, one run each.
  Feature 1's diff read (one large finding) answered by the human: the pc is no slot but a field of `CoreState` beside
  the words, which the IR can't name (reads are constants, only `Goto` and `Sync` set it), changing "the pc a slot"
  above; the speed check joins the gate with feature 4's benchmarks; the author's "tests" commit held the whole
  implementation with seeded defects, accepted with expected outcomes per conformance case as the remedy.
  Feature 2's design read (2 large, 13 medium and small, 4 questions), decided by the lead while the human was away,
  each within the agreed decisions: IT blocks end their units, keeping feature 1's contract (the faster way is ideas.md
  B-jit-it-blocks-in-unit); EPSR.T a slot and part of the key; instruction exceptions through the `Exception` slot and
  memory faults through `RunEnd::Fault`, both mapped by the core; CLZ cost measured in feature 4; one feature, `dsp`
  dropped, `priority_bits` the config's one option.
  Feature 2's diff read and feature 3's design read, decided by the lead the same way: the STREX override kept
  (DDI0553 §E2.1.125 lines 11-19; capture-queue item 10; the reviewer's view too); by the source rule, TakeReset, the
  BKPT rule (halting debug or HardFault, §B13.4.1), and the exception kinds of faults move into sim-isa-armv8m, with an
  access kind added to `sim::Fault`; a fault the guest can't cause on silicon (a write to read-only memory, code in
  RAM) stops the core as "unsupported"; the ELF loader is an adapter in `sim` with the machine named by its caller;
  the start and stop triggers on our core are feature 5's design.
  Feature 4's design read, decided by the lead: the speed check fails only on a regression over 2 % (R14), an
  improvement is reported; the benchmark ELFs build natively (R56), keyed by the port, the commits, and the compiler,
  not in the corpus, whose key holds the container's tag; `CPU_MHZ` 1, a workload, never a score; CoreMark checked by
  its exact output lines with crcfinal from a host build; the translation cache gets a fixed-seed hasher (foldhash) so
  callgrind counts repeat; targets recorded: the benchmark tests under 60 s, the speed check under 30 s.
  Feature 3's diff read, decided by the lead: `CLOCK`'s compile-time check stays under the coding guidelines' own rule
  (no zero-cost type rules out a frequency above 10^12 Hz; Rust has no nonzero literal); `PriorityBits` becomes a type
  of 3..=8 instead of a compile-time check; a fetch from an Execute-Never address is MemManage IACCVIOL.
  Feature 5's design read (2 large), decided by the lead: the trigger `BKPT`s move into feature 4's ports (feature 5
  can't edit feature 4's tests), with `CortexM::resume` added to feature 3; QEMU and Renode stop at GDB breakpoints on
  the `BKPT` addresses, since both escalate a `BKPT` to HardFault (measured); a spike first, the round trip under 1 %
  of a window; the host's perf (`linux-tools`), its version recorded with each result, since no perf is pinned and
  `./x perf` runs in the container; a larger `CPU_MHZ` for the bench build than for the gate's tests.
  Feature 4's diff read, decided by the lead: the speed check uses the host's valgrind, a documented prerequisite whose
  version the baseline records (a different version fails loudly), no pin; the startup gets fault vectors that end a
  run as failed, for feature 5's simulators. For the human on return: the crcfinal oracle was a host build of the
  downloaded CoreMark run in the dev container (repository mounted, network open).
  Feature 5's spike missed its target with GDB breakpoints on QEMU (its windows 3.7 to 22 times longer); decided by
  the lead: QEMU signals the triggers from a handler through semihosting, Renode breaks on its DebugMonitor handler's
  own page, the handlers' few dozen cycles reported as their share of a window; `CPU_MHZ` 600 and CoreMark at 3 000
  iterations for the bench build, its crcfinal from QEMU, Renode, and Unicorn agreeing; 3 rounds (about 1.3 h).
  Feature 6's design read, decided by the lead by the cleanup table's rule: delete only what this milestone replaced
  (sim-ir, sim-engine, sim-isa, sim-loader, the bench parts features 4 and 5 took back); sim-isa-thumb (its FP
  pseudocode), the S2 to S4 and P1 to P4 scenarios, and legacy/tools/bench stay. For the human: the tag legacy-final
  exists only locally (not on origin); pushing it is the human's (rule 8).

- R67 (human, 2026-11-25, after the milestone cortex-m-core): delete the tag legacy-final; `./x tools` builds `l1`
  from its commit d646a121f (an ancestor of re-write), and the current docs name the commit. `./x mutants` points
  cargo at the source tree's linker by its absolute path (tooling.md A-mutants-linker-exec, done). The agent
  worktrees of the milestone are deleted (their commits are squashed into its six).

- R68 (human, 2026-11-25, "yes"): `./x bench` measures on a quiet machine (feature 7, bench-measurement.md):
  host instructions of all threads and of the emulation thread; the real-time factor from wall time minus the
  emulation thread's run delay; an idle check of every other CPU in place of PSI; one round for our core. Measured
  first (CoreMark, one round, slowdown against idle): other cores busy ours 1.51x, QEMU 1.59x, Renode 1.50x, Unicorn
  1.44x; SMT siblings busy 1.46x, 1.85x, 1.58x, 1.79x; the run's own CPUs busy 2.10x, 2.02x, 148x, 4.8x; CPU time grew
  with wall time under the first two, PSI stayed near 0; host instructions unchanged in all. Idle, CPU time over all
  threads equals wall time but for Renode (1.7 to 1.8 times: its .NET threads).
  Then (human): the competitors are measured once and reused, keyed by the machine, the tools, the ELFs, and the
  method, with a QEMU canary against drift; a normal `./x bench` measures our core alone.
  Feature 7's design read answered by the human: the real-time factor is plain wall time, no run-delay correction
  (Renode's emulation thread hands off to its own timing thread about 12 000 times a second, so the correction
  would subtract waits R15 counts); quiet-machine checks refuse a disturbed run instead, their limits set from a
  measured idle background; the competitors' reference numbers live in the repository (`bench/reference/`, written
  by `./x bench-reference`, committed and reviewed like speed-baseline.toml); a table mixing measurement dates is
  fine, each date shown.
  Then measured by the lead (our core's speed runner, CoreMark, CPU 12): other cores busy with a cache-heavy load cost
  0 % at 1 core, 7 % at 2, 16 % at 4, 38 % at 6; heat dominates (idle right after load 22 % slower, recovering in about
  2 minutes; 3.3 GHz at 100 C under another workspace's load). Agreed by the human: a clock check (the window's cycles
  over its time, against a calibrated idle clock), a cool-down before each benchmark, the other-CPUs limit loosened;
  the numbers from a curve the lead measures with cool-downs once the author is done.
  Then (human, "yes"): beside the measured real-time factor, an estimate at nominal clock: guest time over the
  emulation thread's host cycles divided by the calibrated idle clock (robust against heat and turbo, counting stalls).
  Feature 7's diff read answered by the human: the canary's instructions match within 1 in 10^5 (QEMU and Unicorn
  vary by up to about 6 in 10^8); the per-window clock check and the estimate at nominal clock apply to our core only
  (this host lets perf count user-mode cycles only, which reads low for Renode's kernel time), competitors get the
  cool-down's calibration before each benchmark and the quiet checks.
  The lead's curve with cool-downs (our core's CoreMark speed run, CPU 12): busy other cores change host cycles by at
  most about 4 % (cache-heavy or compute-only alike) and lower the turbo clock by 5 to 6 % at 1 core, 7 % at 2, 13 % at
  4, 22 % at 6 (idle 4.41 to 4.47 GHz). The human chose OTHERS_MAX 250 % of one CPU and CLOCK_DROP 12 %; the
  competitors' wall time carries up to about 10 % uncertainty, stated in the table.
  Then: four reference attempts refused (another workspace's job; a borg backup; idle sibling spikes up to 38 %, the
  limit 20 %), so one refused run discarded about 180; the human: a refused run is repeated after a cool-down, up to
  3 times, the limits stay. The calibration settles when the medians of its 2-minute span's thirds agree within 1 %
  (single runs scatter 4.5 % idle).

- R69 (human, 2026-11-25): the progress overview comes back as the skill `/progress` (`status` is now a Claude Code
  command): the milestone files of specs/planned/*/README.md with their features' status, and the backlog.

- R70 (human, 2026-11-25): the routine `./x bench` counts our simulator's host instructions only, with no quiet
  check, cool-down, calibration, or canary (instructions didn't move under any load, R68); `./x bench --timing` adds
  the real-time factor with feature 7's checks; the QEMU canary is replaced by the reference's idle clock (within
  3 %); the method key covers only the code that produces the reference's numbers; "sim" in place of "ours"
  everywhere, since the reference is recorded again anyway (feature 8, bench-routine.md).
  Feature 8's design read answered by the human: the routine run matches only the key parts that affect instructions;
  one counter for the gate and `./x bench` ("can't bench also be used as the gate?"): the gate's speed check counts
  our simulator's instructions with perf on the gate build, all 20 benchmarks, replacing callgrind (R66's speed check);
  `./x bench` is the comparison with the competitors on the bench build; the idle-clock limit of `--timing` is measured
  over several calibration sessions, above 3 % back to the human.
  GitHub's hosted runners expose no hardware counters (runner-images issue 4974; Azure VMs); the human: stay with
  perf, a CI would need a self-hosted runner, stated in the process README's Limits.
  Then (human, "yes"): the tool tests had grown past R65's rule (test_measurement.py 603 lines, 51 tests; bench.py
  1086 lines), mostly from diff-read findings the lead passed on; feature 8 prunes them to the silent-false-pass rule
  (under 20, each naming the silent wrong result it guards) and halves bench.py; the lead holds later reads to the
  rule: a finding asking for a tool test names the silent wrong result it prevents, or is dropped.
  Then (human, "yes"): no `--timing` flag; every `./x bench` counts instructions, cycles, and wall time and shows the
  real-time factor only for runs that passed the quiet and clock checks ("-" with the reason otherwise), never
  refusing a run, using the reference's idle clock (no calibration); only `./x bench-reference` calibrates.
  Feature 8's diff read, answered by the human: delete reference.py's dead code and record the reference again; cut
  bench.py and reference.py further toward 540 lines (797 after the first cut).
  Then (human): adding a simulator or a scenario must not re-record existing ones: one key per reference entry
  (simulator, benchmark), a shared core plus one adapter module per simulator; `./x bench-reference` measures only
  missing or stale entries.
  Lead: a competitor's real-time factor shows only when the whole machine key matches (a battery run would otherwise
  sit beside AC-power competitors); its instructions show when the instruction-affecting parts match. The tool code
  ended at 819 lines (target 540): the author found no further cut without removing an agreed mechanism.

- R71 (human, 2026-11-25): commit titles follow Conventional Commits (`type(scope): summary`, imperative, at most 72
  characters; the feature and decision ids in a `Refs:` trailer), in the process README "Commit messages"; the
  milestone's nine commits on re-write were re-titled before the merge (contents unchanged; the citation
  e943be7ce became 13e771fc7, the same feature 5 commit re-titled).

- R72 (human, 2026-11-25): wasm as the IR with Wasmtime (Pulley, Winch, Cranelift) is out; R29 stays (our own
  backend per host). The human paused feature 9 to look for an approach the rebuild hadn't seen: one IR for the
  interpreter and the JIT, model code compiled into it. The lead's web research first proposed copy-and-patch and
  Cranelift without checking this log (both out by R29); then the wasm spike (spikes/wasm.md, study/rebuild-wasm
  c62a43ef6): Cranelift's code runs at 5.1 to 6.5 host instructions per guest cycle on the compute kernels (legacy
  5.3), Winch 3.5 to 5 times slower, Pulley 10 to 16; but a unit costs 1.65 to 2.56 M host instructions to compile
  on Winch and 6.9 to 7.6 M on Cranelift against 57 k for our own backend, mostly a fixed cost per wasm function
  inside Wasmtime, so compiling pays off after 800 to 3 100 executions instead of 41 to 94. FAILED_APPROACHES.md
  records it.

- R73 (human, 2026-11-25): calls into model code are made as cheap as possible and rarely needed; inlining model code
  into guest code is no goal. The wasm spike inlined a Rust timer compiled to wasm (33 host instructions per acting
  write, 65 called) against 291 measured by the mmio spike, most of which is framework bookkeeping; a direct native
  call (the handler's state baked in, the budget and pinned registers callee-saved, a typed entry per handler, its
  fields read and written declared rather than tracked, plain register semantics emitted as IR) is estimated at 30
  to 50. The first peripheral milestone designs it.

- R74 (human, 2026-11-25): one evaluator of the IR. The human wants no two mechanisms that evaluate the IR (an
  interpreter and a JIT). The handlers spike (spikes/handlers.md, study/rebuild-handlers 6eed38243): the ISA's one
  lowering emits parameter holes for the fields it doesn't branch on (register numbers, immediates) and register
  access by a run-time index; the form key is the holed IR; our own backend compiles a handler per form at its first
  use (about 19 k Ir, 3 k per instance), and the handlers run as threaded code. 393 forms cover the 20 benchmarks
  (1 019 the whole T32 space outside IT blocks); 10.5 to 24.8 host instructions per guest cycle against the
  interpreter's 144 to 336, exact on all 20 benchmarks and the conformance suite with slicing. Decided:
  1. The handler tier replaces the interpreter, which is deleted; the backend is the only evaluator of the IR, and
     the conformance suite's reference evaluator stays the test oracle.
  2. For now only the handler tier; a block tier may come later, and only with register and flag allocation across
     instructions and regions (the spike's block tier without them gained 15 to 36 % at 113 k Ir per block, a
     break-even of 1 200 to 2 000 executions against the handlers; FAILED_APPROACHES.md).
  3. The parameter contract between ISA and backend (holes, register access by index, one instruction's form and
     its values, the key's slots) is the direction; its API is agreed in the milestone's design note.
  4. The encoder stays dynasm-rs (x86-64 and aarch64); our own encoder is measured only if a block tier makes
     compile cost matter.
  5. Feature 9 of cortex-m-core (the interpreter's speed) is dropped: its note, its row, and its author's worktree
     are deleted; the interpreter it would have sped up goes.

- R75 (human, 2026-11-26): instructions are described once, following DDI0553, and the backend compiles one handler
  per instruction. Arm publishes no machine-readable M-profile specification (the research of 2026-11-26: only the
  DDI0553 PDF, whose notice forbids reproduction; the A-profile packages are proprietary or carry no pseudocode), so
  the descriptions are our hand translation of the pseudocode, exported locally and never committed, citing section
  and page. The descriptions spike (spikes/descriptions.md, study/rebuild-descriptions ad6d845f7): sixteen
  instructions, 42 encodings, all 1 109 L1 vectors of them pass; IR 5 to 20 times today's lowering without
  specialization. Decided in the discussion that followed:
  1. Core state and options are declaration structs with `#[derive(CoreState)]` and `#[derive(Options)]`; the pc is
     slot R15 holding the current instruction's address, and a read of R15 gives it plus 4 (`R[]`).
  2. An instruction is a struct of its arguments with an `#[instruction(isa, cost)]` impl: an `#[ir] fn operation(&self,
     isa)` and `#[encoding(pattern)]` decode functions in plain Rust on numbers returning `Ok(Self { .. })`,
     `Err(Decode::Undefined)`, or `Err(Decode::Unpredictable)`; decoding never reads core state.
  3. `#[ir]` is the one way to write IR: Rust syntax (if/else and if expressions, let with tuples, operators, calls,
     constant-bound for) translated into a const IR; state as `isa.state.x`, options as constants of the core, memory
     ops. Roots (operations, step, reset) are typed `Ir<Context, In, Out>`; helpers are inlined const fns.
  4. Helpers exist exactly where DDI0553 defines a shared function with logic beyond one op, as `#[ir]` methods of the
     ISA; a single op is written as the op; context-free IR waits for memory views.
  5. The ISA's `step` (T bit, condition test, the operation, ITAdvance) and `reset` (TakeReset) are `#[ir]` methods
     of the `Isa` trait; the condition test is in the step, with the out-of-IT-block case first.
  6. Unpredictable: the ISA reports it, the core model resolves it, after the step's condition test (§E2.1.229).
  7. Shared functions are inlined; no specialization; no translation key; decode tables are computed at compile time
     in the ISA crate (16-bit one table, 32-bit tables of tables, the most specific pattern wins), decode results
     cached by instruction bytes.

- R76 (human, 2026-11-27): the execution design re-opened from a clean sheet, during feature 2's design read: no
  generic IR; Armv8-M translated directly to x86-64 with as few host instructions per guest instruction as possible,
  the guest's registers mapped statically to host registers, and x86's flags reused for Arm's. Decided:
  1. Of handler-tier feature 1 (ac3ca998a), the decode half stays: the instruction struct, `#[encoding]` with its
     patterns and plain-Rust decode functions, and the decode tables computed at compile time. The IR half goes:
     `#[ir]`, the description IR, `step` and the helpers as IR, and the reference evaluator. Each instruction gets an
     emitter in x86 assembly (`x86!`, a thin wrapper over dynasm-rs) in its `#[instruction]` impl, a Rust function
     given the block's context (the register map, whether its flags are read, whether C is inverted, IT); what
     `step` did becomes the translator's block code; helpers are Rust functions emitting x86 sequences.
  2. The translator is the only executor; a block is compiled at its first execution, with no interpreter tier.
  3. Only x86-64 hosts for now; aarch64 is deferred.
  4. Firmware-observable behavior is identical to hardware; the core state needs to be exact only at block
     boundaries (a run stops at the first block boundary at or after its deadline).
  The budget's width (32 or 16 bits is enough) frees no register on x86-64; in memory it costs the same two
  instructions as in a register (pinned.md) and frees one for guest state.
  The direct spike (spikes/direct.md, study/rebuild-direct 8e76f13d7): today's decoded `Instr` to x86-64 with
  dynasm-rs, compiled at first execution; CoreMark and the 19 Embench kernels at 2.5 to 3.9 host instructions per
  guest cycle, compile included (interpreter 133 to 301, handler tier 10.5 to 24.8, legacy JIT 5.3), exact against
  the interpreter on all 20 and on 60 runs split at random deadlines; 14 to 28 k host instructions to compile a
  block. Decided on its results (human, "go ahead"):
  5. Flags are stored at every block end (variant a; EFLAGS across blocks lost on 19 of 20 rows by 6 to 55 %, partly
     because the spike's slow paths needed them in memory: re-measured once slow paths are calls).
  6. A static register map: R0-R7, SP, LR in host registers across blocks; a per-block map only if a profile points
     there.
  7. The cycle budget in memory (a register gained 0 to 3 %).
  8. Slow memory paths are calls from generated code into the address space, not interpreter steps; guest memory
     isn't mapped at fixed host addresses.
  9. Every instruction is translated, with no interpreter fallback; the interpreter stays only as the benchmarks'
     comparison until the switch deletes it; the oracle for instructions is the L1 vectors.

- R77 (human, 2026-11-27): the lead runs features 2 to 5 of the translator milestone without the human's
  supervision, with standing permission to decide, each recorded here with its reason for the human's later review:
  1. public API additions that follow R76 and the design reads; a change to a design decision waits for the human;
  2. findings that change a mechanism, when the fix follows DDI0553, the M33 TRM, or the measured spikes; reversing a
     decision of the human's waits;
  3. edits, made by the lead in the author's worktree, of a test another author wrote, only where a decision of the
     human's or a later feature makes its expected outcome wrong; never the L1 vectors or other oracle data;
  4. new compile-time checks and cargo-deny skip entries a feature needs, each with its reason.
  Anything else is parked: recorded under "Open", the work depending on it skipped, independent work continued.
  Feature 4's classes run one after another (parallel workspaces are the human's call). Merging into main stays the
  human's.

- R78 (human, 2026-11-27, decided ahead for features 3 to 5):
  1. Options now: Armv8-M gets a `dsp` option, read at translation; the DSP instructions (SMULBB, SMLABB, UXTAB,
     UXTAH in the benchmarks, the rest with feature 4) raise UNDEFINSTR when it is false; the Cortex-M33 sets it.
  2. BKPT: its effects declare it unconditional, so the block code emits no condition test for it; it ends the run
     with a breakpoint raise kind that the core model resolves (halt, as today).
  3. Feature 5 deletes the lockstep property test with the interpreter; afterwards the oracles are the L1 vectors, the
     benchmarks' self-checks and cycles, and slicing.
  4. Feature 4's classes run as parallel subagents (one author per class, each its own feature and worktree) where
     they don't depend on each other.

- R79 (human, 2026-11-27): the crcfinal oracle of cortex-m-core feature 4 (a host build of the downloaded, pinned
  CoreMark commit, run in the dev container with the repository mounted and the network open) is acceptable: pinned,
  well-known sources may be compiled and run to obtain an oracle value; the value in
  bench/firmware/coremark-port/expected.txt stays.
- R80 (human, 2026-11-27): clean cuts. A feature takes the simplest path to its own "done" and deletes what it makes
  obsolete in the same commit; nothing is carried for a later feature to delete; only a milestone's end has to
  match its design (process principle 7). In handler-tier, feature 3 deletes the description IR (`#[ir]`,
  `operation`, `sim::desc`'s IR half, the reference evaluator, the described test ISA, feature 1's ported
  conformance cases); the interpreter, the old decoders, and the lowering stay as the oracle until the switch.
  L12's optional `operation` is replaced by the deletion.

## Lead decisions under R77
(Each with its reason, for the human's review.)
- L1 (feature 2, decision A): the five feature 1 CASES rows of encodings the core model now resolves (LDR T4 and
  STR T4 writing back the transfer register; LDM T1, POP, PUSH of no register) removed by the lead, the human
  approving; the author's test checks they decode with their named case.
- L2 (feature 2, R77.3): CASES rows LDM T2 and STMDB T1 of one register removed by the lead, the human approving
  (the classifier blocked the edit); the M33 transfers the single register [100230 r1p0-08 §C.4 p.122], a
  OneRegister case resolved as execute.
- L3 (feature 2, R77.1): the API extras the diff read found (`with_block_cap`, the engine's `Stats`, `with_arena`,
  `code_range`, `require_bmi2`) under `#[doc(hidden)] __private`; `AddressSpace::host_regions` in place of
  `regions_mut`; `Armv8m::with_unpredictable` and the table types public, since the core model builds them.
- L4 (feature 2, R77.2): `x86!` checks flag-writing mnemonics by an allow-list of flag-keeping ones, prefixes
  included; a deny-list missed `lock xadd` and `ucomiss`.
- L5 (feature 2, R77.4): the arena between 1 MiB and 2 GiB, else `InvalidInput` (rel32 jumps; the largest block
  takes under 1/8 of 1 MiB); `Translator::new` fails without BMI2.
- L6 (feature 2): valgrind on the engine's property tests with 8 cases, not 256 (256 ran past 34 min on the first
  test under `--smc-check=all`); the lib and unit binaries in full; 0 errors in each.
- L7 (feature 3, R77.1): `Armv8mConfig::dsp` (R78.1), resolved by an effects mark in `plan()` as UNDEFINSTR after
  the condition test, one mechanism with the UNPREDICTABLE cases (design read 5); the scope taken from the
  benchmarks' `.text` mnemonics, every encoding of each.
- L8 (feature 3, under R76): feature 1's four conformance cases that needed cost, `charge`, or `Sync` stay out;
  they run on the reference evaluator R76 drops; the engine's tests and the slicing property cover the budget and
  the stops.
- L9 (feature 3, R77.1, design read 4b): BKPT ends a run as `RunEnd::Breakpoint { pc }` (`Raise::Breakpoint` in
  `BlockOut`), not as an `Exception` variant, since it has no exception number or syndrome; `CortexM` writes the
  halt or `DebugEvent` into the state, as today's lowering does.
- L10 (feature 3, R77.1, design read 7): `testing::cpu_only_on<E: Executor<Armv8m>>(elf, executor)` beside
  `cpu_only`, a dev-dependency of the model crate on `sim-engine`, and `examples/bench.rs --executor translator`,
  for the benchmark comparison and the first numbers.
- L11 (feature 3, R77.3): the lead committed edits of feature 1's and 2's tests (5f064ac3e in the author's
  worktree): the `dsp` field, `RunEnd::Breakpoint` in their matches, CPSIE for REV as the undescribed instruction,
  CBZ and CBNZ among the misplaced ones. Also the lockstep property drawing `dsp`, and the benchmarks run on both
  executors: these two extend the tests the note requires rather than fix a wrong outcome, a reading of R77.3 for
  the human's review.
- L12 (feature 3, R77.1; its first half replaced by R80): `operation` optional in `#[instruction]`, as feature 2's agreed API states
  (`InstructionEntry::operation() -> Option<Ir>`; the reference evaluator raises UNDEFINED without one), so the new
  instructions get no description-IR operation that feature 5 deletes; `Unpredictable::CompareBranchInItBlock` and
  `ExitReason::Breakpoint` named.

## Open
None.
