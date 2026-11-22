# Reactive state: decisions

Status: signed off by the human in the design discussion; four design reviews applied
Item: `A-reactive-state`
Read first: [reactive state](README.md), [phases](phases.md)

The decisions of the design, each with its reason in one line: D1 to D21 and the time naming from the design
discussion, G1 to G8 from the gaps found while writing it down, R1, R3, R4, R5, R8, R9, and R12 from the first design
review, V1 to V4 from the second, H1, H3, and H4 from the third, `DR4-master-ports` from the fourth, and the
`DP1-`, `DP2-`, and `DP1b-` entries from the implementation of phases 1, 2, and 1b. The other numbers of each review
were findings applied to the text, not decisions. The plan of the topic's workspace assigns each decision to its
phase ([phases](phases.md)).

- D1: six phases (cells and tracking, time, model and ports, access path, transfers, caches), in this order, each
  moving every user of what it replaces. Why: one mechanism per concept, with no parallel old and new paths.
  Amended in the phase-1 plan review (human 2026-11-08): the register image (page size, one image per register
  block, reads at memory cost, inline stores) is its own phase 1b after phase 1, with a spike first. Why: four plan
  reviews found its holes there, apart from the tracking.
  Amended after the phase-1b spike (human 2026-11-10): phase 1b runs after phase 2. Why: the hot register reads
  (USART ISR, TIM SR and CNT) are read hooks that read the time, so their memos stay direct and serve no image word
  until phase 2's expiry; built first, the image measured P1 +13.7 %, P4 +8.1 %, and P2 +4.8 % with no row faster,
  and phase 2 would rework the image path for expiry. After phase 2, the image is built once, with expiry known.
- D2: this design fixes the model interface word for word, the promises, the phases, and the cross-cutting facts;
  the plan lays out each phase and answers its design inputs. Why: the human reviews the public API and user docs
  once; mechanisms need measurements only the phase has.
- D3: one cell type `State<T>` (changed means a different value at the commit); `#[model]` with a public description
  whose fields are parameters and a private `Model`; generated field cells, accessors, the reset, and a typestate
  builder; `#[read]` and `#[write]` on fields and registers; `Effects` instead of `Sys<Self>`. Why: all model state in
  tracked cells, so no read escapes the tracking, and machine authors see only the description.
- D4: outputs are marked by `pub`: a value output is a memoized view, a stream output a `Stream<T>` field; arrays are
  sized by `PortIndex`. Why: the framework derives an output's value and schedule from one source, the view.
- D5: inputs are `pub` fields whose type says the kind (`Sampled<T>`, `Polled<T>`, `Each<I, T>`); reactions are
  `#[on(input, when)]`. Why: an input whose guard is false schedules nothing, decided by the tracking.
- D6: the description is the part; port handles are generated methods; `.to` is the one wire primitive with
  resolution by value type; a mux is a model; the pin pair is the one built-in bundle. Why: one connection primitive
  and no mux mechanism in the framework.
- D7: `Timeline` over `Instant`, queries only on `Seek`; `Clock` and `Counter` as framework timelines; `#[continuous]`;
  views memoized, `#[view]` dropped; models never store anchors; loads through the `_mut()` handles (R5). Why: a
  counter is a view of time, nothing is moved forward, and anchor continuity belongs to the framework.
- D8: `#[on(timeline, when)]`, `Latch`, `Step`, and model-implemented timelines with a named exception. Why: one
  `#[on]` for inputs and timelines at exact instants, and an open set of timelines (RTC calendar, frame progress).
- D9: `MemorySystem` (attributes and errors), `Request<M>`, `Route<M>` with `.within`, and interconnects instead of
  `AddressSpace`. Why: the route comes from the machine description, and the framework needs only kind, size, and
  lanes from the memory system. Amended in the phase-4 plan (`OD4-13`; the place range, human 2026-11-17, and
  writes, human 2026-11-18): `.within(range)` states the range around the accessed address in which a step gives the
  same answer; without it, the range is the accessed bytes. For `Route::forward`, the same answer is the same changed
  request, its address moved as far as the accessed address moves. A kept forward carries the access's own master and
  data, and its attributes unless the step replaced them; a write whose data a step replaces is a call.
- D10: `Selector`, observers as plain acting middleware, and `#[access]` rules over attributes. Why: a switch between
  known selector values invalidates nothing, and an observer is slow only where it acts. Amended in the phase-4 plan
  (`OD4-9` (a); call places, human 2026-11-17 and 2026-11-18): a call place runs only its acting steps, its
  forwarding steps, and the target. It keeps the answer of a pure step that answered, runs the steps behind an answer
  the walk never reached, and runs the access rules again on every call; behind a forward whose request changed, it
  walks the chain afresh.
  Amended 2026-11-19 (human Q30 (a)): an `#[access]` rule decides from the access's attributes and the model's
  state; the framework memoizes it like any view, so a change of a cell it reads decides the next access again. Why:
  a privilege or security bit per channel or register (GPDMA's `PRIVCFGR`, and RCC's, EXTI's, PWR's, GPIO's) hides its
  fields exactly as `Hide` does, and the read methods would take the fields' storage away.
  Amended 2026-11-20 (human Q33 (a)): `Selector::Key: Clone + Eq + Send + 'static` (the machine keeps the key values
  and is `Send`; keys are told apart by `Eq` and named by a counter, so `Hash` goes), and the build refuses a
  selector's owner that is both a step and the target of one path (`BuildError::SelectorOnItsOwnList`). Why: the
  bound shows at the `impl`, the trait asks only for what the machine uses, and the refused layout would strip the
  owner's rule reads.
- D10 naming: `MemoryAccessMiddleware<M>` and `MemoryAccessMiddlewareMut<M>`, and the glossary term "memory access
  middleware" instead of "path element". Why: the Rust `Index` and `IndexMut` convention, and a term that says what
  it is.
- D11: `Latency` as a chain of (clock, edges); `Reply::stall_until`; completion, minimum occupancy, and master reset
  owned by the framework; `Route::pass`, `forward`, and `answer`. Why: latencies are exact without conversion, and the
  phase between clocks comes for free.
  Amended 2026-11-19 (human Q31 (a), spike SP4-LDM): an instruction whose access waits out a latency runs again at
  the completion, as for a stall; the accesses from the first timed one on are answered from a log, the earlier ones
  run again. Why: generated code can't stop inside an instruction, and logging every slow access costs 3.7 % to
  7.3 % on the MMIO rows.
  Amended 2026-11-20 (human Q36, (d) for stores and (a) for loads; spike SP4-POST): an instruction's stores after
  its first access are posted. Each lands at the next edge of its output's clock after the access before it, as the
  CPU's access, before the hardware actions of its instant; the core neither waits nor replays, and on a slower
  output the CPU is held until the last landing. A posted store's answer (middleware refusals, the RCC gate, an
  unmapped address, the target's `#[access]` rule) is decided at the instruction's instant, so a refusal is a precise
  fault; only the target's write method runs at the landing. A register whose write method returns `Reply` (it can
  answer an error, a stall, or a latency) isn't posted. A master reset drops its posted stores, the posts are snapshot state, and a posted store waits at an
  occupied output without holding its master. The loads of one instruction run at its instant, in program order,
  each once. An action occupies its output until the next edge of the target's bus clock against other master ports
  and later instants. Why: each write happens once, in order, one bus cycle apart, as on the chip, so an `STM` that
  sets and resets a pin drives its pulse; the M33 has only precise data bus faults (PM0264 r8 §4.3.12.2 Table 77,
  TRM 100230 §1.4.1); no bench row posts a store (every row within +0.073 %), and a posted store costs about 6.5 k
  Ir; a load's value is needed at once, so loads can't be posted.
  Amended 2026-11-20 (human `OD4-29` to `OD4-32` and Q7): only a store with an action is posted; a write method
  that returns `Result` isn't posted either. A store without an action (memory, a storage field) and a store to the
  core's own registers complete at the instruction's instant, even after a posted store of the instruction. A store
  that waits for an earlier post's landing replays the instruction, and each posted store lands once; for that
  case this replaces "the core neither waits nor replays" above. An action occupies its output until the next edge
  of the output's clock. Why: the fast paths stay, the order a store
  without an action gives up is visible to no firmware on its own core, and each write method still runs once.
- D12: a transfer is a value with beats, read-ahead, and accesses; it is offered as a value output and run by a master
  port. Why: models never access the bus, and the framework knows no transfer fields.
- D13: `progress` brings the model's cells up to date; errors arrive through the outcome; connectors and the DMA
  handshake, served at most once per acknowledge. Why: cells are always the truth when read, and the acknowledge
  follows the access exactly, also in bulk.
- D14: `TransferMaster` holds transfer, progress, and arbitration in one impl; linked lists are `Link` steps; the
  framework calls `progress` at fixed points, with its contract covered by the oracle tests. Why: everything about
  transfers in one place, and a linked list as a typed state machine.
- D15: a cache is middleware, a transfer master, and a register target; a hit is a bypass (`CacheRoute::bypass()`,
  R3); contents are not modeled. Why: the same result for correct firmware without an observer per write or a break
  of the JIT's direct memory reads.
- D16: `block_latency` answers a JIT block's known accesses with one memoized answer (a method of
  `MemoryCacheMiddlewareMut`, R3); the framework records block executions. Why: one green check per execution, with
  nothing the model writes to keep it valid.
