# Coding guidelines

Crates: every crate of the workspace

[The gate](../process/README.md#the-gate) enforces the mechanically checkable rules; the reviewer enforces the rest.

Tests and coverage: see [testing](testing.md).
- Doc comments with examples on public APIs (peripheral API, builder); doc tests run with the suite.

## Architecture: ports & adapters at the edges
- Ports + swappable adapters for: host I/O, firmware loader (ELF), GDB server, trace sinks,
  executable memory / JIT allocator (mmap, MAP_JIT, VirtualAlloc), clock/pacing, oracles (harness).
- A peripheral's port to the machine is the `pub` items of its `Model`: its inputs (`Sampled<T>`, `Polled<T>`),
  stream outputs, connectors, and pin pairs as fields, its value outputs as `pub fn`, its state in cells, and its
  `#[on(..)]` methods with the explicit parameters `fx` (warnings and timeline values) and `bus` (the models that
  master the bus only); a model is one `#[model]` module, and `Harness` (a machine with a test core: fake time,
  recorded outputs, a test bus) runs one without firmware (functional core, imperative shell).
- Hot path (memory, MMIO, time): no `dyn` per access: generics, or resolved at JIT translation time.
  `dyn` only where call rates are low (setup, I/O, debugger). The one exception, decided for the routed path
  (mmio.md "The routed path"): exactly one `dyn Instance` call per routed CPU MMIO access (the slot table holds
  instances of different model types); everything on either side of it's monomorphized and inlined.
- Layer rules enforced by an architecture check in the gate (crate dependency graph): for example, peripheral crates
  depend only on the peripheral API, never on the JIT or on other peripherals.

## Type-driven design
- Host-controlled state ⇒ typestate, checked at compile time:
  - machine lifecycle (`MachineBuilder` → `Machine<Built>` → running); incomplete wiring doesn't compile
  - port handles typed by description and value type (`OutputHandle<D, Level>`, `InputHandle<D, Level>`,
    `ConnectorHandle<D, C>`); mismatches don't compile;
    Cortex-M without NVIC doesn't compile
  - levels → value outputs, occurrences → stream items: a value output delivers only its net change per instant
    (instants.md), so a pulse is a stream item or a real duration
  - register fields from SVD: the access type rules the bus (a bus write leaves `RO` bits and only clears `W1C`
    bits), model code writes every field cell, a field with a read method or in a register with one has no cell,
    enumerated values as enums
  - parse, don't validate: `ValidatedImage` (ELF), `CortexMSpec` only after validation
  - capabilities as types: only the scheduler creates `EventHandle`, only the bus creates `BusAccess`
- Guest-controlled state ⇒ enums with per-state data, exhaustive `match` (CPU mode, priority state,
  peripheral FSMs like `Idle | Addr { n, addr } | Read { addr }`).
- Units as newtypes: `Ticks`, `Instant` (ps), `SimDuration`, `Cycles`, `Addr`, `IrqNum`.
- A type that carries one main value converts into it where possible: `impl From<Wrapper<V>> for
  V` (so `x.into()` works), plus a named accessor; never `Deref` unless the type is a smart pointer or a typed view
  (`C-DEREF` in the Public API checklist). Example: an anchored clock converts into its form
  (`From<Anchored<Clock>> for Clock`).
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
    comment `// invariant-not-enforced: <id> …`. The same holds for `panic!` and `unreachable!`. A
    compile-time check (a `const` assertion) is used only where no design without run-time cost rules the state
    out; it carries a comment `// compile-time: …` on its statement, and each new one needs the human's approval.
    Gate statement 7 checks the reasons and both directions.
  - Product code has no `cfg(debug_assertions)`.
  - No comparison logic for the product's own invariants in product code, under any switch (`cfg(debug_assertions)`,
    a debug or audit mode): a run-time switch is a debug check by another name. Oracles are tests: they compare
    independent results from outside (JIT vs interpreter, cache on vs off, the core of sim vs Unicorn/QEMU); where a test
    must see an internal value, the product offers a read-only inspection seam (a port), not a checking mode.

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
    decisions; the part waits only if the fix changes its design;
  - (2) **accepted spec or test:** it needs a change to an accepted peripheral spec or test, test vectors, golden
    outputs, or a register override; the implementer reports it, and a fresh reconciler decides;
  - (3) **outside scope:** it lies outside the item's files or scope; it leaves the change only with a backlog item
    under the `## Topic:` its work belongs to, or under a new topic; the workspace that takes up the topic owns it
    ([backlog](../process/README.md#backlog)).

  Every implementer report lists what it leaves over (explicitly "none" if nothing); each line names
  its exit. The reviewer turns every in-scope shortcut into a finding, rejects unreported design debt even when the
  gate is green, and rejects exit-3 debt without its backlog item or under a topic its work doesn't belong to.
- **Simple over clever (complexity limits):** the simplest design that meets the requirement; no speculative
  generality (no extension points, generics or config nobody uses yet; "design for" means documented, not
  built). Mechanical limits as clippy errors (clippy.toml): `cognitive_complexity` <= 10,
  `too_many_lines` <= 60 per function, `excessive_nesting` <= 4, `too_many_arguments` <= 5 (incl. `self`; group related arguments into a struct),
  `type_complexity` (default). Exceptions only via `#[expect(clippy::…, reason = "…")]` with a benchmark or
  table-shaped reason (decoder tables, generated code, measured hot paths); the reviewer judges each one.
  A lint denies `#[allow]` (`allow_attributes`, `allow_attributes_without_reason`). The one
  exception is a proc macro emitting attributes into user code it can't inspect (the `#[model]` expansion code of
  sim-regs-macro, `src/module/`: `react.rs`, `outputs.rs`, `continuous.rs`, `check.rs`, `fields.rs`, `hooks.rs`,
  `words.rs`), with a
  comment. The lint doesn't flag inner `#![allow]`: use `#![expect]` there too.
  The reviewer also rejects needlessly complex code the lints miss (deep trait stacks, macro magic, indirection
  without a second user).
- Debt on a seam gets its fix before the next item builds on it.

## Errors
- Guest errors are simulation events (for example, bus fault ⇒ fault exception), never Rust errors.
- Host errors: `Result` + `thiserror`.
- Panics only for bugs: a panic in product code is a bug of sim, never a guest action, a host error or bad
  input. A public function that can panic says when under `# Panics` (`missing_panics_doc`). No
  `unwrap`/`expect` outside tests, except a named exception as stated.

## unsafe
- Only in the private `runtime` module of `sim-engine` (every other module and crate forbids it): entering
  generated code, `extern "C"` trampolines, guest memory arena / baked host pointers, executable memory. Every block and `unsafe impl` has a `// SAFETY:` justification
  (`clippy::undocumented_unsafe_blocks`, deny) and targeted tests.
- Everything else: `#![forbid(unsafe_code)]` (peripherals, models, builder, time model, decoders, IR).
- Debug JIT mode goes away: tests check generated-code invariants
  through read-only inspection seams (lowering corpus and fuzz tests, GuestMemory proptests), not by a checking mode.
- AddressSanitizer for `sim-engine` in the full run. Miri for pure crates where useful.

## Determinism hygiene (enforced via clippy `disallowed-types` / `disallowed-methods`)
- In models: no `HashMap`/`HashSet` iteration (use `BTreeMap` / `IndexMap`), no wall clock, no `thread_rng`,
  no threads.
- Model crates (`sim-periph`, `sim-periph-stm32`, `sim-periph-generic`, `sim-cortex-m`) have no interior
  mutability (`Cell`, `RefCell`, `OnceCell`, `std::cell::LazyCell`, atomics, `Mutex`, `std::sync::RwLock`,
  `OnceLock`, `std::sync::LazyLock`, `thread_local!`): a model changes only through `&mut self` in a handler, so the
  framework sees every change.
- One module of `sim-periph` is exempt: `describe`, the build-time state a description shares with its port
  handles, may use `Cell` and `RefCell` and carries the expectation with its reason. Model code never reaches it, and
  nothing in it runs after `Machine::build` returns.
- The model crates other than `sim-periph` (`sim-periph-stm32`, `sim-periph-generic`, `sim-cortex-m`) also ban
  the methods that move a value past a cell's `DerefMut` and `Drop` (`mem::swap`, `mem::replace`, `mem::take`, the
  reordering methods of slices and `VecDeque`), so every write of a cell reaches the tracking. Outside the model
  crates no code moves a cell: the restore writes each cell in place and marks every cell written (`cells-in-place`,
  [peripheral model](peripheral-model.md#invariants-not-enforced-by-types)). A model's own code reaches its cells as
  fields, and cargo has no per-target `clippy.toml`, so the test models of `sim-periph` and `sim-machine` stay
  outside the ban.
- No crate skips a drop: a register's `RegMut` writes its cell when it drops, so the workspace lints deny
  clippy's `mem_forget` and the root `clippy.toml` (and its copies in the model crates) disallows
  `std::mem::forget`, `std::mem::ManuallyDrop::new`, and `Box::leak`. The two leaks that remain carry an
  expectation with its reason: the thread buffers of the cell tracking in `sim-types` and the `RawBuf` of
  `sim-engine`, which `Box::from_raw` releases.
- The recorder of the cell tracking (`sim-types` `track`) is the first of two places with interior mutability that
  model code reaches: five `const`-initialized thread-locals of `Cell`s and two process-wide atomics.
  - `DIRTY`, the write side: the dirty buffer, its row-watch mirror, the owner and watch tags, the row tags, the
    list of dirty words, the write flag, the drop count, the count of register stores (`lane_writes`, the tests'
    inspection seam), the depth of the open operations, the instant of the running entry and its place in the
    order of that instant, and the set of memos served from their stored results (`Served`);
  - `FRAME`, the read side: the frames, their scratch words and touched list, the flag of a read outside the row,
    the flag of the framework's mark of an unmemoizable result, the expiry of the innermost level, and the reads of
    the open walks, among them the attempt of a register access, which also takes the words of each frame that
    closes right inside it;
  - `SPILL`: the words an inner frame moved aside;
  - `PEEKED`: the values a tool's peek reads by key in place of cells, the walked resolutions of lazy lone pins
    ([ports](ports.md#guarantees));
  - `TIMED`: the timed answer of the running register access, its answer and its completion, which the master that
    issued the access takes right after it, for the marker `BusError::Timed` that only the slot makes;
  - `FRAMES` (the frames and walks open on all threads) and `TAGS` (the source of owner and row-watch tags, and of
    the ids of the parts of a description, which a built machine finds a description handle's part by).

  The thread-locals hold one thread's machine work only, because a machine runs on one thread and its operations
  take their own row before they end. `FRAMES` only chooses a path (a read outside every frame records nothing), a
  tag is only compared for equality, no machine code reads the count of register stores, an expiry only shortens
  the life of a result, and the served set only lets an accessor hand out an unchanged clock or counter value
  instead of rebuilding it, while the reader records the words the value depends on
  ([timelines](timelines.md#anchors-and-continuation)), so none of these changes a result. The instant of the
  running entry and its place in the order of the instant change results: each entry that runs model code (an
  operation, a pure read, a peek) sets both and restores them, so a result depends only on that entry's instant
  and order, which the entry already carries. The values of a peek change only what that peek reads: a peek
  changes nothing, and it sets them and restores the ones before. The timed answer changes only the answer of its
  own access: the access puts it as it ends, and its master takes it right after the access.
- The register image (`sim-types` `image`) is the second: it keeps its words in relaxed atomics (`AtomicU32`), which the
  model writes only through `RegMut` and `RegStorage` (whose field stores of a register write in progress wait in
  the storage and reach the word at the end of the write), and the engine only through its image mapping. A machine
  runs on one thread, so no two writers meet; every write of a word by model code goes through a register cell,
  which the tracking sees, and the engine's inline stores reach only a word no one reads
  ([MMIO path](mmio.md#register-image)).

## Runtime hygiene
- No allocation on the named hot paths: the machine's run loop, the JIT's slow paths and shortened variants,
  block invalidation, signal and clock delivery, the register image (the slow path's image serve, a kind flip, a
  view's and a formula's creation and clear, the store-kind hand-over), the cell tracking (the recording of a memo
  evaluation, of a route walk, and of a register access's attempt, the take of a dirty row and its drain, and a
  flip, the flip of a hold included), a held access (the hand-over of its attempt's reads, and, while 63 or fewer
  are held, the listing and the unlisting of its hold), a paused access (the pause of its walk at a step's latency
  and its resume, and the CPU's stop of the instruction, its log, and its replay), and the time of the models (the
  scheduling of triggers and timeline outputs, the continuation of anchors at the commit, and the expiry check of a
  memo), and a model's reset (the generated `self.reset()`, which writes each cell in place). Each has a
  counting-allocator test (`allocation-counter`) that fails on the first allocation in steady state; a new hot path
  gets its name here and gets its test in the same change.
- Tracing via `tracing`, compiled out when turned off; peripheral models report warnings only through the
  `fx: &mut Effects` that their actions and views take (`fx.warn(w)`,
  [effects](../../docs/reference/model/model.md#effects)).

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
  one value, no state and no behavior, so every method of the target is valid on it. A named case: an anchored
  value (`Anchored<T>` of `sim-periph`) has a `Deref` to its form; it adds only the framework's anchor, and every
  method of the form is valid on it ([timelines](timelines.md#concepts)). Another named case: a `Stamp` of
  `sim-periph` has a `Deref` to its recorded `Option<Instant>`, because `*stamp` is a read of a tracked cell, like
  the read of a `State<T>`: it records the cell for the reader, and the stamp's order and its `record` methods
  stay out of the read ([timelines](timelines.md#concepts)). A third named case: an input of a model (`Sampled<T>`,
  `Polled<T>`) and a connector by its input half (`Handshake<R>`, `Requester<R>`, `Pin<I>`) have a `Deref` to
  what that input holds or reads, because `*self.x` is a read of the input, like the read of a `State<T>`: it
  records what the value depends on for the reader, and the connector's output half stays out of the read
  ([ports](ports.md#declarations)).
- Flexibility: `C-INTERMEDIATE`, `C-CALLER-CONTROL`, `C-GENERIC`, `C-OBJECT`.
- Type safety: `C-NEWTYPE` (units as newtypes), `C-CUSTOM-TYPE` (no `bool` arguments), `C-BITFLAG`, `C-BUILDER`.
- Dependability: `C-VALIDATE` (parse, don't validate), `C-DTOR-FAIL`, `C-DTOR-BLOCK`.
- Debuggability: `C-DEBUG` (`missing_debug_implementations`, deny), `C-DEBUG-NONEMPTY`.
- Future proofing: `C-SEALED`, `C-STRUCT-PRIVATE`, `C-NEWTYPE-HIDE`, `C-STRUCT-BOUNDS`.
- Not applied (`publish = false`, no external users, one thread per machine): `C-SEND-SYNC`, `C-METADATA`,
  `C-HTML-ROOT`, `C-RELNOTES`, `C-STABLE`, `C-PERMISSIVE`.
