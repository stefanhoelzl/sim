# Peripheral model

## Ownership
- Peripherals live in machine-owned slots.
- No references between models.
- Ports are handles (resolved through the machine), not pointers.

## State
- A model is a plain struct (builder-and-ports.md, "Models are plain structs"): a field holds storage (state,
  `Input` values (clock inputs are `Input<Clock>`, holding a `ClockIn` time base), `Trigger`s, `Output` buffers, the optional `sys: Sys<Self>`), a method holds code
  (`#[on(..)]`, `#[output]`, `#[clock]`, register methods); the struct is the snapshot (serde). `Output` buffers are
  empty at snapshot points and serialize as unit; `Input` values, clock inputs and a timer's armed expiry (time
  or cycle) are state. On restore the framework evaluates the `#[output]`
  methods once and treats the results as delivered.
- Snapshot-safety enforced by trait bounds (v1):
  `Serialize + DeserializeOwned + Send`; no host handles in models.
- Usable without the framework: unit tests construct a model, stimulate inputs through its port handles
  through `PeripheralHarness::drive` / `drive_clock` with its bound handles (`h.ports().rx`; `M::PORTS` removed
  2026-10-19, builder-and-ports.md "Model API seams"), call a
  handler or hook method and inspect its fields and output methods (`m.tx.emitted()`, `m.irq()`). Inputs come
  from wiring only: setting an `Input` value or retracting emitted `Output` occurrences is framework-only
  (`pub(crate)` in `sim-periph`, reached by the harness through `InstanceOf<M>` and by the machine through `dyn Instance<H>`; generated code
  only hands descriptions to the framework through the hidden module `sim_periph::__private`).

## Effects and handler parameters (no context object)
- Handlers change the model's fields; the framework collects the effects after every handler that can change
  state (not after a pure read, "Register DSL" below):
  - state outputs: computed by `#[output]` methods from the state, evaluated by the framework (no explicit set);
  - event outputs: `self.tx.emit(v)` on an `Output` field (every occurrence delivered, in order);
  - time: a `Trigger` field armed with `arm(filter)` (`self.kernel_clock.after(n)`, `self.sys.time.after(d)`; filters
    start at the input; rescaled by the framework when a clock changes, frozen while it is off), `cancel()`/
    `is_armed()`; a match runs the `#[on(self.trigger)]` reaction (human 2026-10-28, time-functions.md rev 3; built
    in A-lazy-timers L1b; scheduling instead of polling);
  - own clocks (human 2026-10-29 l1b-own-clock-field, l1b-own-clock-home (a); built in L1b cut 2, `ClockTimer`
    removed): `#[clock] fn x(&self) -> Option<Freq>` is a clock line computed from the state (private, not a
    port); `#[output] #[clock]` (in this order, read as `output(clock(fn))`; the other order is a compile error)
    also publishes it as a port. A plain `#[output] -> Option<Freq>` is no clock (a compile error: no port kind).
    `#[handlers]` turns the body into the framework's evaluation and generates `x(&self) -> Own<Clock>` under the
    method's name and visibility: the line's time base as committed at the last quiet point (`.freq()`,
    `.ticks_at(t)`; a `Clock` through `Deref`) with the filters of its line, `self.t.arm(self.hclk().after(n))`.
    The time bases live in the model's `sys: Sys<Self>` field (required with own clocks, a compile error
    otherwise; snapshots carry them, a reinitialization keeps them). Every own clock is evaluated at each quiet point
    after a handler of the model and its changed time base committed, consumed or not; only a consumed `#[output]`
    clock is handed over (human 2026-10-29 l1b-lazy-equals-eager E1: frequencies eager, lines lazy), so the
    accessor and a trigger on the clock count on the grid of the handler that changed it; a clock method that reads another own
    clock's accessor sees its new value only if that clock comes earlier in method order (RCC: the clock methods
    compute from the state instead);
  - trace warnings and reinitialization through the optional framework field `sys: Sys<Self>` (human
    2026-10-26/27, A-model-reinit; replaces `Output<Warning>`): `self.sys.warn(w)`, `self.sys.reinit()`,
    `self.sys.reinit_keeping(|new, old| ..)` (builder-and-ports.md "Power and reset");
  - no block-exit request: `ExitRequest` and `Output<ExitRequest>` are removed (human 2026-10-26/27,
    A-core-boundary); an IRQ line change ends the block as a consumed output, a core write as a non-pure core
    handler (core-machine.md §4 step 3).