- D17: the D14 `Block` is named `Transfer` again; `MemoryTransferMiddlewareMut` (R3's name) keeps transfers in bulk
  past acting middleware; GTZC partial refusal is per access for the refused range. Why: Block is the JIT's unit in
  the glossary, and bulk must survive GTZC.
- D18: a peripheral's RAM is a plain memory component that the peripheral uses only through its own transfers. Why:
  no tracking of model reads of memory, and contention on the RAM follows from arbitration.
- D19: the executor issues instruction accesses; the core's exception sequences and the debugger's requests are
  transfers; masters run on a clock input. Why: one access mechanism for every master, with stacking and the vector
  fetch in parallel on their ports.
  Amended 2026-11-20 (human Q35 (a), spike SP5-EXC): the core hands each exception sequence's transfers to the
  framework in the call that forms them (`on_event` and `helper` keep a parameter for it); where every access answers
  in that instant they run there, and only a transfer that waits holds the core and ends in its `progress`. Why: a
  separate `progress` call per sequence measured p3 +8.7 % and s3_timer +11 % (+5.3 % and +6.7 % with a closed form);
  running them in the call measured p3 -0.7 % and s3_timer -0.9 %.
  Amended 2026-11-20 (human Q35b (b)): the parameter is a concrete framework type that only the machine (and the
  harness's test core) creates, `CoreTransfers<'_>`, with `run(&mut self, transfers: &mut [CoreTransfer]) -> Ran`
  (`Ran::Ended` or `Ran::Waits`); `on_event` and `helper` take `xfers: &mut CoreTransfers<'_>`. Why: only the
  framework runs beats, as only the bus creates `BusAccess`, and no `dyn` call.
  Amended 2026-11-20 (human Q37 (a)): `CoreTransfers<'_, M>` and `CoreTransfer<M>` live in `sim-periph`, their
  constructor framework-only; `run` reaches the machine's runner through one `dyn` call per sequence, none per
  beat. Why: `sim-periph` can't name `sim-machine`, so a concrete type there has one indirect call; a runner type
  parameter would make the runner trait public and compile the core's exception code in each board's crate. SP5-EXC's
  variant B measured this shape.
- D20: `TestCore` and `Harness` build a regular machine through `Machine::build_with`; they come in phase 3, and
  phases 1 and 2 adapt today's harness (G7). Why: tests run through the real interconnect and its checks, with no time
  or delivery code of the harness's own, and `TestCore`'s ports need the port types of phase 3.
- Time naming: `Instant` is a point (count of the root clock), `SimDuration` a span; `SimTime` disappears. Why: a
  point and a span are different types, and the old name meant a point.
- D21: user docs under `docs/reference/model/`, a guide, and the changed pin and UART pages, each landing with the
  last phase it needs; the planned files in this directory. Why: the user docs are the focus of the human's review,
  and doctests keep each page true from its phase on.
- G1: the result of an `#[access]` rule is `RegisterAccess<E>` (`Allow`, `Hide`, `Refuse(E)`), `E` the memory
  system's `Error` (human 2026-11-17). Why: `Access<M>` is the transfer access (D12); a refusal answers any error
  its memory system defines, and the framework names no bus's errors (Open/Closed).
- G2 (amended by V4): a description without required parameters implements `Default` (generated); with required
  parameters, the typestate builder; no generated `new()`. Why: the standard trait where nothing is required, and one
  way to build each description.
- G3: `Each<I, State<T>>` holds one cell per index, with the index rule of ports. Why: per-channel state indexed like
  the channel's ports.
- G4: `block_latency` returns `BlockAnswer` (`Miss`, `Hit`, `HitWithLatency(Latency)`). Why: D11 has no zero latency.
  Amended 2026-11-20 (human Q38, spike SP6-CACHE F3): `HitWithLatency` goes; `BlockAnswer` has no hit with latency.
  Why: ICACHE and DCACHE1 hit at 0 wait states, a `Latency` resolves at the access's instant and so is no constant of
  a block, and a variant no model uses would need a test model of its own.
  Amended 2026-11-20 (human Q39, spike SP6-CACHE F12): `BlockAnswer::Uncached`: a cache that takes no part (ICACHE
  with `EN` = 0, a position that doesn't cache) gives the block no check and no record; a change of the answer
  translates the range's blocks again. Why: a disabled ICACHE answering `Hit` cost s1_coremark +16.4 %.
  Amended 2026-11-20 (human Q40, spike SP6-CACHE F9, F10): the framework records uses per line of the cache's
  `LINE_BYTES` and every per-access hit; `self.last_used(addr) -> Option<LastUse>` (opaque, `Copy + Ord`) and
  `self.recorded_hits()` take `&mut self`; `HitCounted` blocks count; a hit writes no cell (`bypass().within(line)`),
  and a monitor register is a read action. Why: one order for block and per-access uses, no write per hit, and views
  stay free of records that change every block execution.
  Amended 2026-11-20 (human Q42, phase 6 design review): `PortNumber::wrapping(k)` beside `TryFrom`, so a cache's
  slot index from an address needs no check and no named exception.
- G5: timelines have `map` and `zip`; `Reply::err(e)` exists, with `Reply::ok` from phase 3 on, and the harness's
  `access` returns a `Reply`. Why: outputs combine timelines, an error answer needs a constructor like
  `Reply::ok`, and the L3 tests of phase 3 keep their form in phase 4.
- G6: the pin pair is a `pub` field `Pin<Sampled<Level>>` or `Pin<Polled<Level>>` plus a `pub fn` of the same name
  returning `Drive`. Why: the connector rule, on one shared wire.
- G7: `Harness` and `TestCore` (D20) and `testing.md` come in phase 3; phases 1 and 2 adapt today's harness. Why:
  `TestCore`'s ports need the port types of phase 3.
- G8: phase 1 memoizes the existing outputs under the tracking (announce and collect go); phase 3 changes the output
  syntax to `pub fn` and ports. Why: each phase moves every user of what it replaces, and the port syntax belongs
  to phase 3.
- R1 (extended by V3): the actions of one model in one instant run in a fixed order: the bus access first, then the
  hardware actions in source order, each seeing the writes of the earlier ones; across models nothing changes
  (effects one instant later). No merge functions and no override; the order gives
  set-wins for latched flags, pop-before-push for FIFOs, and a TIM slave-mode reset over a CNT write (a model
  decision; RM0456 is silent). Why: one rule read in the source; an override waits for its first real user.
- R3: a bypass exists only in `MemoryCacheMiddlewareMut<M>`, whose request step returns `CacheRoute<M>` (a
  `Route<M>` or a bypass) and which holds `block_latency` (`BlockTiming` merged in, with `last_used` and
  `block_hits`); `Route<M>` has no bypass; the build checks every placement of a cache middleware statically (on
  the targets, V2). The
  family: `MemoryAccessMiddleware`, `MemoryAccessMiddlewareMut`, `MemoryCacheMiddlewareMut`, and
  `MemoryTransferMiddlewareMut` (was `MemoryAccessRangeMiddlewareMut`). Why: the capability to bypass is a type.
- R4: reset kinds are the model's own (`#[derive(ResetKind)]`, only with more than one); `#[survives(kind, ..)]` on
  cells, `#[continuous]` methods, ports, and the transfer output; `self.reset(kind)` resets everything not marked to
  survive it (cells, counters to 0, clock phases, inputs rejoined, its transfers dropped without progress, arbiter
  state), `self.reset()` everything; retained stream items and other masters' stalled accesses stay; from outside, a
  model is rebuilt, and hardware resets arrive as inputs. Replaces D3's "read, reset, write back". Why: the
  framework-owned state of a model resets with its cells, as on the chip.
- R5: each `#[continuous]` method gets a generated `<name>_mut()` handle for actions: `load(v)` on a counter,
  `restart()` on a clock, with no `fx` argument; at the commit the continuations apply first, then loads and restarts,
  and two loads follow R1's order. UG is the preloads taking effect, a restart of the counter clock, and a load of 0.
  Amends D7. Why: the framework owns anchors, and a load or restart is an explicit change of one.
- R8: each `progress` call delivers the words read since the last call (`read_words: &[u32]`, in beat order); a
  model that needs all words appends them to its own cells; a snapshot calls `progress` first; the framework creates
  a buffer of `TransferMaster::READ_BUFFER_SIZE` words once at build and calls `progress` when it is full. Why: no
  framework buffer of unbounded size in the snapshot and no allocation per transfer.
- R9: the four middleware traits have `type Position: PortIndex` (an enum: the hardware names its positions, `()` for
  one position); steps receive `pos`; memoization keys include the position; the description has one handle per
  position (`icache.code()`), or `x.middleware()` for one position; a clash with a port name doesn't compile. Amended
  2026-11-19 (human Q28 (d)): the model declares each handle as a `#[position] pub fn` returning its variant, as it
  declares a value output (`rcc.usart1_bus()` for `BusGate::Usart1`), one per variant. Why:
  one model at several places (ICACHE, GTZC1, RAMCFG) with one implementation.
- R12: the phases are cut along D3's seams: phase 1 brings cells and tracking into today's model structs, phase 2
  time, phase 3 the `#[model]` module with everything that needs it (description, parameters, ports, `Effects`, reset
  kinds, wiring, connectors, and the harness). Why: phase 1 can't remove `Sys<Self>` before phase 2 replaces its time
  parts, nor make `Model` private while port handles are typed by it.
- V1: with each request value it delivers to the DMA, the framework carries the number of acknowledges the requester
  had sampled when that value was produced; a `Pace::Request` access starts only when the delivered request is
  asserted and that number equals the acknowledges appended; no count in model code; a requester with a stopped
  clock isn't served again until it samples. Why: the DMA tests a sampled copy of the request, so a rule on delivery
  instants serves a stale request twice, and the count makes the sampled value itself say which service it asks for.
- V2: the cache build check is on the target: at every position of a cache middleware, every target behind is a
  memory component or a derived memory page; a bypass returns the target's content through the pure data
  transforms behind and skips acting middleware, latencies, and refusals, which apply to the refill; a refusal
  changed after a fill still hits, with a cache warning. Why: acting middleware sits between ICACHE and SRAM or
  flash on the chip, and the hardware cache, too, answers a hit without asking it.
- V3: R1's order extended: bus accesses first, in the order of their master ports in the machine description (the
  interconnect input order), then hardware actions in source order, each seeing the earlier ones' writes; this
  covers aliases, several windows of one model, and middleware at several positions; visible order effects are
  model decisions. Why: occupancy is per interconnect output, and an occupancy per model would invent a delay
  between separate slave ports.
- V4 (amends D3.4 and G2): setters only on the builder: `X::builder()` .. `build()`, `build()` only once every
  required parameter is set; variant helpers return a builder; without required parameters `X::default()` too; no
  associated function per parameter, no setters on the description, no `new()`; `build()` and `default()` create the
  identity. Why: one item per name on a type (C-CTOR, C-BUILDER), and a setter and a builder start of the same name
  don't compile together.
- H1: GPDMA moves to the new form in phase 3 except its beat engine, as a named follow-up step: it keeps the `bus`
  parameter in its actions (with the deferred writer and `#[catch_up]`) and appends its own acknowledges to its
  `Handshake` connectors, both only for GPDMA, their only user, without an adapter between old and new ports;
  phase 5 moves its beat engine to `TransferMaster` and removes both. Why: the transfer mechanism that replaces them
  comes with phase 5, and one user keeps the old form for two phases only.
- H3: `Access<M>` carries no error; `Beat` and `Link` each map a refusal with `on_error(&self, slot, e: &M::Error)
  -> OnError<E>`, `E` the master's error type (`TransferMaster::Error`); GPDMA's beat answers `Stop(Dtef)`, its
  link `Stop(Ulef)`. Why: one access type for every master, which also keeps `AccessRange` simple.
- H4 (amends D20): `Harness::default()` with an implicit `TestCore` whose port and test bus reach everything placed;
  `.at(addr, placeable)` places a model's register window or a `Memory::new(bytes)` (amended 2026-11-18, human
  Q19 (b): no `d.window()` until a model has a further window); `.with(range, middleware)` places a middleware
  position (from phase 4, with the positions); unconnected ports of placed models get `TestCore` sources and
  recorders at `build()`, reached through the models' port handles; wiring between models before `build()` stays;
  overlapping placements are a `BuildError`; `Harness::of(d)` places one model at 0; a test of restricted reach
  builds a real machine description with `Machine::build`. Why: a test names where each part sits and nothing else,
  and the test core needs no name in tests.
- `DR4-master-ports` (design review, round 4): a trait `MasterPorts { type Port: PortIndex; }`, from phase 4,
  declares the master ports of every master: the core (`CorePort`), the debugger, and GPDMA (`GpdmaPort`, for its
  kept `bus` parameter, `bus.on(port)`); `x.port(p)` works for every implementor; from phase 5,
  `TransferMaster<M>: MasterPorts` has no `Port` of its own. Why: the core and the debugger are masters before they
  are transfer masters, and one way declares the ports of every master.
- `DP4-core-eppb` (part 4.15a, human 2026-11-21; public API, `memory-access.md`): `CorePort { CAhb, SAhb, Eppb }`;
  the core's port rule sends the external PPB range to `Eppb`, which a board wires to its own `Bus` (the U585:
  the DBGMCU). Why: it is the M33's third bus interface (TRM 100230 §2.4), every master keeps one way of wiring,
  and the external PPB stays off the matrix.
