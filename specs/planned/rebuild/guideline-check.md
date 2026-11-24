# Guideline check of the design so far

Status: a self-check of the drafts against the coding guidelines' design rules, by name, after the human noted that
the design phase doesn't follow them. It names where the drafts break a rule and what fixes it. The overall design
review checks these rules by name again (specs/process/README.md).

## One mechanism per concept
| Concept | Mechanisms the drafts propose | Verdict |
|---|---|---|
| **"something changed, who depends on it"** | write marks that expire served values (state-time S-5); access resolution's dependencies that invalidate compiled units (pipeline P3); "observed" bits on outputs (mmio idea 11); clock and input writers that expire served values (S-5); the code-write invalidation of the engine | **broken: five mechanisms for one concept. Reworked: dependencies.md.** (Per-site guard misses (S-6) are profile data, not a change of a fact, and stay with access resolution.) Fix: one dependency mechanism. A source (a state field, an input, a clock, a configuration item, an interest bit, a code page) has one writer; a dependent (a served value, a compiled unit, a trigger) registers on its sources; the writer notifies its dependents, and each dependent kind reacts through one small trait (expire, invalidate, re-run). Open/Closed: a new dependent kind is a new implementation, not a new path. |
| **deferred work** | scheduled events; the catch-up of a lazy model (S-5); the effect queue (mmio idea 5); legacy's posted stores | **at risk: two to three. Reworked: advance.md.** Fix: one lazy advance per model that processes everything due up to now, queued effects and own events in one order (hole H6). The queue is entries in that order, not a second mechanism. |
| **time** | the world clock and derived clocks; the run's deadline; expiries; the latency word; the budget register | **at risk** (hole H3). **Reworked: now.md.** Fix: one source of truth for "now"; the budget, the deadline, and the latency word as views of it, not three counters. |
| **register behavior** | read forms (open, S-1); write forms (mmio idea 4); read views and read-effect actions (S-5); handler entries (design.md) | **Reworked: model-api.md** (timeless `#[read]` views, `#[write]` and `#[read_effect]` handlers, storage words inline; write forms for set/clear registers are handlers, served inline only as storage). Was: read and write sides designed apart. |
| **specialization with a fallback** | per-site guards (S-6); configuration baked, tested, or keyed by context (pipeline P4); expiry folded into the deadline or checked inline per word (mmio idea 2) | **at risk: three choice mechanisms. Reworked: pipeline.md P3 (one shape choice; idea 2 dropped).** Fix: all are shapes that access resolution chooses, with their dependencies in the one dependency mechanism; no separate recompile or choice logic per kind. |
| **accesses by different masters** | one access path for core, DMA, debugger, stacking (mmio idea 6) | kept |
| **execution** | the interpreter and native code (startup spike) | two executors of one IR, a named exception with its reason (measured: start-up code is cold) and its oracle (every configuration equals `compile_first()`) |
| **exception entry** | Rust today; compiled from IR (mmio idea 6, irq spike) | **decided (R38 Q5):** Rust pseudocode inside the run; compiled only if the interrupt target needs it, then as the one mechanism |

## Open/Closed
- **Kept:** the IR decouples guest ISAs and hosts (PL-Q1). Timeline forms are closed in the framework with their reason (R40 item 1, superseding R22: all evaluation of time in one reviewed place); a new form is a framework change with its brute-force oracle.
- **Answered:** the call-site answer kinds are a closed set, because a bus transaction ends in one of them on every
  SoC: a value, a fault (bus error), a latency (charged to the budget, now.md), or a stop (something became due).
  "Posted" is gone with the effect queue (advance.md). Was: the answer kinds (value, event due, fault, stall, stop,
  posted) as a closed enum without its reason.
- **Answered (pipeline.md P3):** five structural shapes, closed by how an access reaches its target; a target contributes IR through its trait. Was: access shapes in the IR (RAM, served, guarded, call, generic) are a closed enum. The IR is closed by
  design for the backends; the shapes that depend on a form must come from the form's trait, so a new form needs no new
  shape.
- **Answered (advance.md):** interest is an input any consumer delivers; the framework knows no consumer kind. Was: "observed" bits name consumer kinds (NVIC, DMA channel, attachment, partner). Consumers must register
  through one interface, so the framework knows no consumer by kind.

## Reuse before writing
- **Kept:** the decision to keep the IR, the evaluator as oracle, the extractor pipeline, the oracles, the spec files.
- **At risk:** the bench peripherals and the real models. A bench peripheral must use exactly the framework the real
  models use (stated in bench-board.md); the throwaway spike versions don't count.
- **To check:** crates for the encoder (`dynasm-rs`, measured next), ELF (`object`), GDB (`gdbstub`, at its feature).
- **To check:** legacy code that carries over unchanged in substance (the Thumb decoder, the L1 harness, the SVD
  reader, the corpus tooling): moved and reviewed, not rewritten.

## Invariants as types
The drafts state almost no types yet. The design must name, per mechanism, the type that rules out the invalid state:
- instants and durations: `Instant` (world ticks), `Cycles` of a named clock, so mixing clocks doesn't compile;
- a served value's data typed by its form (the form's associated type), not raw words;
- a dependency registration as a token only the dependency mechanism creates, so nothing notifies outside it;
- a register's read effect and its pure view as separate methods, so a peek can't call the effect (O9);
- the budget register and the frame contract as one type that the backend and the runtime share, so the layout has
  one source (lesson: a layout built separately wrote into unrelated fields);
- configuration baked into a unit as a typed dependency, so a unit can't read configuration it didn't register.

## What changes in the process
- The overall design review gets one share per named rule (one mechanism per concept, Open/Closed, reuse, invariants
  as types), each reviewer with this file as its checklist.
- Each design draft gets two sections before review: "Mechanisms" (one row per concept: its mechanism and what it
  replaces) and "Types" (the invariants and the types that hold them).

## Status of the rework (items 1 to 5)
All five items are drafted, not agreed: (1) advance.md, (2) now.md, (3) model-api.md (with the walk and the DMA
spike folded in), (4) pipeline.md P3, (5) "Mechanisms" and "Types" sections in dependencies.md, advance.md, now.md,
model-api.md, and pipeline.md; state-time.md, mmio-concept.md, and execution.md are marked as history whose
mechanisms moved to those files. specs/process/README.md gets its sections with the "process and tooling" feature, which
rewrites it. Exception entry is decided (R38 Q5, R40 item 8: Rust pseudocode inside the run). Still at risk: the
bench peripherals using exactly the framework the real models use (the core spike built them in the design's shape;
the first features check it on real models).