- What cannot be a field comes with the handler's request (decided 2026-10-21, human; A-handler-requests), one
  type per handler kind, each carrying its context: register methods get the bus `Request` (time `req.at`,
  address, size, store data, attributes; register-dsl.md "Register access model"), `#[on(self.trigger)]` reactions an
  `InputRequest<V>` (match time `at`, which trigger `n` of an array), `#[on(self.input)]` reactions the same
  (delivery time `at`, which port `n` of an array, `req.value()`: the new value of a state or clock input, the event
  value). Reactions may take `bus: &mut dyn Bus` (bus-master access) as their second
  parameter. Register methods have no bus port: only timer handlers and input reactions master the bus (no
  nested accesses, machine-description.md §4; decided 2026-10-21, human 1a): as in hardware, a register access
  starts bus traffic at the earliest from the next event, e.g. a timer it arms (at the access time or later). An
  input field a register method replaced (`*self = Self::new(..)`) is restored at once, its reaction deferred to
  an event of the instance at the access time (decided 2026-10-21, human (a)).
- The machine's entry points into a model go through its instance (A-mmio-fuse steps 2a/2b, mmio-fuse.md §2.3):
  the typed `InstanceOf<M>` is crate-private (the test harness holds one); the machine's slot holds it as `Box<dyn
  Instance<H>>` for its host family `H` (`sim_periph::instance::<M, H>`), one dynamic call per operation, every
  host call inside it static. A handler gets `Env<'a, R>` (its time and the owner's host `R`): a `RegisterHost` for a
  register access (clock lines, order counter, deferral grants, `admit`, `touch`, `after`; no bus), a `BusHost` (adds
  `bus()`) for timers, input reactions, catch-ups and the core's calls; every handler entry books itself (`touch`
  before, `after` with its `Effects` after one that can have changed the model). `Instance<H>` carries `read`/`write`
  and the routed `routed_read`/`routed_write` (machine-description.md §4); `peek` and `restore` are crate-private on
  `InstanceOf<M>`. The instance keeps the rules: power-on is the model's constructor (`Instance::start` runs its first instant), there is no
  framework reset (a model resets itself in the reaction to its `Input<Reset>`, builder-and-ports.md "Power and
  reset"); `read` / `write` / `peek` through the model's register table (A-mmio-fuse step 1b, mmio-fuse.md §2.1):
  a model's registers are its constant table `M::MAPPED: Option<MappedMemory<M>>` (`extent`, `locate`, `check:
  Option<..>`, `read(&mut M, Access, Mmio)`, `read_pure(&M, ..)`, `write(.., u32)`, `peek`), clean accesses only
  (the register-policy layer decodes; `locate(offset, size)` is the register block and policy, also what the
  machine's MMIO route cache stores; `check` is the model's access check, `Some` with `CHECKED`); no bus port.
  `#[register_hooks]` declares the table (`MappedMemory::REGISTERS`) on any impl of the model; `#[handlers]` makes it
  `Peripheral::MAPPED`. `MappedMemory::<M>::OF` is a build error for a model without registers, so
  `b.memory_mapped(m)` and harness accesses need `#[register_hooks]`; models without registers implement only
  `Peripheral`. `Mmio { offset, size, now, attrs }` carries its time (`Mmio::new(offset, size, now).with(attrs)`);
  there is no `MmioRequest`;
  decoding and the register policy (unmapped offsets, sub-word accesses, their warnings) leave the model for the
  register-policy layer the machine and the harness place in front of the window, so these functions get only clean
  accesses to a real register: human 2026-10-27, machine-description.md §4, built by A-mmio-fuse step 1a),
  inputs through the typed `InputPort` handles (`deliver`), timers through `fire_timer` / `fire_clock_timer`.
  After every handler that can change state the instance reconciles its bookkeeping with the model's fields
  (inputs restored from their wire values with their reactions, deferred to an event at the access time after a
  register access; timers and clock timers scheduled as the fields say), so a handler may replace the whole
  model (`*self = Self::new(..)`). After a pure read (`read_pure` answered) nothing is reconciled.