- `DP4-window-rule` (part 4.15b, human 2026-11-21, Q12 (a); public API, `model.md` "Access rules"): `#[access(..)]`, a
  rule for every offset of a model's window, gaps included, at most one per model, run before the register's rules;
  it takes the offset after `attrs`. Why: the core's `check` goes with the register policy (4.15b), and an
  unprivileged access to a PPB offset without a register must still fault.
- `DP1-checkpoint-speed` (phase-1 implementation, human 2026-11-09): at the checkpoints of phases 1 to 5, the gate's
  speed rows are measured and recorded and may be above main's baseline; the phase-1 values become the topic's
  interim reference, no later phase is slower than the previous phase's recorded values, and at the merge after
  phase 6 main's baseline holds without exception. Why: the tracking of phase 1 pays its cost before phases 2, 1b,
  and 5 bring their gains, and main never sees a regression because the workspace merges once.
- `DP1-peripheral-count` (phase-1 implementation, human 2026-11-09): a description with more peripherals than the
  cell ids have slots for fails `Machine::build` and `Machine::build_with` with
  `BuildError::TooManyPeripherals { count, max }`, where `max` is 4094: a cell id has 12 slot bits, the core is
  slot 0, the peripherals are slots 1 to n, and slot 4095 is the slot of a cell without a place; no user doc names the
  error. Why: a slot past the last one with ids would alias another slot's cells, and the build refuses it before
  anything runs.
