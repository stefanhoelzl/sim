# Coding guidelines

Crates: every crate of the workspace

[The gate](../process/README.md#the-gate) enforces the mechanically checkable rules; the reviewer enforces the rest.

Tests and coverage: see [testing](testing.md).
- Doc comments with examples on public APIs (peripheral API, builder); doc tests run with the suite.

## Architecture: ports & adapters at the edges
- Ports + swappable adapters for: host I/O, firmware loader (ELF), GDB server, trace sinks,
  executable memory / JIT allocator (mmap, MAP_JIT, VirtualAlloc), clock/pacing, oracles (harness).
- A peripheral's port to the machine is the public items of its model, and a model runs without firmware on a test
  machine (functional core, imperative shell).
- Hot path (memory, MMIO, time): no `dyn` per access: generics, or resolved at JIT translation time.
  `dyn` only where call rates are low (setup, I/O, debugger). An exception is a measured decision of the design
  that needs it.
- Layer rules enforced by an architecture check in the gate (crate dependency graph): for example, peripheral crates
  depend only on the peripheral API, never on the JIT or on other peripherals.

## Type-driven design
- Host-controlled state ⇒ typestate, checked at compile time:
  - machine lifecycle (a builder, then a built machine, then a running one); incomplete wiring doesn't compile
  - port handles typed by description and value type; mismatches don't compile
  - register fields from SVD: the access type rules the bus (a bus write leaves `RO` bits and only clears `W1C`
    bits), and enumerated values are enums
  - parse, don't validate: a firmware image or a core description has its type only after validation
  - capabilities as types: only the scheduler creates an event handle, only the bus creates a bus access
- Guest-controlled state ⇒ enums with per-state data, exhaustive `match` (CPU mode, priority state,
  peripheral FSMs like `Idle | Addr { n, addr } | Read { addr }`).
- Units as newtypes: ticks, instants (ps), durations, cycles, addresses, IRQ numbers.
- A type that carries one main value converts into it where possible: `impl From<Wrapper<V>> for
  V` (so `x.into()` works), plus a named accessor; never `Deref` unless the type is a smart pointer or a typed view
  (`C-DEREF` in the Public API checklist).
- No type gymnastics for their own sake (compile time and readability count).
- Zero-cost abstractions: on a hot path (memory, MMIO, time, dispatch) an abstraction compiles to what
  hand-written code would; newtypes, generics, typestate and `const fn` cost nothing at run time. One that adds
  work per access (a `dyn` call, an allocation, a reference count, a lookup) needs a benchmark that shows it doesn't
  matter.
- Ownership first: plain ownership, borrowing, indices, and arenas before shared ownership. `Rc`/`Arc` only for
  real sharing (several owners whose lifetimes no single structure bounds), with a comment naming the owners;
  never cloned or counted per access on a hot path. `clone_on_ref_ptr` (deny) makes every count change visible.
- Invariants by structure, not by debug checks:
  - One source of truth per fact. Data derived from it's derived by the framework, never written a second time by
    a model author (an output's value and its schedule, a cache and its source, a flag and the state it mirrors).
  - A debug check in a design is a finding: first name the type or structure that makes the violation
    unrepresentable (single source, derived view, sealed constructor, no `IndexMut`, compile-time assert).
  - Product code has no run-time checks: a precondition is a type (a nonzero period, a validated index, a token
    only the right caller has), and input from outside (guest, files, the host) is a `Result`. Where no type can
    carry an invariant, it's a named exception: an entry `**\`<id>\`**` in the design's section "Invariants not
    enforced by types" (the invariant, why no type carries it, its exit, the tests that check it from outside),
    and at its site the reason `invariant-not-enforced: <id> …` on the check's own statement: as
    `#[expect(clippy::expect_used, reason = "…")]` (or `clippy::unwrap_used`) for an `expect` or `unwrap`, else as a
    `#[expect(clippy::panic, reason = "…")]` and likewise for `unreachable!`, `todo!`, and `unimplemented!`; for an
    assertion macro, as a comment `// invariant-not-enforced: <id> …`. A
    compile-time check (a `const` assertion) is used only where no design without run-time cost rules the state
    out; it carries a comment `// compile-time: …` on its statement, and each new one needs the human's approval.
    Clippy denies those lints and `allow_attributes_without_reason` in the gate; the reviewer checks the assertion
    macros and that every reason names an entry and every entry a site.
  - Product code has no `cfg(debug_assertions)`.
  - No comparison logic for the product's own invariants in product code, under any switch (`cfg(debug_assertions)`,
    a debug or audit mode): a run-time switch is a debug check by another name. Oracles are tests: they compare
    independent results from outside (the translator at block cap 1 vs the full cap, cache on vs off, the core of sim vs
    the STM32U575's results); where a test must see an internal value, the product offers a read-only inspection seam
    (a port), not a checking mode.

## Clean code
- `rustfmt`; `clippy -D warnings` plus a selected pedantic set.
- Small functions, intention-revealing names, no comments that restate the code.
- Hot paths may be larger / `#[inline]`-heavy when a benchmark justifies it.

## Design quality and dead code
- **Open/Closed:** framework mechanisms stay closed against protocol- or device-specific
  behavior; extension happens through implementations of small traits, not through enums, flags or hooks in the
  framework that encode behavior. A closed enum encoding behavior in a framework type is a review finding.
- **Clean over easy:** when a change shows that the existing design doesn't fit, fix the design (refactor the
  shared code) or escalate; no workarounds, special cases, duplicated types/crates or adapter hacks to avoid
  touching shared code. Balanced by "no type gymnastics for their own sake."
- **One mechanism per concept:** a concept (stopping a run, time, delivery, logging, configuration, …) has one
  mechanism. A change that adds a mechanism to replace an existing one moves every user to it in the same change or
  in a named follow-up step. Two parallel mechanisms are design debt.
- **Reuse before writing:** search the workspace for existing types, crates, and helpers before adding new ones.
- **Replace, don't add alongside:** the same change removes superseded code, together with its tests.
  No compatibility shims, `#[deprecated]` leftovers or parallel old/new paths (the API has no external users).
- **Dead code:** `dead_code` and `unreachable_pub` are errors (`pub` only where another crate needs it, so the
  compiler sees unused items); unused dependencies fail the gate (`cargo-machete`). Unused `pub` items
  across crates and superseded-but-tested code are reviewer checks.
- **No new debt:** what a change leaves imperfect inside its own files and scope gets its fix in that change, not
  reported as debt. Three exits only, each with its reason:
  - (1) **decision:** it needs a human decision, which goes to the human when caught and into the plan's open
    questions; the feature waits only if the fix changes its design;
  - (2) **accepted spec or test:** it needs a change to an accepted peripheral spec or test, test vectors, golden
    outputs, or a register override; the author reports it, and a fresh reconciler decides;
  - (3) **outside scope:** it lies outside the feature's files or scope; it leaves the change only with a backlog item
    in the file of the milestone that needs it in `specs/backlog/`, under the `## Topic:` its work belongs to, or a
    new topic; the feature that takes the topic owns it ([backlog](../process/README.md#backlog)).

  Every author report lists what it leaves over (explicitly "none" if nothing); each line names
  its exit. The reviewer turns every in-scope shortcut into a finding, rejects unreported design debt even when the
  gate is green, and rejects exit-3 debt without its backlog item or under a topic its work doesn't belong to.
- **Simple over clever (complexity limits):** the simplest design that meets the requirement; no speculative
  generality (no extension points, generics or config nobody uses yet; "design for" means documented, not
  built). Mechanical limits as clippy errors (clippy.toml): `cognitive_complexity` <= 10,
  `too_many_lines` <= 60 per function, `excessive_nesting` <= 4, `too_many_arguments` <= 5 (incl. `self`; group related arguments into a struct),
  `type_complexity` (default). Exceptions only via `#[expect(clippy::…, reason = "…")]` with a benchmark or
  table-shaped reason (decoder tables, generated code, measured hot paths); the reviewer judges each one.
  A lint denies `#[allow]` (`allow_attributes`, `allow_attributes_without_reason`). The one
  exception is a proc macro emitting attributes into user code it can't inspect, with a comment. The lint doesn't
  flag inner `#![allow]`: use `#![expect]` there too.
  The reviewer also rejects needlessly complex code the lints miss (deep trait stacks, macro magic, indirection
  without a second user).
- Debt on a seam gets its fix before the next feature builds on it.

## Errors
- Guest errors are simulation events (for example, bus fault ⇒ fault exception), never Rust errors.
- Host errors: `Result` + `thiserror`.
- Panics only for bugs: a panic in product code is a bug of sim, never a guest action, a host error or bad
  input. A public function that can panic says when under `# Panics` (`missing_panics_doc`). No
  `unwrap`/`expect` outside tests, except a named exception as stated.

## unsafe
- Only in one private module of the engine crate (every other module and crate forbids it), apart from the named
  exceptions below: entering generated code, `extern "C"` trampolines, guest memory arena / baked host pointers,
  executable memory. Every block and `unsafe impl` has a `// SAFETY:` justification (`clippy::undocumented_unsafe_blocks`, deny) and targeted tests.
- Named exception: the translator's `unsafe trait Translate` (`sim::exec`), whose `# Safety` states the rules the
  code an architecture writes keeps (registers, stack, memory, calls into Rust, exits), and its one `unsafe impl` in
  `sim-arch-armv8m`, whose `// SAFETY:` says how its emitter keeps them. Neither crate has other `unsafe`: each denies
  `unsafe_code` and expects it at the trait or the impl.
- Named exception: valgrind's client request, one `asm!` block in the engine's unsafe module (`client_request`), the
  instruction sequence of valgrind.h for amd64. Valgrind's interface for a JIT is that sequence, which only inline
  assembly emits; the engine issues it after every write of code, for the range written, and outside valgrind the
  sequence changes nothing. `./x memcheck` runs it.
- Named exception: the one `unsafe impl GlobalAlloc` of the test-only crate `sim-test-support`, the counting allocator
  of the allocation tests, which only forwards each method to `System`.
- Named exception: the unit tests' watchdog of `sim-test-support` (testing.md, "Unit tests"), Linux only: its signal
  handler and its installation, `tgkill`, `gettid`, `write`, and the constructor of `ctor` that starts it. The
  handler is async-signal-safe: it allocates nothing, takes no lock, writes with `write`, and aborts. The crate has no
  other `unsafe`: it denies `unsafe_code` and expects it at the impl and at each of the watchdog's blocks; each
  `ctor!` use carries a `// SAFETY:` comment, and the macro allows the `unsafe` of its own expansion.
- Everything else: `#![forbid(unsafe_code)]` (peripherals, models, builder, time model, decoders).
- No checking mode: tests check generated code through read-only inspection seams.
- A design that adds `unsafe` names its sanitizer or Miri run. The allocator of `sim-test-support` has none: both need a
  nightly toolchain, which the project doesn't use; its unit tests cover each of its methods. The watchdog's run is
  ThreadSanitizer, by hand on the nightly toolchain with its `rust-src`, on the tests of `sim-test-support`, among
  them the re-run test, whose child takes the watchdog's signal; the run skips the test of a zeroed allocation, since
  ThreadSanitizer's own `calloc` writes its pages:
  `RUSTFLAGS=-Zsanitizer=thread ./x cargo +nightly test --ignore-rust-version -Zbuild-std --target
  x86_64-unknown-linux-gnu -p sim-test-support --lib -- --skip a_zeroed_allocation`.

## Determinism hygiene (enforced via the root `clippy.toml`'s `disallowed-types` and `disallowed-methods`)
- In models: no `HashMap`/`HashSet` iteration (use `BTreeMap` / `IndexMap`), no wall clock, no `thread_rng`,
  no threads.
- No crate skips a drop: the root `clippy.toml` disallows `std::mem::forget`, `std::mem::ManuallyDrop::new`, and
  `Box::leak`, because code that relies on a drop breaks silently. A leak that remains carries an expectation with
  its reason.
- Model code has no interior mutability (`Cell`, `RefCell`, `OnceCell`, `std::cell::LazyCell`, atomics, `Mutex`,
  `std::sync::RwLock`, `OnceLock`, `std::sync::LazyLock`, `thread_local!`): a model changes only through
  `&mut self`, so the framework sees every change. The reviewer checks this rule. A design that needs interior
  mutability reachable from model code names it here when it's built.

## Runtime hygiene
- No allocation on a hot path. The change that builds a hot path names it here and adds its counting-allocator
  test (`sim_test_support::allocations`), which fails on the first allocation in steady state. The counter is
  `sim-test-support`'s. It counts per thread, so another thread of the test process, such as the main thread of the
  test harness, doesn't count. It passes `alloc_zeroed` and `realloc` through to the system allocator: a counting
  allocator that writes its zeroed allocations makes every table allocated zeroed cost its full size in the tests. A
  large table reserved up front is an anonymous mapping, since `calloc` clears memory it reuses.
  The hot paths:
  - the translated code and the translator's run loop (`sim-engine`): chained blocks and the indirect table, the
    context reused, raises and returns through the exception and return blocks among them; the tests are
    `the_steady_state_allocates_nothing` in `crates/sim-engine/tests/unit/` and
    `a_steady_state_of_raises_and_returns_allocates_nothing` in `crates/sim-arch-armv8m/tests/exceptions/`, and, with
    the save block of an FP context, `a_steady_state_of_saves_and_loads_allocates_nothing` beside it.
  - compiling a block once the translator is warm (`sim-engine`, `sim`, `sim-arch-armv8m`): one `BlockOut` reused, its
    buffers and the translation cache reserved up front, the block's lists fixed arrays bounded by the cap; the tests
    are in `crates/sim-engine/tests/unit/allocations.rs`, with the slow-path calls and the runs that fault or raise,
    and `CortexM::run_until` in `crates/sim-model-cortex-m/tests/unit/allocations.rs`.
  - the delivery of signals (`sim`): the waves along a chip's connections after a callback, `Bus::new`, and
    `Bus::drive`, each wave a value of a fixed size; the tests are `deliveries_allocate_nothing` in
    `crates/sim/tests/unit/allocations.rs`, `waves_of_either_size_allocate_nothing` in
    `crates/sim/tests/unit/waves.rs`, and the core's runs across changes of its clock input
    `runs_across_changes_of_the_core_s_clock_allocate_nothing` in `crates/sim-model-cortex-m/tests/unit/clock_input.rs`,
    and those of a board's nets `deliveries_through_nets_allocate_nothing` in its `board.rs`; of one net's pads
    `deliveries_through_a_net_allocate_nothing` in `crates/sim/tests/unit/pads.rs`; of pins with a read of their input
    register `edges_and_reads_of_idr_allocate_nothing` in `crates/sim-model-bench/tests/unit/gpio.rs`; and of an exchange
    of words with an external model, decoded at both ends, `an_exchange_allocates_nothing` in its `link.rs`,
    of bytes between the bench UARTs `a_warmed_exchange_allocates_nothing` in its `src/board/tests/uarts.rs`,
    of a keyboard's list `a_warmed_run_of_the_list_allocates_nothing` in its `tests/unit/keyboard.rs`, and of a source
    of a voltage `a_warmed_run_of_the_source_allocates_nothing` in its `tests/unit/voltage.rs`.
  - the bus's routes (`sim`): the page table's lookup and the tables of functions by route, the reads, writes, fetches,
    `Code::fetch_held`, and `TargetId::holding` of a chip once its first bus exists; the test is `routes_allocate_nothing`
    in `crates/sim/tests/unit/pages.rs`.
  - the agenda (`sim`, `sim-engine`, `sim-model-cortex-m`): wake-ups, a sleeping core's wake-ups without a run, a
    master's transfers, slot sets, `Edges::change`, the delivery after a quick access, and runs an access ended early,
    their cold copies compiled; the tests are
    `wake_ups_slot_moves_and_edges_changes_allocate_nothing` in `crates/sim/tests/unit/agenda.rs`,
    `wake_ups_and_transfers_of_a_master_allocate_nothing` in `crates/sim/tests/unit/masters.rs`,
    `wake_ups_that_name_each_store_allocate_nothing` in `crates/sim/tests/unit/wakes.rs`,
    `channels_that_contend_allocate_nothing` in `crates/sim/tests/unit/contended.rs`,
    `wake_ups_up_to_an_input_of_the_core_allocate_nothing` in `crates/sim/tests/unit/asleep.rs`,
    `deliveries_of_quick_accesses_allocate_nothing` in `crates/sim/tests/unit/quick.rs`,
    `wake_ups_and_runs_ended_early_allocate_nothing` in `crates/sim-model-cortex-m/tests/unit/agenda.rs`, and
    `a_sleep_beside_a_master_and_a_quick_delivery_allocate_nothing` in `crates/sim-model-cortex-m/tests/unit/asleep.rs`.
  - the interceptors (`sim`): a range's set and release, the walk, and the catch-ups' calls, once the bus has its
    table and the list its room; the starts, conflicts, catch-ups, and ends of a master's `Transfers`; the tests are
    `sets_releases_and_walks_allocate_nothing` in `crates/sim/tests/unit/interceptors/ranges.rs`,
    `transfers_allocate_nothing` in `warm.rs` beside it, and `lazy_transfers_allocate_nothing` in
    `crates/sim-model-bench/src/board/tests/dma_lazy.rs`.
  - the start of a run on a chip that lists an interceptor (`sim-engine`): the context's limits written after a set or a
    release, with no flush and no block compiled; the tests are `sets_and_releases_allocate_flush_and_compile_nothing` in
    `crates/sim-model-cortex-m/tests/unit/interceptors/warm.rs`.
  - the hand-over of the core's interrupt lines (`sim-model-cortex-m`, `sim-engine`, `sim-arch-armv8m`), in every turn of
    `CortexM::run_until`'s loop on a chip that names its lines, with the entry and the return of the interrupts they
    pend; the tests are `runs_across_changes_of_a_line_allocate_and_compile_nothing` in
    `crates/sim-model-cortex-m/tests/unit/lines.rs` and `a_steady_state_of_interrupts_allocates_nothing` in
    `crates/sim-arch-armv8m/tests/exceptions/nvic.rs`.
  - `SysTick`'s ticks (`sim-engine`, `sim-arch-armv8m`): the end of a run at the core's own next event, and the tick's
    entry and return; the test is `a_steady_state_of_ticks_allocates_nothing` in
    `crates/sim-arch-armv8m/tests/exceptions/systick.rs`.
- Tracing via `tracing`, compiled out when turned off; peripheral models report warnings through the framework, not
  through logging.

## Public API checklist
The reviewer checks each new or changed `pub` item that another crate uses against the Rust API Guidelines
checklist (rust-lang.github.io/api-guidelines/checklist.html); a finding cites the ID.
- Naming: `C-CASE`, `C-CONV` (`as_`, `to_`, `into_`), `C-GETTER` (no `get_`), `C-ITER`, `C-ITER-TY`, `C-FEATURE`, `C-WORD-ORDER`.
- Interoperability: `C-COMMON-TRAITS`, `C-CONV-TRAITS` (`From`, `TryFrom`, `AsRef`; never a hand-written `Into`),
  `C-COLLECT`, `C-SERDE` (snapshot and description data), `C-GOOD-ERR` (`thiserror`), `C-NUM-FMT`, `C-RW-VALUE`.
- Macros: `C-EVOCATIVE`, `C-MACRO-ATTR`, `C-ANYWHERE`, `C-MACRO-VIS`, `C-MACRO-TY`.
- Documentation: `C-CRATE-DOC`, `C-EXAMPLE` (doc tests), `C-QUESTION-MARK`, `C-FAILURE` (`# Errors`, `# Panics`,
  `# Safety`), `C-LINK`, `C-HIDDEN`.
- Predictability: `C-SMART-PTR`, `C-CONV-SPECIFIC`, `C-METHOD`, `C-NO-OUT`, `C-OVERLOAD`, `C-DEREF` (smart pointers and typed
  views), `C-CTOR`.
- `C-DEREF`: `Deref` only for smart pointers and typed views: a wrapper that adds only compile-time type information to
  one value, no state and no behavior, so every method of the target is valid on it.
- Flexibility: `C-INTERMEDIATE`, `C-CALLER-CONTROL`, `C-GENERIC`, `C-OBJECT`.
- Type safety: `C-NEWTYPE` (units as newtypes), `C-CUSTOM-TYPE` (no `bool` arguments), `C-BITFLAG`, `C-BUILDER`.
- Dependability: `C-VALIDATE` (parse, don't validate), `C-DTOR-FAIL`, `C-DTOR-BLOCK`.
- Debuggability: `C-DEBUG` (`missing_debug_implementations`, deny), `C-DEBUG-NONEMPTY`.
- Future proofing: `C-SEALED`, `C-STRUCT-PRIVATE`, `C-NEWTYPE-HIDE`, `C-STRUCT-BOUNDS`.
- Not applied (`publish = false`, no external users, one thread per machine): `C-SEND-SYNC`, `C-METADATA`,
  `C-HTML-ROOT`, `C-RELNOTES`, `C-STABLE`, `C-PERMISSIVE`.