## Ports (typed; design: builder-and-ports.md)
- Same-timestamp values are delivered deferred (delivery phase).
  - Why: re-entrancy safety.
- Port kinds are open: the kind is the value type, `impl PortKind for K { const DELIVERY: Delivery; type
  Delivered }` (`State` | `Event`; what an input is handed: the value, for `Clock` the line's `ClockIn`, kept in v1);
  built-in `Level`, `Strobe`, `Clock`, `Value`.
- State outputs are `#[output]` methods (net change per instant, builder-and-ports.md); event outputs are
  `Output` fields (`emit`). State inputs are `Input` fields (current value, optional `#[on(self.x)]` reaction on a
  change), clock inputs `Input<Clock>` fields (`get()` returns the clock line's time base, a `ClockIn`; builder-and-ports.md "Clocks"), event
  inputs field-less `#[on(self.x)]` reactions with the value (E3). A kind on the wrong side is a compile error.
- Ports are declared once, the kind following from the field type or signature: `kernel_clock: Input<Clock>`,
  `#[on(self.rx)] fn rx(&mut self, req: &InputRequest<Symbol>)`, `#[output] fn irq(&self) -> Level`, `tx:
  Output<Symbol>`, or fixed-size arrays (`[Input<K>; N]`, `OutputArray<K, N>`). `#[derive(Peripheral)]` + `#[handlers]` generate the port-handle struct (`u1.ports().rx: InputPort<M,
  Symbol>`, `u1.ports().irq: OutputPort<M, Level>`; bound handles only) and the port lists (field or method name = port name).
- Inputs are typed: each `InputPort` handle carries its generated delivery. `Peripheral` has no untyped input
  method, so hand-written input dispatch is impossible. A timer without its method, a method without its timer
  or a misdirected signature does not compile.
- Values travel in their real type (per-output buffers, typed delivery per wire; builder-and-ports.md "Signal path").
- Wires store the state value on both ends.
- `PeripheralHarness`: `drive(h.ports().rx, symbol)`, `drive_clock(h.ports().kernel_clock, freq)` (a
  stand-in clock line per clock input), `output(h.ports().irq)` (state outputs),
  `history(h.ports().tx)`, `log()` entries (time, port, name, array element, value; `Display` as
  `<ps>ps <name>=<value>`, `<name>[<n>]` for arrays; copies of the values), `restore(model, now)` (continue
  from a snapshot), `into_periph()` (the model back at a snapshot point); `read` / `write` / `peek` for a
  a model with registers (privileged software; `read_as` / `write_as` with other bus attributes `Attrs`). It runs the
  model in an `InstanceOf<M>` like a machine slot (`Signals`, `TimerQueue` and the wire values next to
  the model) and runs the debug staleness checks before the next instant's first handler (also at run end and
  before snapshots — A-machine); each harness handler call is one instant (so the check runs before every
  handler), unless `same_instant(|i| ..)` groups several stimuli into one instant (event values logged per
  handler, state changes once, as net change; no time advance inside).

## Behavior style
- Callbacks + explicit FSM.

## Register DSL
- SVD-generated.
- Field modes.
- Split: side-effecting read/write vs pure get/set.
- The register block's `new()` holds the reset values; a reset is the model's code (`self.regs = Regs::new()`).
- Access checks are model behavior (register-dsl.md "Access check"): an optional `check` method decides from
  the register, the access's `Attrs` and its direction; register methods see `req.attrs` (e.g. bits only the
  debugger writes are a plain `if`).
