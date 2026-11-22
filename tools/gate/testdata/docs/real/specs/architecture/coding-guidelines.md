# Coding guidelines

Mechanically checkable rules are enforced by the gates (specs/process/gates.md); the rest by the reviewer.

Tests and coverage: see [testing](testing.md).
- Doc comments with examples on public APIs (peripheral API, builder); doc tests run with the suite.

## Architecture: ports & adapters at the edges
- Ports + swappable adapters for: host I/O, firmware loader (ELF), GDB server, trace sinks,
  executable memory / JIT allocator (mmap, MAP_JIT, VirtualAlloc), clock/pacing, oracles (harness).
- A peripheral's port to the machine is its fields (state inputs, event outputs, timers, warnings) and its
  `#[on(..)]`/`#[output]` methods plus the explicit handler parameters `now` and `bus` (reactions
  only); models are plain
  structs, unit-testable by calling handlers and inspecting fields and output methods,
  and `PeripheralHarness` (fake time, recorded signals, fake bus) runs one without CPU or machine (functional
  core, imperative shell).
- Hot path (memory, MMIO, time): no `dyn` per access — generics or resolved at JIT translation time.
  `dyn` only where call rates are low (setup, I/O, debugger). The one exception, decided with A-mmio-fuse
  (mmio-fuse.md §3.2): exactly one `dyn Instance` call per routed CPU MMIO access (the slot table holds instances of
  different model types); everything on either side of it is monomorphized and inlined.
- Layer rules enforced by an architecture check in the gate (crate dependency graph): e.g. peripheral crates
  depend only on the peripheral API, never on the JIT or on other peripherals.

## Type-driven design
- Host-controlled state ⇒ typestate, checked at compile time:
  - machine lifecycle (`MachineBuilder` → `Machine<Built>` → running); incomplete wiring doesn't compile
  - ports typed by model and signal kind (`OutputPort<M, Level>`, `OutputPort<M, Strobe>`, `InputPort<M, Data>`);
    mismatches don't compile;
    Cortex-M without NVIC doesn't compile
  - levels → state kinds, occurrences → event kinds: a state output delivers only its net change per instant
    (builder-and-ports.md "Net change per instant"), so a pulse is a `Strobe` event or a real duration
  - register fields from SVD: RO fields have no setter, W1C fields only `clear()`, enumerated values as enums
  - parse, don't validate: `ValidatedImage` (ELF), `CortexMSpec` only after validation
  - capabilities as types: only the scheduler creates `EventHandle`, only the bus creates `BusAccess`
- Guest-controlled state ⇒ enums with per-state data, exhaustive `match` (CPU mode, priority state,
  peripheral FSMs like `Idle | Addr { n, addr } | Read { addr }`).
- Units as newtypes: `Ticks`, `SimTime` (ps), `Cycles`, `Addr`, `IrqNum`.
- A type that carries one main value converts into it where possible (human 2026-10-28): `impl From<Wrapper<V>> for
  V` (so `req.into()` works), plus a named accessor; never `Deref` unless the type is a smart pointer (Rust API
  Guidelines C-DEREF). Example: every `InputRequest<V>` converts into its matched value `V`.
- No type gymnastics for their own sake (compile time and readability count).
- Invariants by structure, not by debug checks (human 2026-10-28):
  - One source of truth per fact. Data derived from it is derived by the framework, never written a second time by
    a model author (an output's value and its schedule, a cache and its source, a flag and the state it mirrors).
  - A debug check in a design is a finding: first name the type or structure that makes the violation
    unrepresentable (single source, derived view, sealed constructor, no `IndexMut`, compile-time assert).
  - A debug check is allowed only with a written reason why no type can carry the invariant, listed in the design's
    section "Invariants not enforced by types".
  - No comparison logic for the product's own invariants in product code, under any switch (`cfg(debug_assertions)`,
    a debug or audit mode): a run-time switch is a debug check by another name. Oracles are tests: they compare
    independent results from outside (JIT vs interpreter, cache on vs off, our core vs Unicorn/QEMU); where a test
    must see an internal value, the product offers a read-only inspection seam (a port), not a checking mode.

## Clean code
- `rustfmt`; `clippy -D warnings` plus a selected pedantic set.
- Small functions, intention-revealing names, no comments that restate the code.
- Hot paths may be larger / `#[inline]`-heavy when a benchmark justifies it.

## Design quality and dead code (adopted 2026-10-18)
- **Open/Closed (decided 2026-10-20, human):** framework mechanisms are closed against protocol- or device-specific
  behavior; extension happens through implementations of small traits, not through enums, flags or hooks in the
  framework that encode behavior. A closed enum encoding behavior in a framework type is a review finding.
