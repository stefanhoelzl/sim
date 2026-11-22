# Profiling

Crates: `sim-profile`, `sim-types`, `sim-machine`, `sim-engine`, `sim-periph`, `sim-host`, `sim-board`,
`sim-board-stm32u585`, `sim-cli`
Read first: [execution](execution.md), [MMIO path](mmio.md), [memory access](memory-access.md),
[Determinism](determinism.md)

The profiler shows model authors and framework developers where a simulation spends its host time: in guest code,
translation, the MMIO path, models, timers, the NVIC, or reconcile. It ships to end users as the `--profile` option
of the board binaries, the `sim profile show` command, and the library API `Machine::profiler()`. It counts events
and reads a host cycle counter at frame boundaries; it doesn't sample. The time of generated code has its measurement as
one total and split across the blocks by an estimate. The run statistics (`--stats`) are the same mechanism: a
recorder chosen at the machine's build. A machine built without one runs the production code: the run code
exists in three instantiations, and the production one has empty probes; generated code has only what the
recorder's code hooks add.

```text
 --stats, --profile=<file> (sim-board cli)        sim profile show <file> (sim-cli)
        │ BuildOptions::profiler(Recorder)                   ▲
        ▼                                                    │ Profile::read, render
 Machine (sim-machine): the recorder, for its whole life     │
        │                                                    │
        ├─ EngineExecutor::slices ─► slices_with::<P>        │
        │   P: NoopHooks (off) | CountingHooks | RecordingHooks
        │      ├─ Env::probe ──► counts, frames              │
        │                                                    │
        └─ code hooks (Arc<dyn CodeHooks>) ──► Engine (sim-engine): Site ─► Actions on Cells
                                                             │
 Profiler: counts, collect, write ──► RunCounts, Frames (sim-profile) ──► Aggregate ──► Profile ──► pprof file
```

## Concepts
- **Recorder**: what a machine records, given at build with `BuildOptions::profiler` and never switched:
  `Recorder::off()` (the default: nothing), `Recorder::counting()` (the run counters), or `Recorder::full()` (the
  counters and the profile). A profile covers the whole run from build on: the power-on reset, the firmware load,
  and every run.
- `Profiler`: the handle `Machine::profiler()` returns, with `counts`, `collect`, `write`, `set_firmware`, and
  `add_context`.