- Register access model (register-dsl.md, decided 2026-10-21): one `#[read(REG)] fn(&self | &mut self, req:
  &Request) -> Response` and one `#[write(REG)] fn(&mut self, req: &Request) -> Response` per register; a write
  method stores with `self.<regs>.<reg>_mut().store(req)` (`Written<Reg> { old, new }`, typed values) when and
  if it decides to; registers
  without methods are storage. Each register's `ReadClass` (value source + `mutates`: `&mut self`, or storage
  read actions) is in the per-index table `RegisterMapped::READS`.
  - Pure reads (`&self` read method or storage without read actions) are answered by
    `MappedMemory::read_pure` (`&M`); the framework reconciles nothing after them.
  - `MappedMemory::peek` (`Mmio { offset, size, now, attrs })`: `&self` read methods and storage, never
    effects or the access check (`None` for a `&mut self` read method); `InstanceOf::peek` makes it a debugger
    access, `PeripheralHarness::peek` passes the harness time.

## Helpers
- Counter, FIFO, parsers.
- Default `Stub` for unmodeled peripherals (human 2026-10-30, acceptance-boot-scope, Q1 (a)):
  - An unmodeled peripheral is a `sim_periph_generic::Stub` built from its SVD layout
    (`sim_periph::regs::StubLayout`: window + one `RegDesc` per register / array element), generated for every
    U585 peripheral by `svd2regs --stubs` into `sim-periph-stm32/src/u585_stubs.rs` (`./x regs`). `derivedFrom`
    is resolved (GPIOC/D, USART3, UART4, SEC_* share or copy their base's registers and reset values);
    peripherals with identical register lists share one table.
  - It is a real mapping, placed like any model with registers on any segment, the external PPB included
    (DBGMCU 0xE004_4000): loads return the stored value (reset value until written), stores go through the SVD
    field modes (ro keeps, wo reads 0, w1c clears, rc/rs, write-once locks). First access to each register raises
    one `Warning::Unmodeled { offset }`; words without a register are RAZ/WI with `Warning::Unmapped` per access.
    Sub-word accesses act on lanes silently.
  - The stub's window is `layout.window`; there is no extent check. Peeks never warn.
  - Exclusives need nothing: the core's monitor is local, LDREX is a load, a passing STREX a store.
  - No behavior, no special-cased bits: a ready/busy poll the reset value does not satisfy (ICACHE SR.BUSYF,
    PWR VOSR.BOOSTRDY, USART ISR TEACK/REACK) never ends; such peripherals get real models.
  - Ungated (no bus clock), one `reset` input (back to reset values; warned registers stay warned); state is
    plain serde data (layout copied into the model, no `&'static` in the snapshot).
  - Generator rules for SVD defects: of alternates at one offset the first in document order stands for the word;
    reset bits outside the fields are read-only bits; narrow (8/16-bit) registers are their 32-bit word.

## Later
- Runtime-scriptable peripherals (e.g. Python via PyO3) for Renode-like prototyping.

## Silicon errata (approved 2026-10-16)
- Faithful to the hardware by default, modeled for silicon revision **rev U** (current production).
- Each modeled erratum has a named switch in the machine configuration (e.g. `errata.usart_2_21_2`),
  default on; tests can select ideal (RM) behavior or demonstrate an erratum.
- Errata whose effect is undefined ("data may be corrupted") are not modeled; entering the critical
  situation emits a trace warning instead.
- Silicon revision is part of `CortexMSpec`/board config so other revisions can be added later.
- **Switch mechanism (decided 2026-10-21, human):** a constructor parameter per peripheral, consistent with
  "the constructor is the power-on state": one `Copy` + serde struct per peripheral in its chip crate (e.g.
  `UsartErrata { e2_21_2, e2_21_7 }`), `Default` = the modeled revision (rev U: all modeled errata on); the board
  crate maps the silicon revision to the switch sets (`U585Errata::for_revision(rev)`), users override single
  switches; L3 tests pass the switches directly. Rejected: a global errata registry queried at run time (hidden
  dependency), cargo features (not switchable per machine).

## Warnings (approved 2026-10-18)
- Models report model-level warnings (unimplemented feature, undefined access beyond the register policy)
  deterministically via their `sys: Sys<Self>` field (`self.sys.warn(Warning)`; human 2026-10-26/27,
  A-model-reinit, was `warnings: Output<Warning>`), and the instance drains them after every handler.
  Register-DSL policy warnings (unmapped offset, sub-word access) are not the model's: the register-policy layer
  in front of the window raises them straight into the machine's warning log at the access time, attributed to the
  window's model (human 2026-10-27, machine-description.md §4; supersedes "directly into the instance's warning
  buffer"). The machine forwards warnings to tracing/logs; `PeripheralHarness::warnings()` records both kinds for
  tests. Models never use `tracing` directly.