- **Clean over easy:** when a change shows that the existing design does not fit, fix the design (refactor the
  shared code) or escalate; no workarounds, special cases, duplicated types/crates or adapter hacks to avoid
  touching shared code. Balanced by "no type gymnastics for their own sake".
- **One mechanism per concept:** a concept (stopping a run, time, delivery, logging, configuration, …) has one
  mechanism. A change that adds a mechanism to replace an existing one moves every user to it in the same change or
  in a named follow-up step. Two parallel mechanisms are design debt.
- **Reuse before writing:** search the workspace for existing types, crates and helpers before adding new ones.
- **Replace, don't add alongside:** superseded code is removed in the same change, together with its tests.
  No compatibility shims, `#[deprecated]` leftovers or parallel old/new paths (the API has no external users).
- **Dead code:** `dead_code` and `unreachable_pub` are errors (`pub` only where another crate needs it, so the
  compiler sees unused items); unused dependencies fail the fast gate (`cargo-machete`). Unused `pub` items
  across crates and superseded-but-tested code are reviewer checks.
- **No new debt (human 2026-10-30 no-debt):** what a change leaves imperfect inside its own files and scope is fixed
  in that change, not reported as debt. Three exits only, each with its reason: (1) it needs a human decision
  (`## Decisions pending`; the item waits only if the fix changes its design), (2) it needs a protected file (into the
  item's protected-hunk bundle for approval, same change), (3) it lies outside the item's files or scope (a follow-up
  step on the same train, or one debt entry saying why it could not be done in the change). Every implementer report
  has a "Shortcuts / design debt" section ("none" is stated explicitly); each line names its exit. The reviewer turns
  every in-scope shortcut into a FIXUP and rejects unreported design debt even when the gate is green.
- **Simple over clever (complexity limits):** the simplest design that meets the requirement; no speculative
  generality (no extension points, generics or config nobody uses yet; "design for" means documented, not
  built). Mechanical limits as clippy errors (clippy.toml): `cognitive_complexity` <= 10,
  `too_many_lines` <= 60 per function, `excessive_nesting` <= 4, `too_many_arguments` <= 5 (incl. `self`; group related arguments into a struct),
  `type_complexity` (default). Exceptions only via `#[expect(clippy::…, reason = "…")]` with a benchmark or
  table-shaped reason (decoder tables, generated code, measured hot paths); the reviewer judges each one.
  `#[allow]` is denied (`allow_attributes`, `allow_attributes_without_reason`; A-lint-tightening step 1). The one
  exception is a proc macro emitting attributes into user code it cannot inspect (sim-regs-macro expand.rs), with a
  comment. The lint does not flag inner `#![allow]`: use `#![expect]` there too.
  The reviewer also rejects needlessly complex code the lints miss (deep trait stacks, macro magic, indirection
  without a second user).
- Debt that leaves a change through exit (3) becomes a queue item or train step (or an entry under `## Debt to
  schedule`); debt on a seam is fixed before the next item builds on it.

## Errors
- Guest errors are simulation events (e.g. bus fault ⇒ fault exception), never Rust errors.
- Host errors: `Result` + `thiserror`. No `unwrap`/`expect` outside tests except documented invariants.

## unsafe
- Only in the private `runtime` module of `sim-engine` (every other module and crate forbids it): entering
  generated code, `extern "C"` trampolines, guest memory arena / baked host pointers, executable memory. Every block and `unsafe impl` has a `// SAFETY:` justification
  (`clippy::undocumented_unsafe_blocks`, deny) and targeted tests.
- Everything else: `#![forbid(unsafe_code)]` (peripherals, models, builder, time model, decoders, IR).
- Debug JIT mode is being removed (A-no-debug-checks, human 2026-10-28): generated-code invariants are checked by tests
  through read-only inspection seams (lowering corpus and fuzz tests, GuestMemory proptests), not by a checking mode.
- AddressSanitizer for `sim-engine` in the full run. Miri for pure crates where useful.

## Determinism hygiene (enforced via clippy `disallowed-types` / `disallowed-methods`)
- In models: no `HashMap`/`HashSet` iteration (use `BTreeMap` / `IndexMap`), no wall clock, no `thread_rng`,
  no threads.

## Runtime hygiene
- Zero allocation in the run loop (test with a counting allocator).
- Tracing via `tracing`, compiled out when disabled; peripheral models report warnings only via their
  `sys: Sys<Self>` field (`self.sys.warn(w)`; A-model-reinit, was `warnings: Output<Warning>`).