- `DP1-tracking-layout` (phase-1 implementation, human 2026-11-09): the cost rule holds: an action costs in
  proportion to the cells it changes times their readers, and an action that writes nothing and reads nothing costs
  about zero; every per-operation loop runs over the words an operation touched, never over a model's width. The
  layout that keeps it:
  - one dirty row per slot, sized by the model's cell count at build, over one thread-local word buffer whose word
    0 is the scratch word of a cell without a place; a cell id keeps 32 bits, 12 slot bits and 20 index bits;
  - each cell stores its place, encoding E2 `{value, pos: u32, mask: u64}` (`State<u32>` 16 bytes); the three
    encodings measured (E1 also stores the id, 24 bytes; E3 stores a bit index, 12 bytes) were within 1.5 % of each
    other on every speed row, so the measure did not decide, and E2 stores each fact once and keeps the mask a
    write ORs ready, without the shift of E3 (P1 +1.4 % against E3's +1.9 %, against spike 5);
  - each word of the buffer has a mirror of the owner's row watch, and a tag per row says whose row watch and
    which version of it the mirror holds: a write ORs its bit and lists its word only where the mirror has the
    bit, so an unwatched write lists nothing and its operation takes nothing. A filter at the take instead cost 8
    to 27 % on the speed rows ([failed approaches](../../../FAILED_APPROACHES.md), "The watch filter at the take");
  - the recorder stays a `const` thread-local of `Cell`s and leaked `&'static` slices, reached by one
    `%fs`-relative load, over a tracker handle per cell, which measured up to 4.3 % slower (P1, s3_timdma, s4) and
    records nothing for a cell the visit can't reach;
  - read masks are sparse: a memo's and a route entry's mask is its sorted list of (word, bits) pairs, and a
    per-word index of the memos and entries that read a word turns a drain into a visit of the taken words only;
  - frames and walks are closures (`track::frame`, `track::walk`, `sim_periph::route_walk`): each closes when its
    closure returns, so they nest by construction and no close comes out of order;
  - a replaced cell is a drop count, not a flag: the recorder counts the drops of placed cells in the open
    operations, an operation's `Mark` keeps the count at its open, a take says a cell was replaced only if its
    row listed a word and the count moved since its mark, and the outermost operation's close resets the count, so
    a drop reaches the take of its own operation and the operations around it, never a sibling or a later one;
  - the leak bound: each of the five thread buffers (the dirty buffer with its mirror, the row tags, the list of
    dirty words, the frame scratch words, and their touched list) at least doubles when it grows, and the old one
    leaks, so per thread that ever ran a model the leaked buffers hold, until the process ends, at most twice the
    largest size of each.

  Why: the fixed 32-word masks lost writes past cell 2047 and slot 255, and a check sized by the model, not by
  its reads and changes, makes a large model slow where nothing happens.
- `DP1-direct-memos` (phase-1 implementation, human 2026-11-09: the spike-5 code is phase 1's mechanism): a memo is
  direct (a plain call, no frame, never green) until its table goes all red (a restore or a reinitialization) if
  its recorded evaluation read the time, the access (an accessor of `HookRequest` other than `offset()`), or a cell
  without a place, if it wrote a cell, or if it was red in 4 refresh epochs in a row (the red streak). Every field
  of a model holds placed cells and `#[derive(Cells)]` refuses an enum, so a cell without a place is one inside the
  value of another cell (in a `State<Vec<State<T>>>`, or in a variant of a `State<Enum>`) or one outside every
  model. This departs from the
  first [cost promise](promises.md#cost-promises) for a memo that turned direct and is quiet later; results don't
  depend on it, as the L5 equivalence tests show. Exits, per cause: a time read with phase 2's expiry; an access
  read with phase 4's attribute keys; a read of a cell without a place with phase 3's `#[model]`, which reaches
  every cell; a write and the red streak with a way back to recording in phase 2. Why: phase 1 can't answer such a
  result from its read set (the time, the access, a cell outside it, its own writes), and a memo red at each use
  pays its recording and saves nothing. Phase 2's state: a read of a timeline's value (`Now::value`) gives the memo
  an expiry and no longer makes it direct (`DP2-time-in-actions`), and the causes "wrote a cell" and "red streak"
  have their way back, with a memo's cost as a further cause that has one too (`DP2-memo-credit`). The causes left
  that keep a memo direct until its table goes all red are the access (exit: phase 4), a cell without a place
  (exit: phase 3), and GPDMA's `Now::instant()`, an untracked read of the instant (exit: phase 5,
  `DP2-gpdma-instant`).
  Amended 2026-11-20 (human Q34 (a), spike SP4-PRIV2): phase 4's attribute key is the access's whole attributes, as
  `attrs()` returns them; a memo whose read asked them holds one result under that key, and an access with other
  attributes computes it again. No accessor per attribute. Why: the public API stays as it is, the key stays opaque
  when phase 5 makes the attributes the memory system's, and SP4-PRIV2 measured a memo hit at +0 Ir.
- `DP1-word-cells` (phase-1 implementation, human 2026-11-09: the spike-5 code is phase 1's mechanism): a register
  word is one cell, not one cell per field ([cells](docs/reference/model/model.md#cells)): every word of a block
  has exactly one cell, and `register_block!` refuses a register with an empty field list. A field read records
  its word, and a store that changes the word writes it, so a memo of one field also goes red on a change of
  another field of its word. Results are the same and the recomputes are more. Exit: field cells with
  `#[model]` in phase 3. Why: a word cell costs one compare per store, and field cells need the generated cells of
  `#[model]`.
- `DP1-cell-structs` (phase-1 implementation, human 2026-11-10): a struct of cells with `#[derive(Cells)]` is
  interim model API beside the cells of the final API ([cells](docs/reference/model/model.md#cells): a `State<T>`
  field of `Model` or a register field). `Cells` is sealed, so only the macros and `sim-periph` implement it, and
  the derive refuses an enum and a framework field. Exit: phase 3's `#[model]` reaches every cell, and the derive
  leaves the model API. Why: phase 1's models group their cells in structs before
  `#[model]` exists, and a sealed derive that refuses what it can't visit keeps every cell of such a struct placed.
- `DP2-time-in-actions` (phase-2 plan, human 2026-11-10; answers `DR-action-expiry`, amends D3 and D7): a model never
  reads the current instant. `fx.now()` goes; an action asks a timeline for its value at its own instant with
  `fx.value(&timeline)`, which records the timeline's next change as the expiry of the action's result (a clock's
  value is its edge count); an action records an instant in a `Stamp`, a cell of `Option<Instant>` with no
  `DerefMut`, written only by `record()` and `record_after(d)`; `Latch::since` takes a `Stamp`'s value, and
  `Step::events` a `Stamp`. `Clock::root()` stays a constant, built anywhere. Why: a plain `Instant` from `fx.now()`
  can't be told apart from its use as the argument of `value_at`, so a result that used it raw would be memoized
  with a wrong expiry; through `fx.value` every read of time names its timeline, and through `Stamp` an action
  records an event without reading time.
- `DP2-anchored-timelines` (phase-2 plan review, human 2026-11-10; answers `DR-anchored-count`, amends D7): a `Clock`
  or `Counter` built by an expression is a form, not a timeline; the framework gives out `Anchored<Clock>` and
  `Anchored<Counter>` (the accessor of a `#[continuous]` method, the value of a clock input), and only those
  implement `Timeline` and `Seek` and have the queries; an anchored value derefs to its form, a named case of the
  coding guidelines' `C-DEREF` rule (human 2026-11-10: an anchored value is a typed view of its form that adds the
  framework's anchor, so every method of the form is valid on it; the phase that builds `Anchored` adds the case to
  the guideline). Why: a count from a helper clock rebuilt at each evaluation jumps after any change of its form,
  and with only anchored values as timelines, a type carries the rule.
- `DP2-edge-stamps` (phase-2 plan review, human 2026-11-10): `Stamp::record_after_edges(&clock, n)` records the
  instant of the `n`-th edge of an anchored clock after the action's instant, as the clock runs then. Why: a GPIO
  drive takes effect one port-clock cycle after the write as the clock ran at the write (GPIO-042, the human's
  gpio-clock-copy (a)); a recorded count would follow a later gate or frequency change.
- `DP2-gpdma-instant` (phase-2 plan review, human 2026-11-10; interim, like H1): until phase 5, GPDMA's kept beat
  engine reads the current instant, through a framework accessor that counts as an untracked time read, so the
  memos that use it stay direct. Exit: phase 5 replaces the beat engine. Why: phase 5 rewrites that engine whole,
  and moving its timing to timelines first would be thrown away. Amended (workspace agent 2026-11-12): besides
  GPDMA's kept engine, test-only models in the framework's and the machine's tests may read `Now::instant()` (a bus
  master or a logging test model that needs its access instant), interim until phase 5 removes `Now::instant()`.
- `DP2-step-chains` (phase-2 plan review, human 2026-11-10): `Step`'s `then_` calls chain without a limit; each call
  wraps the step before it in a new type, without allocation, and `.left()`/`.right()` join the arms of a `match`
  that build timelines of different types into one `Either<A, B>`. Why: no capacity, so no panic and no named
  exception, and the type system carries every chain.
- `DP2-continuous-latches` (phase-2 plan review 3, human 2026-11-10; amends D7 and D8): a latch whose source can
  re-anchor is the result of a `#[continuous]` method, and `Latch` implements `Continuous`; `Continuous` names what a
  continuation carries (`type Carried`, `carried(&self, at)`, `continue_from(self, &Carried, at)`): a clock or counter
  carries its anchored value, a latch the instant it was set. Why: a source knows its history only since its last
  anchor, and no fixed fact on a counter covers a compare value the model chooses (`reaches(v)`, `below(v)`), so the
  latch itself carries "already set" across each re-anchor, exactly and in O(1); `Carried` keeps the stored part
  nameable when the latch's source type isn't. Amended (human 2026-11-10): a type carries the rule; `Latch::since`
  builds a form, and only `Anchored<Latch<S>>`, from a `#[continuous]` accessor, is a `Timeline`, so every latch is a
  `#[continuous]` result.
- `DP2-instant-saturation` (phase-2 plan review, human 2026-11-10): `Instant` and `SimDuration` operators saturate
  past their range (`Instant::MAX` is an instant that never comes); `checked_add` and `checked_sub` return `None`.
  Why: a guest chooses durations, so an overflow is no bug of sim, and `Instant::MAX` already means "never".
- `DP2-spike-answers` (human 2026-11-10, after the time-core spike on `study/reactive-state-time-spike`; refines
  `DP2-anchored-timelines` and `DP2-continuous-latches`):
  - (a) A latch's source implements `LatchSource`: a `bool` timeline sets it at each rise, `wraps()` at each wrap,
    `Step::events` at the recorded instant, `either` at the events of both; latch methods return
    `Latch<impl LatchSource>`. Why: `wraps()` is a count, so `Latch<impl Timeline<Value = bool>>` couldn't type
    `time.md`'s own UIF source.
  - (b) The timeline contract allows a reported change that changes nothing: `next_change(t)` is the first instant
    the value may change, constant before it. Why: `map` reports its source's changes (`irq()` with `UIE = 0`), and
    the framework compares values before it fires or delivers, so a no-op costs one evaluation and an expiry comes
    early, never late.
  - (c) A mux selects only anchored clocks (each arm a `#[continuous]` method or a clock input). Why: a helper arm is
    rebuilt at each switch back and loses its oscillator's grid (262 500 ps instead of 250 000 ps in the spike).
  - (d) A clock form holds two pairs of a gate and a prescaler after its ratio; a longer chain in one expression folds
    its extra prescaler, which changes only the phase across that gate's restart. Why: every STM32U585 clock path
    fits (RM0456 r7 §11.4, Figure 38: a third stage sits in another model behind an anchored input), at 16 bytes
    more, with no typestate and no panic.
  - (e) A gate in front of a prescaler stops it, a gate behind it only hides its edges, and a model writes its chain
    in the hardware's order. Why: the gate's place decides the edge after a restart (115 000 ps against 110 000 ps in
    the spike).
  - (f) `Counter::width(bits)`, 32 by default: counting up, a value above `top` counts on to `2^bits - 1` and rolls
    over to 0, and the roll-over is no wrap (`wraps()` changes only where the count passes `top`). Why: a timer's
    `CNT` above `ARR` does so, without an update event (TIM-034-cnt-above-arr).
  - (g) `record_after_edges` on a stopped clock records `Instant::MAX`. Why: the edge never comes, and
    `Instant::MAX` already means "never".
- `DP2-review-4-answers` (phase-2 plan review 4, human 2026-11-10):
  - `Continuous::Carried` keeps its serde bounds, so `Anchored<Clock>`, `Anchored<Counter>`, and the latch's
    carried part have a public `Deserialize` (snapshots store them). Why: the trait stays as `time.md` states it; a
    value deserialized outside the framework is a test or tool concern, not a model's path, since models receive
    anchored values only from accessors and inputs.
  - The test helpers are `check_timeline(&timeline)`, which probes the reported instants and instants between them
    and panics with the first defect, and `check_seek(&timeline)` for `Seek` implementations. Why: a function over
    any `Timeline` can't call `seek_from` on stable Rust, and a panicking helper keeps `time.md`'s one-line example.
- `DP2-seek-latch-sources` (phase-2 part 2, human 2026-11-10; narrows `DP2-spike-answers` (a)): a `bool` latch source
  is a `Seek<Value = bool>` timeline (`reaches`, `below`, `Step`, and `Either` of them); a cell-gated source chooses
  between two such timelines instead of a `map`. Why: a timeline may report changes that change nothing, so finding
  the first rise of a plain `bool` timeline is unbounded, and a seek finds it in two steps.
- `DP2-ordered-stamps` (phase-2 part 7b, human 2026-11-11; amends `DP2-time-in-actions` and the latch bound of D8): a
  stamp keeps its event's place in the order of its instant (R1, V3: bus accesses, then hardware actions), and
  `Latch::since(source, &cleared)` takes the clear's stamp: in the clear's instant, a hardware set (a wrap, a reach, a
  hardware action) comes after every bus access and leaves the flag set, while a set recorded by an earlier action of
  that instant (an update generation written before the clearing write) is cleared. Why: R1 orders the actions of an
  instant and each sees the earlier ones' writes; an inclusive bound over bare instants made an earlier set win over a
  later clear.
- `DP2-clock-freq` (phase-2 part 7d, human 2026-11-11): `Anchored<Clock>::freq()` gives the current rate as an exact
  `Freq`, none while stopped. Why: a model may need a rate rather than a count (the bit time of a baud rate), and only
  the legacy view had it.
- `DP2-memo-credit` (phase-2 speed work, workspace agent 2026-11-11; amends the mechanism of `DP1-direct-memos`, not
  its results): the write streak and the red streak get a way back, and a read hook's memo turns direct by its cost.
  A memo direct for a write or a red streak records again at its 2^k-th use (k at most 16). A writing evaluation
  leaves the memo red, and only 4 writing evaluations in a row turn it direct. Every memo holds a credit, at most 9,
  9 at the start and after all memos go red; a recording that writes no cell costs 3, and a recording that finds less
  than 3 turns the memo direct. A read hook's memo earns 1 per use it answered green since its last recording; any
  other memo earns the full credit back for a refresh epoch it was green in, so it keeps the 4-epoch red streak. The
  way back records with credit 5. Exit: field cells (`DP1-word-cells`) in phase 3 remove most recordings that a
  change of another field of the word causes. Why: under word cells a read hook polled once per change of its word
  pays a recording per answer and saves nothing, and phase 1's rule kept it direct for good. Done in phase 4 with
  `DP3-memo-credit-exit`: the read hooks on the speed rows read only the fields they answer from, the credit is gone
  with no change in the memo recordings of any row and no row slower, a memo other than a read method's counts its
  own red refresh epochs (4 in a row turn it direct, any other starts the count again), a read method's memo has
  no red streak, and the way back records with no credit.
- `DP2-checkpoint-speed` (phase-2 checkpoint, human 2026-11-11; amends `DP1-checkpoint-speed` for phase 2): phase 2's
  checkpoint passes with six rows above phase 1's values, each with the phase that must win it back; phase 2's
  recorded values become the next interim reference, and main's baseline still holds at the merge after phase 6. The
  rows (M Ir per iteration, phase 2 against phase 1): `s3_timer` 3.44 against 2.62, `p3_isr_status` 4.16 against 3.20,
  `s3_multitimer` 5.68 against 4.34 (phase 3: the single pass per instant and field cells); `p4_gpio_bitbang` 31.63
  against 28.17 (phase 3: field cells, the drive cells of GPIO); `s3_timdma` 3.47 against 2.99 (phase 5: the transfer
  engine); `s4_startup` 14.66 against 13.47 (phase 1b: an image sized per register block, then phase 3). Why: seven
  speed rounds cut phase 2's per-operation cost about in half; the rest is the cost of the time and tracking
  mechanisms per core operation, and the 1b re-spike on the phase-2 tree showed that phase 1b recovers only P1.
- `DP2-served-set` (phase-2 checkpoint, human 2026-11-12): while a clock or counter memo is green, its accessor hands
  out the stored value and the reader records the words that value depends on; the recorder keeps the served set in
  its existing thread-local, listed in the coding guidelines. Why: it changes no result and saves rebuilding an
  unchanged form (the timer rows about 10 %).
- `DP2-catch-up-now` (phase-2 checkpoint, workspace agent 2026-11-12): `CatchUpRequest::now()` gives a `#[catch_up]`
  writer the handler's `Now`, an interim form that goes with catch-up in phase 5. A `#[catch_up]` method takes its
  request by value, `fn(&mut self, req: CatchUpRequest[, bus])`, interim with catch-up until phase 5. Why: a catch-up
  must not read the instant by another name, and the end state's public API is unaffected.
- `DP2-peek-interim` (phase-2 checkpoint, human 2026-11-12): a debugger peek of a register whose read clears a bit
  (SysTick `CSR`) returns no value until phase 4's access attributes. Why: a read view that shows the value without
  its read effect needs the access attributes.
- `DP2-latch-at-reanchor` (phase-2 checkpoint, human 2026-11-12; follows `DP2-ordered-stamps`): at a re-anchor
  instant `at`, whether a hardware event happened comes from the counter's old motion up to `at` (the anchor keeps
  that step), and whether it sets a latch comes from the source built from the cells after `at`'s accesses; a
  recomputed latch keeps every set before the hardware's place at `at`. Why: a write at a wrap's instant (UDIS, UDE)
  decides that wrap's update event, as the human's ordering requires, and a re-anchor still loses no event. Extended
  (workspace agent 2026-11-12) to stamps: a stamp keeps the event it held at the instant of a record for a latch
  over its events, so a trigger at a stamp's event that records the next one loses no set; the stamp's timeline is
  its last record alone.
- `DP2-harness-order` (phase-2 checkpoint, human 2026-11-12): the peripheral harness gets no call that puts a test's
  access before an instant's hardware changes; a harness test writes one kernel cycle before the event, and the order
  inside one instant (accesses first, `DP2-ordered-stamps`) is the machine's, tested by a machine-level test. Why:
  `advance_to(t)` runs every entry due at `t`, and changing that breaks 259 tests.
- `DP1b-page-size` (phase-1b plan, human 2026-11-11; answers OD-1b-1, amends the page-size decision of the phase-1
  plan): the engine page size is one constant of `sim-engine`, not an engine configuration parameter; no type and no
  `EngineConfig` method. Phase 1b measures 1 KiB against 4 KiB pages and sets the constant to the faster; it measures
  both again with images in place and changes the constant if the other wins. "Every engine configuration changes no
  result" stays, and the L5 suite runs once at the other page size at each measure
  ([promises](promises.md#equivalences)). Why: no user needs to choose the page size, and a constant keeps every page
  computation a shift by a literal.
- `DP1b-storage-promise` (phase-1b plan, human 2026-11-11; answers OD-1b-2; amended by the human 2026-11-12): no
  inline second level and no RAM-like page for run-time addresses: every run-time-address access to an image page
  fails the inline page test and takes the slow path, where the handler serves a direct word, a view, or a formula
  without a model call ([promises](promises.md#cost-promises)). Why: an inline second level adds cold-path code to
  every run-time-address access, and translation is most of S1's cost; a RAM-like page applies to no U585 page and
  needs preconditions on every path element and size policy.
- `DP1b-counter-formula` (phase-1b plan, human 2026-11-11; amended by the human 2026-11-12): phase 1b serves a counter
  register as a formula of `now` without a model call: while the formula memo of a read hook that returns an anchored
  counter is green, the image holds what generated code needs to compute the register's value inline (TIM `CNT`).
  SysTick `CVR` and `DWT_CYCCNT` get no formula in phase 1b: the core's window gets no kinds
  (`DP1b-no-core-kinds`); their formulas come with phase 4's access attributes. Why: the cost promise "a counter as a
  formula of `now`" and P2, whose time-base reads of TIM2 `CNT` are such registers.
- `DP1b-no-core-kinds` (phase-1b plan, human 2026-11-12): the core's window gets no kinds in phase 1b: no load kinds,
  views, or formulas; every access to it keeps its call path. SysTick `CVR` and `DWT_CYCCNT` formulas wait for phase
  4's access attributes (a limit, in `register-dsl.md` "Limits"). Why: the core's hooks and accesses depend on the
  access's attributes and on state the core changes inside a run, which phase 4 makes visible to the route.
- `DP1b-mapped-hidden` (phase-1b plan, human 2026-11-11; interim until phase 3): `MappedMemory` gets
  `#[doc(hidden)]` fields for the image layout and the counter formula, and a `#[doc(hidden)]` constructor that the
  macros and the generic stub use. Why: `MappedMemory` is public with public fields, and hidden items keep the public
  API unchanged until `#[model]` generates the tables.
- `DP1b-shared-pages` (phase-1b plan, human 2026-11-12; amends the rule "a page shared by several blocks takes the
  call path"): at 4 KiB pages a page several blocks share (TIM2, TIM3, and TIM4 at `0x4000_0000`) maps to an image
  chain: the entry names the first image, and the others follow it, looked up only when the first does not map the
  word. Phase 1b measures 4 KiB pages with chains against 1 KiB pages, where no page is shared, and keeps the faster
  as the constant. Why: the formula needs TIM2's page to be an image page; spike 1 measured 1 KiB at `s3_dma`
  +28.9 %, and the counter spike measured the chains alone at P2 +1.8 %.
- `DP1b-model-call-wording` (phase-1b plan, human 2026-11-12): "without a call" becomes "without a model call" where
  the design promises reads served from the register image: inline at a constant address, by the access path's
  handler at a run-time address. Why: at a run-time address the handler is a call, but no model runs.
- `DP1b-s4-reading` (phase-1b plan, workspace agent 2026-11-12; reads the `s4_startup` line of
  `DP2-checkpoint-speed`): phase 1b removes the image-size cost it adds, so `s4_startup` is held at phase 2's
  14.66 M Ir; the win-back below phase 2 toward phase 1's 13.47 M comes with phase 3. Why: the line names "an image
  sized per register block, then phase 3".
- `DP1b-view-credit` (phase-1b plan, workspace agent 2026-11-11; amends the mechanism of `DP2-memo-credit`, not its
  results): creating a view of a read hook's memo credits the cost of one recording, 3 answers, because a view's reads
  never reach the memo, so a viewed memo does not turn direct by its cost. Why: without it a memo served by its view
  looks unused and turns direct. Done in phase 4 with `DP3-memo-credit-exit`: a read method's memo has no red streak,
  so a view credits nothing.
- `DP1b-reinit-allocates` (phase-1b plan, human 2026-11-12): a reinitialization decodes a fresh copy of the model's
  build-time state and moves the decoded register words into the block's registered image; it may allocate, so the
  coding guidelines' list of allocation-free hot paths leaves it out. A restore decodes into a separate copy and
  takes it only when the decode succeeds. Why: decoding in place needs a hidden serde API behind a feature, and a
  reinitialization is rare against the paths that stay allocation-free.
- `DP3-irq-polled` (phase-3 spike, human 2026-11-13; answers the direction of `C-nvic-k`): the interrupt lines reach
  the NVIC as `Polled` inputs, a pure derivation in the same instant: the NVIC reads a line's level when it decides
  which exception to take, and a line needs no reaction on the core. A reconciler checks against PM0264 and the
  Cortex-M33 TRM that no interrupt timing software can see changes. Why: with sampled lines the single pass costs
  about 20 % on the interrupt rows (two reactions per interrupt), and batching instants recovers none of it.
- `DP3-field-cells` (phase-3 spike, human 2026-11-13): phase 3 builds a tracking cell per register field, as the
  exits of `DP1-word-cells` and `DP2-memo-credit` state, although the spike measured no change in kind flips, cache
  flips, or memo recordings on the speed rows. Why: precision for models whose hooks read single fields.
- `DP3-mux-scope` (phase-3 plan, human 2026-11-13): phase 3 builds the mechanism a mux needs (polled inputs, a value
  output over selection cells, the derivation-cycle check) and tests it with test mux models; the GPIO alternate
  function, EXTI, COMP, and OPAMP muxes and the I2C path through the GPIO mux are backlog work. Why: none of these
  models exists, and building them is peripheral work with its own extraction.
- `DP3-speed-merge` (phase-3 plan, human 2026-11-13; amends `DP2-checkpoint-speed`): phase 3 holds phase 1b's
  recorded values within the gate's tolerance; before the merge every speed row is within 2 % of main's baseline, or
  has an exit the human agrees to row by row, and phases 4 to 6 plan the win-back. Why: the spike shows that the
  single pass and field cells recover none of the rows `DP2-checkpoint-speed` assigned to phase 3.
- `DP3-docs-and-names` (phase-3 plan, human 2026-11-13): the plan's wording for the agreed pages is accepted as
  proposed: the NVIC example of `ports.md` with polled lines and EXTI as the reaction example; the trigger rule in
  `model.md` ("a trigger on a timeline that an earlier action of the instant changes at that instant runs once,
  after that action"); `regs` optional in `#[model]`, a model without registers joining a harness through `.to`; and
  the cost promise of a `when` filter as a limit for `bool` and `Level` inputs. The public names the design did not
  fix are accepted as proposed: `BuildError::DerivationCycle { slots: Vec<String> }` (the part paths of the
  cycle), `Warning::DerivationCycle { model: &'static str }`, `BuildError::PortOutOfRange { part: String, port:
  &'static str, index: usize }`, `BuildError::Overlap { first: String, second: String, at: u32 }`,
  `OutputHandle<D, V>`, `InputHandle<D, V>`, `ConnectorHandle<D, C>`, the sealed `Finite` trait,
  the snapshot format change for sampled inputs and deferred reactions, and the layer edges that make `sim-machine` a
  dev-dependency of the model crates. Why: the plan's proposals; the last review checks them in the diff.
- `DP3-cells-in-place` (phase-3 plan, human 2026-11-13; changes the exit `invariants.md` gave `cells-in-place`):
  the named exception stays, rewritten, with no planned exit: outside the model crates no code moves a cell except
  the restore's transplant, which marks every cell written; its guard tests stay, and a clippy fixture shows the ban
  refusing `mem::swap` of two cells in a `#[model]` module. Why: a model's own code reaches its cells as fields, so
  `#[model]` cannot make them private to generated code, and cargo has no per-target `clippy.toml` for the test
  models of `sim-periph` and `sim-machine`. Amended by H-E2 (a) (phase-3 sub-plan E, human 2026-11-15): the
  restore has no transplant either, so outside the model crates no code moves a cell; the restore writes each cell
  in place and marks every cell written (its site).
- `DP3-joining` (phase-3 plan, human 2026-11-13; clarifies `promises.md` "Inputs and streams"): until the `k`-th
  sampling edge after an input joins, `*self.x` reads the last delivered value; at that edge it reads the source's
  value then, and no reaction runs for that delivery, so an edge detector sees no edge from before the join.
  `promises.md` and `ports.md` "Watch guards and filters" say "is visible at the next sampling edge, without a
  reaction". Why: read literally, the two sentences of the promise contradicted each other.
- `DP3-noted-polled` (phase-3 plan review, workspace agent 2026-11-13; a crate interface under `DP3-irq-polled`): a
  polled input whose receiver acts at its own next event (the core's interrupt lines) changes through a generic,
  tracked note of the framework (the line, the instant, the level), stored at the source's commit with no reaction; a
  derived read view of the receiver (the NVIC's pending registers) reads the notes, so a read between a change and the
  receiver's next event sees the change. A device rule on the lines (PM0264's "a pulse of at least one cycle pends")
  lives in the receiver's own line logic on its own clock, not in the framework. Why: the spike's form recovers the
  single pass's cost on the interrupt rows, and a device rule in a framework store breaks the coding guidelines'
  Open/Closed rule.
- `DP3-memo-credit-exit` (phase-3 plan review, human 2026-11-13; amends the exit of `DP2-memo-credit`): field cells
  don't remove the recordings the credit guards against, because each recording left on the speed rows comes from a
  status register's read hook that reads its whole word. Phase 3 keeps the credit and its tests. Phase 4 takes the
  exit: each read hook reads only the fields it answers from, the memo recordings per row are measured against
  phase 3's, and the credit goes with its tests once no read hook pays a recording per answer; a row the removal
  makes slower goes to the human. Why: the human wants every interim mechanism to have a planned way out. Done in
  phase 4 (`DP2-memo-credit`'s note).
- `DP3-timdma-phase5` (phase-3 spike, human 2026-11-13; amends `DP3-speed-merge` for one row): phase 3's checkpoint
  passes with `s3_timdma` about 15 % above phase 1b's value; phase 5 wins it back with GPDMA's next slot as a derived
  timeline over its request lines, and the row is within 2 % of main's baseline before the merge. Why: GPDMA plans its
  next slot before the requester lowers its request, so each request costs a third instant, and only phase 5's GPDMA
  rewrite removes it.
- `DP3-noted-occurrences` (phase-3 plan review, workspace agent 2026-11-13; widens `DP3-noted-polled`): a note holds a
  level or an occurrence, so an acknowledge (a `Strobe`) reaches its requester as a note too, until phase 5 rebuilds
  the handshake (`DV3-gpdma-request-noted` in the phase-3 plan). Each line keeps a bounded buffer of notes; a change
  that would overflow it runs the receiver's line logic inside the producer's commit first, so no note is merged or
  lost. Why: a framework-sampled acknowledge costs about 40 % on `s3_timdma` and breaks TIM-061, which lowers the
  request in the acknowledge's own instant.
- `DP3-describe-state` (phase-3 plan, human 2026-11-13; adds one exception to the coding guidelines' interior
  mutability ban of `sim-periph`): the state a description shares with its port handles, where `.to` records its
  wires, lives in one build-time module of `sim-periph` (`describe`), which may use `Cell` and `RefCell`. Model code
  never reaches it, and nothing in it runs after the machine is built; the module carries the expectation with its
  reason, and the coding guidelines' determinism section names it. Why: the generated descriptions live in the model
  crates, which can't depend on `sim-machine`, where today's `Part` keeps this state.
- `DP3-field-cells-speed` (phase-3 part 3.3, human 2026-11-13; amends `DP3-speed-merge` for phase 3's checkpoint):
  field cells stay although they cost about 4 % on `p4_gpio_bitbang` and 1.2 % to 1.7 % on `p3_isr_status`, the
  `s2` rows, and the interrupt `s3` rows against word cells; three layouts were measured (per-register lanes, a dense
  layout per block, a 16-byte cell) and memo recordings are unchanged on every row. Phase 4, which rewrites the store
  path, wins the cost back (the register handle's drop on each store), and every row is within 2 % of main's
  baseline before the merge. Why: field cells give the precision `DP3-field-cells` asks for and carry the exit of
  `DP3-memo-credit-exit`.
- `DP3-part-build` (phase-3 part 3.6, human 2026-11-13; public API): the machine builds a `#[model]` part through a
  typed registration that `#[derive(Composite)]` emits for each field, so `sim-machine` monomorphizes each model's
  instance with its own host family; the slot table keeps `dyn Instance<MachineHosts>` and its one routed `dyn` call
  per access. `Component` is sealed (the framework and `#[derive(Composite)]` implement it; a `#[model]` description is a
  composite's field, not a component; the
  machine's own tests use a hidden path), `Flatten` leaves the public API, and `Machine::build` and `build_with`
  take `<C: Component>(desc: &C)`; a description alone is no machine (a test uses `Harness::of`). The board's Default
  Stub is one model with a register window per unmodeled peripheral, placed once per window, so a composite needs
  no collection field. Why: a `dyn` host family cost up to 1.7 % on the speed rows (0.7 % after one narrowing), and
  model, wiring, and test code stay as the agreed pages show them.
- `DP3-harness-join` (phase-3 part 3.8, human 2026-11-14; public API, amends `DP3-docs-and-names` for OD3-4): a test
  adds a model without registers to a harness with `.join(d)` on the builder (`Harness::default().at(PWR,
  pwr).join(supply).build()?`); `.at` takes only a placeable with a window. `model.md` "The model module" and
  `testing.md` "Several models and memory" say so in one sentence each. Why: a description wired with `.to` reaches
  the harness without its type, and building its instance needs the host family that only `sim-machine` names, so
  it can't join by itself.
- `DP3-inspect-private` (phase-3 part 3.8, human 2026-11-14; docs text): the generated `Model` is a `pub` type in a
  private module of the model's module (a description's associated type can't be private, E0446), so `usart::Model`
  doesn't compile outside it, while `<Usart as Description>::Model` names the type with only its `pub` items.
  `testing.md` "Inspecting the model" says instead that the model's private state, its cells, is readable only
  inside the model's module and its child modules. Why: what the seam must keep, no access to hidden state from
  outside, holds.
- `DP3-core-description` (phase-3 part 3.9, human 2026-11-14; public API): a core is a `#[model(core)]`
  description, with no wrapper type: `let cpu = CortexM::builder().spec(CortexMSpec::CORTEX_M33).build();`, its
  ports generated handles like every model's (`rcc.hclk().to(cpu.processor_clock())`, `usart1.irq().to(cpu.irq(
  USART1_IRQ))`), `BusMaster::of(&cpu)` as today, and a composite's field `cpu: CortexM`; `#[derive(Composite)]`
  puts a core description in slot 0 with its executor. `Core<C>` goes; `machine-description.md` shows the new form.
  Why: a wrapper adds nothing a board author writes against, once the core's spec is a parameter of its description.
- `DP3-harness-clock-recorder` (phase-3 part 3.10d, human 2026-11-14; public API and `testing.md`): an unconnected
  clock output (`pub fn sysclk(&self) -> Clock`) gets a recorder of the test core like a value output;
  `h.output(&hclk)` gives its current frequency, `h.history(&hclk)` every change with its instant, each an
  `Option<Freq>` with `None` for a stopped clock. `testing.md` "Ports of the test core" gets the row. Why: RCC's
  protected tests check when its clocks change, which a probe model reading only the current rate can't show.
- `DP3-alias-register` (phase-3 part 3.10d, human 2026-11-14; public API, `model.md`): a register whose access acts
  as the access to another register of the same model at a computed offset, such as TIM's DMAR at `DCR.DBA` x 4
  (TIM-020), is declared with `#[alias(DMAR, offset = <expr>)]` on the model; the framework forwards the access, and
  the target's own read or write method runs as for a bus access. `model.md` gets one paragraph. Why: a declarative
  form keeps the dispatch the framework's own, with no model code for the forwarding.
- `DP3-harness-accesses` (phase-3 part 3.10e, human 2026-11-14; public API and `testing.md`): `h.accesses(range)`
  returns every access by any master to `range` since the build, each with its instant, master, address, size, and
  written value (`None` for a read), built on the machine's taps; `Memory::new(bytes)` takes any multiple of 4, and an
  address no placement covers answers as an unmapped access (a bus error), so a test makes a bus error with a gap
  between placements. `testing.md` gets two rows. Why: a DMA's L3 tests check each of its accesses and its bus-error
  handling, which only the bus between the parts shows.
  Built (workspace agent, 3.10e): a harness `Memory` is a routed test memory, not engine RAM, so it serves any
  multiple of 4 bytes and records the accesses it serves; `h.accesses(range)` covers the harness memories in
  `range`. A machine tap would make every deferred writer exact, and engine RAM is placed per 4 KiB page.
- `DP3-reset-one-kind` (phase-3 part 3.10d, human 2026-11-14; amends R4, public API and `model.md` "Reset"): a
  model may declare a `#[derive(ResetKind)]` enum with a single kind, so `#[survives(kind)]` marks what that reset
  keeps; a power-on reset is the model's build. RCC declares `enum Reset { System }` for RCC_BDCR and the CSR reset
  flags (RCC-010). RCC_BDCR.BDRST stays a stub; driving PWR's `backup_reset` from it is a backlog item. Why: RCC has
  one reset of its own, and a second kind that nothing triggers would be dead code.
- `DP3-view-warnings` (phase-3 sub-plan A, human 2026-11-14; public API, `model.md` "Effects" and
  `pin-usage.md`; replaces the plan's H4 (a) and H10): a view may take `fx: &mut Effects` to warn, only to warn
  (no `fx.value`; a view that depends on time still returns a timeline). Its warnings are kept with its memoized
  result and reported again on each read the memo serves, so a memoized read warns on every access and loses no
  memo; the memo goes stale when a cell it read changes, as any memo. `model.md` "Effects": "Views take no `Effects`"
  becomes "A view may take `fx` to warn, only to warn: its warnings are kept with its memoized result and reported
  again on each read the memo serves." The "Memoization" sentence stays. GPIO-046's warning: GPIO's `IDR.ID[n]` stays
  a view, with `fx`, warning for a pin whose `resolved()` isn't clean; RCC's sub-word read warning likewise. Why: a
  warning changes nothing in the model, so it needs no action, and replaying it keeps the read's memo.
- H5 (phase-3 sub-plan A, human 2026-11-14; public API): (a) a write-protected register's fields each get a write
  method that calls one helper for the gate and writes its own cell, no `store(&req)`; (b) no `_RESET` constants: a
  model writes a reset value as a literal in `#[default(..)]` with a comment naming the field; (c) every 1-bit enum
  field gets `From<Enum> for bool` and `From<bool> for Enum`, no conversion for multi-bit enums. Why: one mechanism
  for a gated write, and a reset value next to its cell.
- H6 (phase-3 sub-plan A, human 2026-11-14; public API, `model.md` "Read and write methods"): (2) the write methods
  of one register write see the register's values from before the write, their own field's included, and the
  write's changes take effect together, at the end of the register write, through one tracked store; an error leaves
  the register and its write-once locks as before. A field or register write method may take its register's write
  request `<Desc><Reg>Write`, whose `req.written()` gives the written value of the whole register, typed, with the
  generated field getters. Why: the hardware samples the flip-flops before the edge, and all bits change at once
  (RM0456 r7 §11.8.49 `LSEBYP`). Amended in the phase-4 plan (`OD4-12`; the field requests, human 2026-11-17):
  (2) holds for the field write methods; a register write method (`#[write(REG)]`) sees its own stores. A write
  method takes its write request and no value: a field's `FieldWrite<R, V>`, whose `req.written()` is the field's
  value and `req.register()` the whole written register, or a register's `<Desc><Reg>Write`.
- H7 (phase-3 sub-plan A, human 2026-11-14; public API of the core seam): `on_event` moves from `CoreModel` to
  `sim_periph::Cpu`, and it and `helper` take `fx: &mut Effects`; `helper` takes `HelperCall { id, args }`. Why: the
  core reports warnings and reads timelines like every model, within the argument limit.
- H8 (phase-3 sub-plan A, human 2026-11-14; public API): (1) `[[fold]]` takes `index = "<Type>"`; (2) the port
  handles are `Clone`; (3) a harness test drives a pin with `h.drive(&pin, ..)` and reads it with
  `h.output(&pin) -> Resolved`, exact change instants through a pin tap; (5) a `#[model]` pin joins a net or a host
  pin with `.to` (`pin.to(&net)`, `pin.to(&host)`); (6) a `#[model]` pin's path is `<part path>.<field>[n]`
  (`soc.gpioa.pin[3]`), one path per pin. Why: one wiring call, and one path scheme for parts and pins.
- H11 (phase-3 sub-plan A, human 2026-11-14; public API, `ports.md`): no exception for polled inputs: a clock input
  that must react is a `Sampled<Clock>`, root-sampled with `k = 1`, which reacts only to a change of the clock's
  form (rate, stop, start, new anchor), never per cycle; bit timing reads the sampled anchored clock
  (`fx.value(&*self.kernel_clock)`). `Sampled<T>` takes a sealed `Sampleable` (a value type, `Clock`, or `Stream<T>`).
  Why: one rule for reactions, and a clock reaction at the clock's changes only.
- H12 (phase-3 sub-plan A, human 2026-11-14): dropped; the CLI's reads go through the debugger's probe access
  (`Board::with_probe`, `sim_types::DebugAccess`), as GDB does, with no public `Machine::peek` or
  `Machine::evaluate`. Why: no second inspection path.
- H14 (phase-3 sub-plan A, human 2026-11-14): (2) a pin's `Resolved` is in the snapshot; (1) an acknowledge at an
  instant takes effect before every action of its receiver at that instant (TIM-061, a reconciler's reading), so no
  order field. Why: the hardware defines the order of an acknowledge and an update.
- H15 (phase-3 sub-plan A, human 2026-11-14): `Drive`, `DigitalLevel`, and `Resolved` move unchanged into
  `sim-periph`, re-exported by `sim-iface`, so no path changes. Why: the pin pair of `sim-periph` resolves them.
- `&Change` (phase-3 sub-plan A, human 2026-11-14; public API): every `#[on]` reaction and every guard takes
  `change: &Change<T>`, one form. Why: `Change<Anchored<Clock>>` is 352 bytes.
- H-B2 (phase-3 sub-plan B, human 2026-11-14; `pin-usage.md`): GPIO's `IDR` read returns `Level`, a field value
  (`High` = 1); the read view takes `fx` to warn for a pin whose resolved level isn't clean and reads `Low` in analog
  mode. Why: the page keeps its `Level` form.
- H-B3 (phase-3 sub-plan B, human 2026-11-14; agreed pages): GPDMA's request lines are `PortNumber<0, 125>`, its
  description has no `channels` parameter (`Gpdma::default()`), `model.md`'s optional-parameter example is
  `Usart::usart().erratum_2_21_2(Feature::Absent).build()`, and `ports.md`'s parameter example is GPIO's `pins`. Why:
  the examples follow the accepted GPDMA spec.
- H-B4 (phase-3 sub-plan B, human 2026-11-14): USART has two erratum parameters, `erratum_2_21_2` and
  `erratum_2_21_7`, each a `Feature` with default `Present`. Why: one parameter per erratum.
- H-B5 (phase-3 sub-plan B, human 2026-11-14; public API): the USART receives `sim_iface::UartRx { Symbol,
  Truncated }` through one `Sampled<Stream<UartRx>>` and one reaction. Why: one stream keeps the order of a
  character and an abort.
- H-B6 (phase-3 sub-plan B, human 2026-11-14): stub inputs are dropped (RCC's five, USART's `cts`); stub outputs that
  drive their stated constant stay; `uart-intro.md` drops its flow-control sentence until USART-092 to USART-094 are
  promoted. Why: an input no behavior reads is dead code.
- LANES (phase-3 sub-plan B, human 2026-11-14; `model.md` "Effects"): a warning a field view raises is kept with its
  field's bits and reported again only on a read whose lanes cover them. Why: a byte read of GPIO's `IDR` warns only
  for the pins it reads.
- H-C1 (phase-3 sub-plan C, human 2026-11-14; public API of the core seam): `Cpu::breakpoints(&self) -> impl
  Iterator<Item = u32>` gives the current instant's addresses from the FPB comparators, with no generation and no
  cache; the executor reads them again after each `on_event` and after a restore. Why: one source of truth.
- H-C2 and H-C4 (phase-3 sub-plan C, human 2026-11-14; public API): a composite per core variant,
  `CortexM33 { cpu, vdd, reset }` in `sim-board`, built with `CortexM33::builder().irq_lines(..).priority_bits(..)
  .boot(..).build()`, with no clock arguments: the board wires the clocks like any part's, and the composite wires
  only its supply, reset request, and reset inside; the part paths are `core.cpu`, `core.vdd`, and `core.reset`. The
  const checks `IrqLines` 1 to 480, `PriorityBits` 3 to 8, and a 128-aligned `VectorTable` replace the presets'
  checks. Why: no `core_of` tuple, and the core's clocks are wiring.
- H-C3 (phase-3 sub-plan C, human 2026-11-14): `Cpu::run_started` and `run_ended` take `fx`; the core keeps the
  run's start in a cell, set through `fx`'s instant and cleared at the run's end. Why: no hidden time read. Note
  (phase 4, part 4.6c): the start hook is gone; the core keeps where its instructions resume, which its `on_event`
  sets from `fx.instant()`. Amended 2026-11-18 (human Q20 (a)): `Cpu::run_ended` takes a `RunEnd` (`Stopped`, or
  `Retry` after a translate error, where the core resumes at the run's end), so a retried run counts as before.
- `DP3-gpio-trace`, `DP3-gpio-paths`, and `DP3-gpio-arg` (phase-3 sub-plan D, human 2026-11-14): `--gpio=<paths>`
  names pin arrays (`--gpio=gpioh.pin`); the CLI taps `<path>[0]`, `<path>[1]`, and so on through
  `Machine::add_pin_tap(path, PinRecorder)`, a lone pin included, and prints one line per level change in time order,
  `SIM-GPIO pin=gpioh.pin[7] level=high at=4.217000ms`; a path with no pin `[0]` is a one-line error. Why: a logic
  analyzer on the pads, with the existing path mechanism and no cost when untraced.
- `DP3-stub-rows` (phase-3 sub-plan D, human 2026-11-14): the generated supported-hardware page shows `Stub` for
  every model of `u585_stubs`.
- `DP3-lone-pin` (phase-3 sub-plan D, human 2026-11-14): a pin in no net resolves its own drive (its pull or its
  output) like a one-party net, so the `IDR` of an unconnected pin reads its pull. Why: the pad always sees its own
  pull on the chip.
- `DP3-action-warnings` (phase-3, human 2026-11-15; `model.md` "Effects"): "A view or a read action may take `fx`
  to warn: its warnings are kept with its memoized result and reported again on each read the memo serves, so a
  memoized read warns on every access and loses no warning."
- `DP3-lazy-lone-pin` (phase-3, human 2026-11-15): a lone pin with a polled input half and no tap is lazy: it
  resolves at a read of its level, a tap added, the start, and a model reset, not at a snapshot or restore; a
  floating lone pin reads the level of its last resolution; sampled or tapped lone pins stay eager. Why:
  unobserved pins cost nothing, and a floating input reads undefined on the chip.
- `DP3-speed-local` (phase-3, human 2026-11-15): "Fix locally, rest later": phase 3 builds three local fixes (GPIO's
  `ODR` word write, USART's `CR1` derived state for changed fields only, a refresh of only the outputs whose read
  cells changed); each speed row still over afterwards gets a deviation entry with its number and win-back phase
  (`s2` rows phase 4, `s3_timdma` phase 5, the interrupt rows a named core part).
- H-E1 (phase-3 sub-plan E, human 2026-11-15): the drafted `docs/` wording of decided substance is checked by the
  fresh reviewers against the decisions; the human sees it in the last review.
- `DP3-sampled-loop-reset` (phase-3 sub-plan E, human 2026-11-15, H-E4 (b)): the join reads the source with the
  joining input at its default: the source is evaluated with the input at `T::default()`, and the joined input holds
  that value, as M6 "Joining" says; the join's first sampling takes the source's value with no reaction, and the
  loop runs from there; the build doesn't refuse it. Why: on the chip a loop through a synchronizer is a ring
  through a flip-flop with a reset value.
- `DA3-start` (phase-3 sub-plan E, workspace agent, from the spike SP-JOIN): before the sampling clock's first start,
  a source change is taken by the join's sampling with no reaction (M5), also for an input rejoined at the build for
  a clock that moved; after a clock that ran stops, a change while it's stopped reacts at the restart (M6). With
  SP-JOIN's other decisions: value wires, pin wires, and lone pins join in one ordered pass by read set; the clock
  phase rejoins only what reads a moved clock, cut by ancestry; a run-time pin-drive ring is cut whole at the first
  cuttable node in (slot, port) order, with the cycle warning, and put back when it opens.
- `stream-cell-order` (phase-3, named exception of `crates/sim-periph/README.md`): a model's n-th stream cell of the
  visit is its port table's n-th stream port. Exit: a port table entry that names its stream's cell, with phase 4's
  rewrite of the block generator. Done in phase 4: each stream port's entry names its cell (`StreamDef::place`), and
  the exception is gone.
- Notes (phase-3 sub-plan E): `DP1b-reinit-allocates`' reset half no longer holds: a reset is the generated
  `self.reset(kind)`, which allocates nothing, and joins the allocation-free hot paths; its restore half stands.
  `DA3-peek-walk` (workspace agent, a crate interface): `Instance::peek` hands a peek the lazy pins' walked levels,
  and a pin's read returns them during the peek, with no cell write. `DA3-absent-per-instance` (workspace agent): a
  register's `absent` mark from `requires(..)` is judged per instance, not per macro, so USART's `ISR` and GPIO's
  pins 8 to 15 get their views. `DA3-no-gpio-word-view` (workspace agent): GPIO doesn't use `DV3-gpdma-word-view`;
  `p4_gpio_bitbang`'s remainder waits for phase 4's store path under its `DP3-speed-local` entry.

## Agreed to published text, phase 3 (2026-11-16)
Phase 3 publishes `model.md`, `ports.md`, `time.md`, and `testing.md` to `docs/reference/model/`, `pin-usage.md`
into `docs/reference/interfaces/pin.md`, and `uart-intro.md` into `docs/reference/interfaces/uart.md`. The human
accepted the rewordings below (src-26.3, src-27.11); the agreed sources under `docs/` here carry the published text.
This list is for the last review. Withheld later-phase text (memory access, transfers, access rules, `Result` and
`Reply` answers) isn't listed: it stays in the agreed sources.
- Headings: "Memoization" is "What the framework memoizes", "Muxes" is "Multiplexers", "Instants and durations" is
  "Instants and time spans", "An L3 requirement test" is "A requirement test", "Waveforms and patterns" is "Drives
  over time", and "Alternate functions: I2C through GPIO" is "Alternate functions, I2C through GPIO"; the links
  follow.
- Sentences reworded for Vale, each with its meaning kept: about 40 across the six sources, mostly passive voice
  made active (the framework, the macro, or the builder as the actor), "It is" as "It's", "fieldless enum" as "enum
  of unit variants", "derefs to" as "has a `Deref` to", "autoreload" as "auto-reload", "unwatched" as "not
  watched", "preloads" as "preload values", and "that is" or a colon list replaced by "such as". The full list is
  the diff of this commit's agreed sources against their state before it.
- H-B3's two sentences stay word for word (`model.md` "An optional parameter is set through the builder, ..." and
  `ports.md` "... (GPIO `pins`: port I has 8) ..."); in the published pages an inline Vale comment switches off
  `Google.Passive` and `Google.FirstPerson` around only the flagged words. The same way, `time.md` "is
  `Clock::counting`: TIM's external clock mode 2 ..." stays word for word, with `Google.Colons` switched off around
  ": TIM's", a name after the colon.
- `model.md`: a read method takes the owned request, a write method the write request with `req.written()`
  (`req.written().dir()`), in one item instead of two; the USART example sets both errata (`erratum_2_21_7` per
  H-B4).
- `ports.md`: the NVIC example's `#[sampled(clock = *self.hclk, edges = 1)]` on a polled input goes (a polled input
  takes no sampling); TIM's `event` has a body; the lone-pin paragraph says "at four points" and "A floating lone
  pin, one that a party drove and then released with no pull, reads the level of its last resolution."
- `ports.md` "The DMA handshake": the published USART requester has `#[sampled(clock = self.kernel_clock())]`
  without `edges = 2`, under the deviation `DV3-ack-noted` (phase 5 brings `edges`); the agreed source keeps
  `edges = 2`.
- `time.md`: the PLL terms convert to `u64` and `u32`; TIM2's counter maps `CR1.DIR` to a `Direction`; the
  `#[continuous]` signature template is a text block; the calendar's `value_at` and `next_change` call helpers.
- `testing.md`: "A model without registers has no window: the test adds it with `.join(d)`" moves before the
  example, and the `.join(d)` row shows `Harness::default().at(PWR, pwr).join(supply).build()?`. The
  `.per_beat()` row, built in phase 3, is published without its link to "Equivalence tests", which phase 5
  publishes with the link.
- `pin-usage.md`: GPIOB's `af_level` returns the `Level` a polled pin reads, not a timeline; a pin tap's path is
  "the part's path, the field, and the index", and a lone pin without a tap costs nothing for it.
- `uart.md`, outside `uart-intro.md`: the list item 5 is "`Ready` defaults to not ready." without "the value of an
  unconnected `cts` input" (H-B6: `rts` and `cts` aren't ports of the phase-3 USART); "`Ready` is a state port kind
  that's delivered on change" goes; a stream net's reply is `NoReply`, "an empty enum that serializes, because a
  stream's items are snapshot state" (`DV3-no-reply`).
- Closed (src-27.3): the published examples import the agreed `sim_periph::{Effects, State}`; the model's
  `Effects` is at the crate root, and the host's is `HandlerEffects`, a crate interface.
- Closed: the published reset example declares `enum Reset` as agreed, since `#[model]` takes a reset-kind enum of
  any visibility (src-27.4).
- `testing.md` (human, checkpoint re-review): the published `accesses(range)` row says "every access by any master
  to the harness memories in `range`", because `Harness::accesses` records the accesses to the harness memories
  only; the agreed source keeps "every access by any master to `range`".
- `model.md` "Register accessors" (human, checkpoint re-review): the first sentence states the rule the macro
  builds, in the published page and in the agreed source: a register has an accessor when each of its fields is a
  cell or has a read method that takes only `&self` (no `fx`, no request, and no index), at least one field has
  such a read method, and the register isn't an array.
- `model.md` "Read and write methods" (human, checkpoint re-review): in the published page and in the agreed source,
  the first paragraph ends with the rule the macro builds: "A register or a field has at most one read method, and a
  target at most one write method; a second doesn't compile."
- `time.md` "Triggers on timelines" (checkpoint re-review, a precision fix matching the agreed `ports.md` sentence):
  in the published page and in the agreed source, "on a `Seek` timeline of a `bool` or `Level` the framework
  schedules only the changes that pass", since only a value type with a finite domain schedules just those.