- `Counter`: one of the 37 counters of a recorder (`sim-profile`): 12 run counters (the `SIM-STATS` keys `blocks` to
  `commits`), 3 counters of the access cache (`cache_*`), `kind_flips` (each change of a kind byte of the register
  images, [MMIO path](mmio.md#register-image)), and 21 of the loop-region former (`region_*`).
  `Counter::ALL` is the one list of them in order, `Counter::name` their names.
- `RunCounts`: the value of every `Counter`, indexed by counter; `Profiler::counts` returns them. All are 0 for a
  machine built off.
- `Symbol` (`sim-types`): a function of the firmware, its name, address, and size. `Symbols` (`sim-profile`): the
  functions of the firmware by address, which name guest PCs by their function.
- `ProfileHooks`: the probes of one instantiation of the machine's run code. `NoopHooks` has only empty probes and
  is the production code; `CountingHooks` adds to the counts only; `RecordingHooks` adds to the counts and records
  into the machine's `Frames`.
- `CodeHooks`: the engine's question to the recorder while it compiles: what to add at a site of generated code.
- `Site`: a place in generated code (or an interpreter program) where hooks may add code: `BlockEntry`,
  `MemberEntry`, `FastAccess`, `SlowCall`, `EarlyExit`, and `Chained`, each with the `Unit` (the translation) it's
  in.
- `Action`: what the code at a site does: `Add` an amount to a `Cell`, or `Set` it to a value. A `Cell` is a word of
  a `CellBlock` that the hooks own.
- **Frame**: a span of host time with a key. `Frames` keeps a stack of open frames, at most `DEPTH` (8) deep; a
  closed frame adds its self time, its elapsed time minus that of its children, and one call to its key.
- `StackKey`: the compact key of a pseudo-stack: `root` (`Root`), `exception` (the exception active at the probe,
  0 in thread mode), `component` (`Component`), `slot` (a model's slot), `handler` (which timer of a model ran), and
  `extra` (register index, transition, access kind and class, handler kind, helper ID, or counter, by component).
- `Root`: where the time goes: `Root::Pc` (a raw guest PC, a block start or the PC of a slow path),
  `Root::Time` (time-driven work, shown as `guest:(time)`), or `Root::Idle`.
- `Values`: the six values of a key: host ticks, calls, estimated ticks, bytes, allocation calls, and allocation
  bytes.
- `Aggregate`: the map from `StackKey` to `Values` that the recorder adds to on the machine thread.
- `Profile`: named pseudo-stacks with one value per sample type, what the pprof file holds. `Profile::read` reads
  any pprof file, also one of another writer.
- **Run**: the profiling session of one machine, from build on. The machine gives it a mark at build (`run_mark`: the
  start time and a count of the marks of the process), kept in `Profile::run`.
- **Estimate**: the share of the measured time of generated code that one block gets, from its counted entries and
  its weight.
- `AccessClass`: why a memory access took the path it took: `Fast`, or one of the slow-path reasons `Crossing`,
  `Code`, `Mmio`, `Unmapped`, `Readonly`, `Tap`, `Grant`, and `Stack`.

## How it works
### Choosing the instantiation
- The machine keeps its recorder for its whole life. `EngineExecutor::slices` runs once per stop granule of a
  run call (at most 1 ms, machine-description.md "Run"). It branches once on the recorder's variant, which never
  changes, and runs `slices_with::<NoopHooks>`, `slices_with::<CountingHooks>`, or `slices_with::<RecordingHooks>`,
  which loop over the slices up to the granule's end. Everything a slice calls is generic over `P: ProfileHooks`:
  the run environment `RunEnv`, `execute`, the core events, the instants and their settle chain, the timers, the
  deliveries, and the memory accesses of `System`.
- Probe sites call the hooks without a branch. The `NoopHooks` methods are empty and their arguments have no side
  effects, so they compile away. A value that only the recording instantiation needs goes in as a closure, which
  the others never call.
- A counter has two call forms on the same counts: static, `P::counter(counts, counter, n)`, wherever the compiler knows `P`
  (empty in `NoopHooks`); dynamic, `Counts::count`, one branch on whether the recorder counts, where no `P` reaches:
  behind the `dyn` of the slot table, the middleware and the nets, at the sites outside slices
  (`catch_up_writers`, `pin_set`, debugger memory access, restore), and for every `cache_*` counter of the engine
  cache, also where the CPU's access teaches a page inside a slice. `System::instant`, reached outside slices
  (`Machine::new`, restore), opens its instant with `NoopHooks` when the recorder is off and with `CountingHooks`
  otherwise, so the power-on reset has its count, without frames.
- `RunEnv` forwards the engine's probes (`Env::probe`) to `P`, which maps them to counters and frames. `sim-engine`
  doesn't depend on `sim-profile`.
- The counts are the words of one `CellBlock`, held by the recorder and by its code hooks: generated code adds
  through cells, Rust code adds through a shared handle (`State::counts`, which the engine cache also holds). Only the
  machine thread writes them; the words are atomics with relaxed order.

### Frames and the host clock
- The host clock is `host_ticks()` in `sim-host`: the raw counter of `quanta` (`rdtsc` with an invariant TSC on
  x86-64, `CNTVCT_EL0` on AArch64, a monotonic clock elsewhere). Ticks become nanoseconds with a rate calibrated
  against the wall clock over the machine's life.
- At the build of a machine with a full recorder, `Frames::calibrate` times 10,000 empty open and close pairs. The
  summary reports the number of probes times that cost as the profiling overhead; frame times aren't corrected by
  it.
- The engine reports its own frames through `Env::probe`: `EngineProbe::Open` and `EngineProbe::Close` of an
  `EngineFrame` (`Interpret`, `Translate`, or `Install`, each with the block's start PC). Without workers the
  main thread compiles inside the `Install` frame, so that time counts as translation.
- The machine opens frames for the MMIO path, helpers, models, timers, the NVIC, reconcile, and idle waits.

### Roots
- **Inside a run**, MMIO and helper frames have their root at the PC of the instruction that made the slow call. The
  full recorder's code hooks set a cell to that PC at the `SlowCall` site of each slow load, store, and helper call,
  in generated code and in the interpreter alike. The engine sends `EngineProbe::At` with the kind of call
  (`SlowCall`) before every slow call it passes on, and the probe reads the cell as the frame's root.
- **JIT and interpreter time** goes to block start PCs. The run frame of `execute` has its root at the PC the run
  started at; the estimate moves its time to the blocks (see [The estimate](#the-estimate-for-generated-code)).
- **Time-driven work**, an instant with its timers and deliveries, has its root at `guest:(time)`, not at the stopped
  core's PC, so idle loops and WFI don't collect the cost they didn't cause.
- **Exceptions**: a core event reads the core's active set (`Cpu::active_set`) before and after the event, through
  the hooks `event_begin` and `event_end`, only under a full recorder. A newly active exception is an entry, a
  cleared one a return, and both in one event a tail-chain (`Transition`). The event has its root at the PC after
  entry, the vector target, kept per exception for its return.
- Every frame opened while an exception is active carries it in `StackKey::exception`, the `exception` label.
- A halted core and a wait for host input have their root at `idle`.

### Code hooks
- Compilation is generic: the compiler names the sites of the code it makes (`Site`) and asks the engine's
  `Arc<dyn CodeHooks>`, given at engine construction, what to add there (`CodeHooks::at`). The answer is data, a list
  of `Action`s. The lowering emits one memory update per action on the cell's absolute address. A site without
  actions emits nothing; the linked-cell check before a `Chained` jump appears only when the site has actions.
  The hooks of a machine built off (`NoHooks`) add nothing, so it runs the production code.
- `dyn` calls happen only while compiling and installing, on the compile workers and the machine thread. Workers copy
  cell addresses only. The engine keeps the cell blocks of every installed action alive, so a cell outlives the code
  that writes it.
- At install the engine calls `CodeHooks::installed` with what's known only after Cranelift: the translation's
  hot-path IR instructions (the instructions outside cold blocks; a loop region's split equally across its
  members) and its block's planned cycles.
- The interpreter runs the actions of the sites it has, `FastAccess` and `SlowCall`. It asks the hooks once per
  program and keeps the actions as instructions of their own, only where a site has actions: a program built off
  has none. Its entries are the calls of the `Interpret` frame. A block's program kept for its `Resume` exits is
  that block's unit.
- The counting hooks add 1 to the `chained` counter at every `Chained` site (a chain site that enters a linked
  block, and an internal edge of a loop region).
- The full hooks do the same, set the slow-call PC cell at every `SlowCall` site, and give every unit a slot of its
  own `{ entries, fast_loads, fast_stores, skipped }`, made on first ask in an arena of fixed chunks behind a mutex.
  `BlockEntry` and `MemberEntry` add 1 to `entries`, at the head before the charge and the budget check, so a block
  that exits on its budget counts too; every member of a loop region counts at its own head, and a callee copy is a
  unit of its own. `FastAccess` adds 1 to `fast_loads` or `fast_stores`; `EarlyExit` adds the cycles its exit block
  refunds to `skipped`.
- The slots belong to the recorder, so a flush or a restore loses no counts. At `collect` the slots add up by
  their unit's start PC and booked as keys: compiled entries as the calls of `{ Pc(start), Jit, 0 }`, as the
  interpreted entries are the calls of `{ Pc(start), Interp, 0 }`, and fast accesses as `Component::Access` keys of
  class `Fast`. The run frame of `execute` closes with `close_counted(0)`, so the `Jit` calls are block entries
  only.

### The engine's counters
- The engine sends what it counts as probes, with the run's `Env`: `EngineProbe::Ran { dispatched }` once per
  `Engine::run` or `Engine::step` (also when it ends with an error), with the blocks the dispatcher entered;
  `Translated` after a translation (one that ends in a fetch fault is none); `Flushed` when a run frees the code
  cache; `At` before each slow call; the `Interpret` frame for each interpreted block; and `Formed` with the
  `LoopRegionStats` of each attempt of the loop-region former.
- `blocks` is the dispatcher's entries plus the `chained` counter, so it's exact in every recorder that counts.
- `slow_loads` and `slow_stores` count the accesses that left the fast path and reached the machine. The slow path
  sends `At` after its image test, only for an access the register image doesn't serve, so an access served from
  the image (a load kind, a view, a formula, a store kind at a run-time address) counts in neither, as it counts
  in no `mmio`. It sends `EngineProbe::ImageServed` instead, which feeds no counter.
- The engine keeps one counter of its own: the dispatches that clock background compilation (lockstep,
  `Upgrade::due`, region adoption). It isn't a statistic and counts in every build.

### The estimate for generated code
- The measured time of all `Jit` keys splits across the compiled blocks that ran, by weight
  (`Aggregate::split_jit`). A unit's weight is its entries times its hot-path IR instructions, less the hot-path
  share of the cycles its early exits refunded; a block's weight is the sum of its units'. In a loop region the
  refund goes to the member whose exit skipped the cycles.
- Each block's share goes to its key `{ Pc(start), Jit, 0 }`, without an exception label. The shares add up to the
  measured total exactly; only the split is an estimate. The total includes dispatch and chaining.
- Without weights (interpreter only, or nothing counted) the measured time stays on the run frames' keys.

### MMIO and slow-path reasons
- **Routed path** (`routed`, see [The routed path](mmio.md#the-routed-path)): the production place index and
  block-end rule in every recorder. The frames are `mmio` (lookup and framework), the register key, and one
  model frame around the model's handler, named `model:<slot>::<handler> <register> (incl. gate, booking)`. The gate,
  the booking, and the register handler sit behind one `dyn` call, so the recorder can't split them.
- **Generic path** (`generic_access`, see [The generic path](mmio.md#the-generic-path)): one plain `mmio` frame with
  the register key where the access resolves to a register, without layer or model frames.
- The `mmio` counter counts admitted accesses: statically in `routed::<P>`, dynamically in `admit` behind the `dyn`
  of the generic path, which every master takes. The count of a register is the increase of the `mmio` counter
  across its frame, on both paths, plus the accesses the image served for it. A debug probe's accesses, such as
  the semihosting probe's transfers through the core's debug registers, count in `mmio` under no register frame.
- **Image-served accesses**: a full recorder counts each access the register image serves for its register and
  rooted at its own PC. Its code hooks return `false` from `CodeHooks::plans_image`, so the planner emits no
  `Path::Image` and every such access passes the slow path, whose `SlowCall` site set the PC; the recorder's
  `ImageServed` arm sets the root itself, because no `At` precedes it, and names the register through the
  machine's list of the image mappings. A counting recorder and a machine built off keep the inline image paths
  and take no `ImageServed`.
- **Reasons**: each side books the slow accesses it handles, as `Component::Access` keys rooted at the instruction's
  PC, without time. The engine sends `EngineProbe::Served` for an access its slow path serves in host memory itself:
  `Crossing` (into a page that needs the slow path, or into another region) or `Code` (a store to a page with
  translated code). `System::cpu_access` books every other access once:
  - routed and served by the place index: `Mmio`;
  - generic, by the target of the output that holds the address on the access's port: `Mmio` in a model's window,
    `Unmapped` where no output decodes it, `Readonly` for a store to host memory that the answer doesn't write,
    then `Tap` if a tap of the Watch wants the access (`Watch::answer`), `Grant` if another master's deferred
    writer covers it (`Grants::pending`), else `Stack` (another step keeps the page slow). A routed access whose
    writer defers falls through to `generic_access` and books there only.

### Models, timers, and reconcile
- `timers` frames have one call per agenda entry fired (`System::fire_next`), so their calls equal the `timers`
  counter; `timers ◄ plan` is the time of `System::plan`, once per slice.
- A timer entry of a model is a handler frame `timers ◄ model:<slot>::timer`: a trigger's action, an output's
  scheduled change, an input's sampling, or the noted inputs' reactions. `Instance::fire_timer` returns a `Fire`,
  and the machine rekeys the open frame with the trigger's index, which gives `model:<slot>::timer#<i>`.
- A reaction of a `#[model]` part has no handler frame of its own: a reaction to a sampled input counts in the
  timer entry of its sampling, and a delivery into the core counts in the frame of the instant whose commit
  delivers it.
- `reconcile` frames cover the instant that a run's slow paths made, rooted at the last of them. `Settled` counts
  without time: instants that had work, rounds of the settle loop, and each committed value output
  (`commit <slot>.<output>`).

### Heap allocations
- `CountingAlloc` in `sim-engine` is the global allocator of the board binaries and the perf runners. While no
  machine with a full recorder lives it costs one relaxed load per allocation.
- A machine with a full recorder turns attribution on (`set_attribution`) at build and off when it's dropped. Each
  allocation then adds one call and its bytes to the tally of the calling thread. Only a thread with an open user of
  the tally counts: the thread that built a machine with a full recorder, until the drop of the machine, so machines on
  other threads don't make it count. (The allocator keeps one process-wide count of open users as its fast check and
  each thread its own.) Every probe is a frame boundary and drains the tally into the innermost open frame
  (`Frames::add_allocs`), so a frame carries its own allocations, like its time.
- Allocations with no frame open, and those of compile workers, aren't recorded. The same allocator reports the
  peak live heap (`heap_peak`) for the speed check.

### Function symbols
- `Profiler::set_firmware` takes the function symbols of the firmware with its mapping; the board binaries pass the
  `STT_FUNC` symbols of the ELF. A symbol covers its address (without the Thumb bit) up to its size; one without a
  size reaches up to the next symbol. Of several symbols at one address the first by name stays, and a range that
  would overlap the next function ends where that one starts.
- `collect` folds the guest roots into functions (`Profile::fold_symbols`): a root frame has the name `guest:<function>`
  by the function that contains its PC, so the samples of all PCs of a function share one root name; a PC outside
  every function keeps `guest:0x<pc>`. The values of stacks that fold together add up, and the locations keep their
  PCs as addresses. `guest:(time)` and `idle` aren't PCs and stay; folding twice changes nothing.
- A fast access has its root at its block's start PC and a slow one at the instruction's PC. Both fold to the enclosing
  function, so the function table of the `mmio` view (fast and slow accesses by function) has them in one row. A
  profile of a firmware without symbols shows each PC as its own row. The tables that name raw addresses stay raw:
  the top PCs of a register and the vector target of an exception.

### Memory figures
- `collect` adds the host memory of the machine at that moment as `memory` samples with `bytes`: a gauge, added once
  to each collected profile and never kept between collects. The figures are `Component::Memory` keys of the
  profile's one aggregate, with the `MemoryUse` as `extra` and, for a model's state, the model's slot.
- The engine reports its memory by use (`Engine::memory_use`, `EngineMemory`, through `Executor::memory_use`): guest
  RAM, guest flash, page tables, the generated code of the live blocks, the interpreter programs of the live blocks,
  the code and programs of invalidated blocks until the next flush, and the block cache (the block registry, its side
  data, and the direct slots). Each figure is shallow: what a block's or a table's own boxes point to counts
  where the cache sizes it. The categories (frame names) are `guest ram`, `guest flash`, `page tables`, `translated
  code`, `interpreter programs`, `invalidated code`, and `block cache`. The page tables are virtual size: the host
  commits their pages on use.
- Each model adds its state, `Instance::state_bytes`: `size_of` the model, shallow, so what its boxes and vectors
  point to isn't in it.

### Time the workers are busy
- The engine reads no wall clock. `CodeHooks::worker_clock` injects one: the full recorder's hooks return
  `host_ticks`, the others `None`, and the engine passes it to the pool.
- A worker reads the clock around a job only if there is one, and adds the ticks to one shared atomic counter, which
  `Engine::worker_busy` reads.
- Worker time has its own report, as the context line `worker-busy-ns`, never in `host_ns`.

### The pprof file
- The format is the google/pprof `profile.proto`, vendored with its license in `crates/sim-profile/proto/`. The prost
  structures live in the repository as `src/pprof.rs`; there is no build script. The file is gzipped with flate2.
- Sample types: `host_ns` (measured plus estimated, the default), `calls`, `estimated_host_ns`, `bytes`,
  `alloc_objects`, and `alloc_space`.
- Pseudo-stacks list the guest first: the root (`guest:0x<pc>`, `guest:(time)`, or `idle`), the component (`jit`,
  `interp`, `mmio`, `helper`, `translate`, `nvic`, `timers`, `reconcile`, `access`), then for MMIO
  `reg:<slot>.<register> r` or `w`, and on the routed path the model frame. Every counter is the key of
  `Component::Counter` with the counter as `extra`, written `framework ◄ engine ◄ <counter>` with `calls`: all 37,
  also those with 0 calls. Memory samples are `memory ◄ <category>`, and for the state of a model
  `memory ◄ model state ◄ model:<name>`, with `bytes`. Examples:

  ```text
  guest:0x08000412 ◄ mmio ◄ reg:soc.tim2.SR w ◄ model:soc.tim2::write SR (incl. gate, booking)
  guest:(time) ◄ timers ◄ model:soc.tim2::timer#0
  guest:0x080003a8 ◄ access ◄ load fast
  framework ◄ engine ◄ blocks
  ```

- Mapping 1 is the firmware: its filename, its build-id (the ELF build-id, or the SHA-256 of the file), and the
  range of its loaded segments (`Profiler::set_firmware`). Guest locations have that mapping and the PC as address.
- The run's context is in the comments: `sim-version`, `commit`, `engine`, `host-cpu`, `cores`, `emulated-ns`,
  `models`, `overhead-ns`, `worker-busy-ns`, and the embedder's lines (`Profiler::add_context`). Kind, reason, and
  exception are also sample labels, so `go tool pprof -tagfocus` works.
- The run's mark is the comment `sim-run=<mark>`; the reader puts it back into `Profile::run`, not into
  `Profile::comments`.
- The writer and the reader keep what a foreign profile carries: the period type and period, the frame filters
  (`drop_frames`, `keep_frames`), the mappings after the first, and the units of numeric labels
  (`LabelValue::Measure`). A `Str("")` label reads back as `Str("")`, not as a number.

### Command line and library
- `--profile=<file>` on the board binaries builds the machine with a full recorder and writes the profile of the
  whole run when it ends; `--profile-views=<views>` also prints those views to standard error. `--stats` builds a
  counting recorder (`--stats --profile` a full one, which counts too) and prints the 12 run counters in the
  `SIM-STATS` line.
- With `--profile`, the run installs a `ctrlc` handler. The first SIGINT or SIGTERM raises the run's `Interrupt`, which
  asks the machine's `StopHandle` to end the run at its next stop granule; the process writes the profile and the process
  exits with 130. A second signal exits at once with 130. Without `--profile` signal handling stays the same.
- `sim profile show <file> [--view <view>]` (`sim-cli`) renders a profile as plain text. The views (`View`) are
  `summary` (the default), `mmio`, `models`, `irq`, and `memory`:
  - `summary`: the context, the real-time factor, host time by row (JIT with its estimated split, interpreter,
    helpers, translation, MMIO path, models, timers, NVIC, reconcile, idle, and other), the engine counters, and the
    heap allocations by the same rows;
  - `mmio`: the registers with their counts and top PCs, the fast and slow accesses with their reasons by function (the root name, [Function symbols](#function-symbols)),
    and the frames of the slow path;
  - `models`: handlers by total time, the agenda, rounds per instant, and the outputs committed most often;
  - `irq`: per exception the entries, their rate, the entry and return times, and the time caused in the handler.
  - `memory`: the memory categories by size with their share, then the 15 models with the most state.
- `sim profile show <file> --diff <other>` (or `--view diff` with `--diff`) shows two profiles side by side: host
  time by summary row, guest functions, model handlers, engine counters, memory categories, and the state per model,
  each with the base, the other profile, Δ (the other minus `<file>`), and Δ%, for the 15 keys that changed most; a
  key on one side only is `new` or `gone`, and a missing figure and a Δ% on a base of 0 show `-`. `--diff` with
  another `--view` is a usage error. The library has `sim_profile::render_diff` next to `render`; `View` lists only the
  single-profile views, so `--profile-views` can't name `diff`. `render_diff` works out the figures of each side on their own, then subtracts them; memory figures are
  gauges and are never added up across the two sides.
- `Profile::merge` adds the values of equal stacks. Only profiles of the same run merge (else `ProfileError::Run`;
  different sample types: `ProfileError::SampleTypes`), and on an error the profile stays the same. The context
  comes from the profile merged into; what it leaves unset (mapping, period, filters, comments, time stamp, duration)
  comes from the other.
- A library user reads the counts of a part of a run as the difference of two `Profiler::counts` (`RunCounts::since`).

## Details and edge cases
- The run counters of `--stats` are diagnostic output, not a stable format. The flips of the engine cache count one
  per changed cell whose readers (places and entries) went to the cache ([invalidation](memory-access.md#invalidation)).
- `collect` and `write` can run at any time and cover the run up to that moment.
- `BuildOptions::profiler` called twice: the last recorder wins.
- A frame opened beyond `DEPTH` counts but stays out of the record, and its allocations go to the innermost recorded frame.
- Callees of an interrupt handler count in their own blocks, not in the handler's.
- The aggregate finds a key's slot through a table of 256 hints, indexed by a hash of the packed key and verified on
  every hit, in front of a `HashMap` with foldhash at a fixed seed. `Aggregate::entries` sorts by packed key, so the
  output depends on neither the hash nor the insertion order.

## Guarantees
- The recorder never changes guest behavior: a machine built off, counting, or full does the same guest work, with
  the production routing and run exits. A full recorder plans the register image's words at constant addresses
  through the slow path instead of inline, so its generated code differs there, and the guest work stays the same.
  Tests run firmware with each recorder and compare the outputs (`crates/sim-machine/src/boundary_tests.rs`,
  `crates/sim-board-stm32u585/tests/profile_models.rs`).
- A counting and a full recorder count the same, because an access the image serves counts in no counter. The
  counts equal those of the always-on counters they replaced, less the accesses the image serves, and so does the
  `SIM-STATS` line (`crates/sim-board-stm32u585/src/recorder_tests.rs`, against fixtures of main).
- Counts that don't depend on the tier are equal in `compile_first()`, `interpret_only()`, and a warm-up with the
  main thread compiling: per-register counts sum to the `mmio` counter, less the debug probes' accesses, plus the
  image-served accesses, slow accesses by reason sum to `slow_loads` and `slow_stores`
  (`tests/props/slow_reasons.rs` of `sim-board-stm32u585`), and block entries sum to `blocks`.
- Code compiled with hooks that add nothing is the production code: the CLIF of a block built off is the CLIF of the
  engine before code hooks, except that the frame offsets of the fields after the removed `CHAINED` and `SLOW_PC`
  fields are 16 bytes lower (`crates/sim-engine/src/hybrid/tests/region_code.rs`).
- Coverage sees every probe site, because no site branches on the instantiation: llvm-cov counts a generic function by
  its best instantiation, so code only one instantiation runs would stay uncovered. Engine tests run with a test
  `Env` that counts the probes and test code hooks that act at every site, and each machine probe site has a test.

## Performance
- Off: one branch per `slices` call (one stop granule) in `EngineExecutor::slices`, one branch per access admitted
  on the generic path and per cache counter (every `cache_*` counter takes the dynamic form), one branch per instant
  or site outside slices, and one relaxed load per allocation. Probes compile away; generated code has nothing
  added.
- Counting: one counter update per slow call, delivery, timer entry, commit phase, and admitted access, one per run
  (`Ran`), and in generated code a linked-cell check and a counter update per chained transition.
- Full: a probe pair costs about 20 to 40 ns, comparable to a routed MMIO access of about 150 to 250 ns, so
  per-access figures stay inflated; the summary reports the calibrated overhead. Its code hooks add a counter update
  per block head, per fast access, and per early exit, and a PC store per slow call.
- Compiling a block calls the code hooks once per site in every recorder.
- The calibration test (`crates/sim-board-stm32u585/tests/profile_calibration.rs`, `props` class) compares the
  estimated share of each of the top 10 blocks with the host instructions callgrind counted in that block's code
  (`Engine::code_ranges` maps host addresses to blocks), with compile-first on S1 and S3-timer. It accepts 5
  percentage points; the largest difference is 1.8 points on S1 and 2.1 on S3-timer.
- The file size doesn't depend on the run length: the samples form an aggregate.

## Limits
- The memory figures leave out the compile workers' queue and the IR of their jobs, and each figure is shallow.
- The diff view has no Δ for the tables of the other views (MMIO registers, IRQ lines, timers), and no `--top` or
  `--by`.
- No fetch counts, and no per-layer split of the generic slow path.
- No profile of a part of a run: the build chooses the recorder, and that recorder covers the whole run (counts of a part are
  differences of `counts`).
- The run code generic over `P` (`slice_with` and what it calls, and through `RunEnv` the engine's run, dispatch
  loop, handler, and interpreter paths) exists three times, which makes the binary larger and slower to compile;
  models, paths, and nets aren't copied.
- The calibration test runs compile-first only, so the weights of background compilation and of loop regions aren't
  calibrated.
- With compile workers, which tier runs a block isn't deterministic; the count tests use the deterministic modes.
- A model's timers have no names: timer frames have the numbers `timer#<i>`. Schedule and restart counts of timers aren't
  recorded.
- `CNTVCT_EL0` runs at 24 MHz on some hosts, so single short events are quantized; sums have no bias.

## Invariants not enforced by types
- **`profiling-frames-balanced`**: every close of a profiling frame matches an open frame (`debug_assert!` in
  `Frames::close_counted`, `sim-profile` `frames.rs`). No type carries it: the probes open and close the frames in
  separate hook calls (`ProfileHooks::open*` and `close*`, `sim-machine` `profiling.rs`) on different code paths of
  the machine, the JIT and the models, so no single scope owns a pair. Exit: a guard type that `open` returns and
  `close` takes, where the hook sites allow one. In a release build an unbalanced close counts as a probe and
  records nothing. Test: `an_unbalanced_close_is_a_debug_assertion` (`frames.rs`); every profiling test of a debug
  build runs the probe sites against the assertion.

## Decisions
- Statistics are the recorder. Why: one mechanism for the counters of `--stats` and the profile; the always-on
  counters cost a counter update on every run, also where nobody reads them.
- The build chooses the recorder, nothing switches it during a run, and it covers the whole run. Why: no
  window bookkeeping, no flush when profiling changes, and the power-on reset is part of every count.
- Compilation is generic: profiling emits its code through code hooks. Why: the engine knows
  sites, not profiling; a machine built off compiles exactly the production code, and the recorder owns its counts,
  so a flush or restore loses none.
- MMIO counts statically where the compiler knows the type and with one branch at `dyn`. Why: models, paths,
  and nets stay one type each; the branch is on a variant that never changes, so it's always predicted.
- One generic run code over `P: ProfileHooks`, chosen once per `slices` call: one stop granule of a run call. Why:
  a runtime check at every probe site cost 0.4 to 1 % of an interrupt and 0.3 % per routed access.
- Probe sites are hook calls, never a branch on the instantiation. Why: coverage merges instantiations by their best
  count, so a branch leaves code that no instantiation covers.
- Always on, in every build: the engine's dispatch counter, because it clocks background compilation (without
  workers a branch per dispatch would cost what it saves); the branch at the `dyn` boundaries; and
  `jit_compile_jobs`, an atomic of the compile workers outside the machine thread the recorder lives on.
- Counters and boundary timers, no sampling, and an estimate for generated code. Why: deterministic counts, and no
  timer inside generated code.
- Weights are hot-path IR instructions less refunded cycles, not code bytes. Why: code bytes put most weight on the
  cold stubs of memory accesses and were 22.6 points off on S3-timer.
- The routed MMIO path has one model frame including gate and booking. Why: the gate, booking, and handler sit behind
  one `dyn` call.
- The `SlowCall` site's action stores the PC of a slow call in a cell. Why: a constant store per site (the
  cell's host address and the PC are constants of the code), and no PC tables to look up.
- Each side books the slow-path reasons it handles. Why: page bits can't tell a tap from a grant, and no
  placeholder reason passes between the crates.
- One shared busy counter for all workers, with an injected clock. Why: the engine stays free of wall time, and
  jobs are far enough apart that one counter has no contention.
- The time of an instant has its root at `guest:(time)`. Why: idle loops and WFI would otherwise collect cost they didn't
  cause.
- One gzipped pprof file and a text viewer. Why: speedscope and `go tool pprof` open it, and nothing else ships.
