# Machine builder and ports (approved design, Phase A)

## Port kinds (open, extensible)
```rust
pub trait PortKind: Clone + PartialEq + Debug + Send + 'static {   // the kind is the value type
    const DELIVERY: Delivery;                                        // State | Event
}
```
- Built-in kinds, each its own value type: `Level` (`enum Level { Low, High }`, the one level type of signals
  and lines, defined in sim-types, docs/reference/interfaces/pin.md "Decisions 2026-10-21"), `Strobe`, `Clock(Option<Freq>)`,
  `Value(u32)` (numeric control signals such as flash wait states), with `From` conversions from the plain
  values. The framework's `Warning` is an effect reported through the `sys` field, not a port; `ExitRequest` is
  removed (human 2026-10-26/27, A-core-boundary and A-model-reinit). Further kinds (I2C,
  SPI, CAN, analog, pin nets) are defined by whoever needs them, without framework changes; state kinds are also
  `Default` (an unconnected input) and serde (`Input` values are snapshot state).
- State kinds are `Input` fields and `#[output]` methods, event kinds `#[on(self.x)]` reactions with a value and `Output`
  fields (see "Models are plain structs"). Mixing them up is a compile error: the generated code asserts
  `K::DELIVERY` per port in a `const` item (reported in `cargo check` too); `Input::new`, the framework's
  `Input` setter, `Output::emit`, `StateBuffer::update` and `PeripheralHarness::output` assert it again in inline `const` blocks, evaluated when
  monomorphized (full builds only).
- Wiring: fan-out always allowed; fan-in is an error unless the kind defines a resolution (extension point for
  pin nets); no implicit conversions between kinds (explicit adapter models instead).
  **The resolution point (A-machine-1b S5a, human 2026-10-28 s5-pin-design Q4 (b)):** a kind defines one by
  implementing `sim_periph::Resolve: PortKind + Default + serde` (`type Level: PortKind + Default + serde`;
  `resolve(drives: &[Self], last: &Self::Level) -> Self::Level`, order-independent, its only method; `Default` is
  the contribution before a party's first commit; a state kind, asserted at compile time where a port joins a
  net). The net only resolves and delivers (human 2026-10-28, s5a-resolve option 1): a non-clean result
  (`DigitalLevel::Contention`, `Undefined`, `Floating`) is a level value, and its reader traces the warning
  (pin.md "Resolution"; GPIO in S6).
  sim-iface implements it for `Drive` (level `Resolved`) through `DigitalLevel::resolve`, `Drive::default()` is
  `Released`. Several drives meet only in a pin net (machine-description.md §3: `PinPort`, `PinNet`), never on a
  plain wire.
- The `Signal` enum is removed: inputs get typed handlers.

## Ports on models
Ports are fields and methods of the model (next section): `enable: Input<Level>`, `kernel_clock: Input<Clock>`,
`#[on(self.rx)] fn rx(&mut self, req: &InputRequest<Symbol>)`, `#[output] fn irq(&self) -> Level`, `tx: Output<Symbol>`. Values travel in their real type
through per-output buffers (see "Signal path" below). In-flight values are always delivered before snapshot
points.

## Models are plain structs (decided 2026-10-18, revised 2026-10-18; work item A-model-fields, before A-machine)
Rule: **a field holds storage, a method holds code.** A model is an ordinary Rust struct; tests construct it,
call methods and inspect fields/output methods directly.

| | Field (storage) | Method (code) |
|---|---|---|
| Input | `Input<K>`: holds the current value of a **state** input (`get()`); in snapshots; set at reset (unconnected: kind default + build warning) | `#[on(self.name)] fn name(&mut self, req: &InputRequest<K>)`: reaction. Required for **event** inputs (field-less, E3; `req.value()`, per occurrence); optional for state inputs (on the `Input` field, called on net change; `req.value()`: the new value) |
| Output | `Output<K>`: **event** output; `emit(v)` buffers occurrences until the framework collects them after the handler | `#[output] fn name(&self) -> K`: **state** output computed from model state; evaluated by the framework after every handler and input change; net change per instant delivered |
| Clock input | `Input<Clock>`: `get()` returns the time base of the clock line it is wired to, a `ClockIn` value (port kind `Clock`; see "Clocks") | optional `#[on(self.name)] fn name(&mut self, req: &InputRequest<Clock>)` reaction, paired by name, called after a change |
| Trigger | `Trigger`: a run-time filter (`arm(filter)`, `arm_if_disarmed`, `cancel`, `is_armed`) on an external input, an own clock (`self.hclk()`, human 2026-10-29 l1b-own-clock-field) or root time; `ClockTimer` removed in L1b cut 2 | `#[on(self.trigger)] fn name(&mut self, req: &InputRequest<V>)`: internal, not a port |
| Framework (optional; human 2026-10-26/27, A-model-reinit) | `sys: Sys<Self>`: `warn(w)`, `reinit()`, `reinit_keeping(\|new: &mut Self, old: &Self\| ..)` ("Power and reset"); never pending in a snapshot (serializes as unit) | — |

- Every kind has its own value type (`Level`, `Strobe`, `Clock`, …; `From<bool>` conveniences), so the kind
  follows from the signature. The kind defines delivery: state = on net change per instant, initial value at
  reset; event = every occurrence in order, never merged (two `emit`s in one handler = two occurrences at that
  instant, in call order, to every receiver; no debug warning for several occurrences per instant: spacing
  is the model's responsibility).
- Handler requests (decided 2026-10-21, human; A-handler-requests): every handler is handed one request carrying
  its context, by reference: `#[on(self.trigger)]` reactions an `InputRequest<V> { at, n, value }` (match time, element of a trigger
  array, the matched value), `#[on(self.input)]` reactions the same (delivery time, element of an array port, the
  new value of a state or clock input or the event value), register methods the bus `Request` (register-dsl.md
  "Register access model"). Reactions may take `bus: &mut dyn Bus` as their second parameter;
  anything else is a compile error. Register methods and `MappedMemory::read`/`write` have no `bus`:
  only reactions master the bus (no nested accesses, machine-description.md §4; decided
  2026-10-21, human 1a): as in hardware, a register access starts bus traffic at the earliest from the next
  event, e.g. a timer it arms (at the access time or later). A register method that requests a reinit ("Power and
  reset") gets the redelivered inputs' reactions deferred to an event of the instance at the access time, outside
  the access (decided 2026-10-21, human (a); kept by A-model-reinit, human 2026-10-26/27).
  Warnings go through the optional `sys: Sys<Self>` field (`self.sys.warn(w)`; human 2026-10-26/27, A-model-reinit;
  was `warnings: Output<Warning>`). Register-DSL policy warnings are not the model's: the register-policy layer in
  front of the window raises them into the machine's (the harness's) warning log at the access time (human
  2026-10-27, machine-description.md §4; built by A-mmio-fuse step 1a; supersedes "directly into the instance's
  warning buffer"). There are no simulation-stop requests (`Output<ExitRequest>` removed, human
  2026-10-26/27, A-core-boundary).
- Arrays: `[Input<K>; N]`, `OutputArray<K, N>` (not `[Output<K>; N]`; it counts what is emitted), `[Trigger; N]`, and output methods with an index parameter
  (`#[output] fn pin_drive(&self, n: usize) -> Step<Drive>`); no `Vec` of ports.
- **Delivery order:** within one output, send order; between outputs of one model within one instant,
  declaration order: first the `Output` fields in field order, then the `#[output]` methods in method order
  (confirmed 2026-10-19; no counter, no hidden state).
- **Inputs come from wiring only (decided 2026-10-19):** models cannot write their own `Input` values or retract
  emitted `Output` occurrences: those operations are framework-only (hidden, `__`-prefixed or in a hidden module,
  plus this documented rule). Tests stimulate inputs through port handles or the test harness.
- **Port handles:** the derive generates a lowercase port-handle struct per model; handles exist only bound to
  an instance (`u1.ports().kernel_clock` in the builder, `h.ports().kernel_clock` in `PeripheralHarness`),
  type-checked for kind and model. Wiring syntax: `b.connect(rcc.ports().usart1_ker_ck, u1.ports().kernel_clock)`
  (output → input); board files use names. See "Model API seams" (decided 2026-10-19).
- **Snapshots:** only the struct's normal state (incl. `Input` values and `Trigger` filters); `Output` buffers
  are empty at snapshot points. On restore the framework evaluates the `#[output]` methods once and treats the
  results as already delivered; timers are rebuilt in a stable order. The restored input fields are the wire values
  (the framework keeps no copy of them since A-model-reinit, human 2026-10-26/27: no `Adopt`, no live set). The consumed-output set is
  fixed before that evaluation (lazy-reconcile F8): `InstanceOf::restore` takes it, an output nobody consumes is
  not evaluated. Restore in place (human 2026-10-30 machine-2-scope Q1: state only, into a machine built from the
  same description) is `Instance::restore_state`: it keeps the instance's consumed set and its build-time copy
  (for `reinit`, "Power and reset"); a rebuilt instance gets its copy from the builder. The own clocks are handed
  over by `Instance::restore_own_clocks` (clock-one-source.md §5), then `Instance::relink` places its triggers on
  clock lines again and lets the owner decide a deferred writer's ranges. A model's state goes through
  `Instance::save_state` / `decode_state` (postcard, `sim_periph::state`); the machine API is `Machine::snapshot` /
  `Machine::restore` (core-machine.md §10).
- **Plain registers:** a register read by an `#[output]` method or a cached view is never plain. Debug builds
  recompute all output methods and cached views before the next instant's first handler (also at run end and before snapshots — A-machine)
  and compare (stale value = failure).
- **Clocks (designed 2026-10-18; work item A-clock):** a clock input becomes a time base maintained by the framework.
  1. One shared clock object per clock line (`ClockDomain`-based), created by its producer and referenced by its
     receivers (`kernel_clock: Input<Clock>`); all receivers of a line count exactly the same cycles; a change is
     applied once and rescales the timers bound to it.
  2. Timers are `Trigger`s (L1b): a filter on a clock input or an own clock counts `Ticks` (rescaled on frequency
     change, frozen while the clock is off), on `self.sys.time` it counts `SimDuration`/`SimTime` (simulated time;
     external devices and physical delays). `ClockTimer` with `#[clock(input)]` is removed (L1b cut 2).
  3. Producers: the RCC model computes its clock tree itself (registers → frequencies/off on its clock outputs;
     oscillator/PLL start-up and ready flags as its own timers; each produced clock line is an `#[output]`
     method returning `Clock`). No shared helper functions: the `Clock` value type ("frequency or off") has
     `div`, `mul`, `when(enabled)` (off propagates); register-field decoding (e.g. HPRE → divisor) is a method
     on the generated register enum. Exact representation of non-integer frequencies (fractional PLL): see
     precision question. Board crystals (HSE/LSE) are clock inputs of the SoC from a crystal device. Rejected:
     tree as separate mux/divider/gate/PLL components (wiring volume, split RCC logic). A clock-tree view lists all
     clock objects with frequencies regardless of producer.
  4. Use in models: firmware-visible counters are `Linear` counters expressed in cycles of a clock ("one step every
     N cycles of `kernel_clock`"), re-anchored by the framework on change and stopped while off; prescalers
     inside a peripheral stay model logic in cycles (no extra clock objects); queries `freq()` (UART actual
     baud, RCC inputs, clock measurement), `ticks_at(now)` (input capture, lazy counters, DWT CYCCNT),
     `time_of(ticks)` (valid until the next clock change, never for scheduling: scheduling uses a `Trigger`); optional
     `#[on(self.x)]` reaction to a clock change, paired by name.
  5. Changes (frequency change, off, on; a source switch is a frequency change, possibly with an off phase):
     take effect at the quiet point of the instant in which the producer makes them (net change, one owner per
     line: clock-one-source.md §1, §2; delays such as
     STM32 `SWS` switching latency are the producer's own triggers). Each clock object keeps the next matches of
     its triggers in a list sorted by cycle number (never converted); the global event queue holds one entry per clock (time of
     its earliest cycle deadline), recomputed only on change (constant cost). Off: entry removed, cycle count
     frozen, timers keep their cycle numbers; on: counting resumes from the frozen count. `Linear` counters are
     anchored in cycles the same way. A timer due exactly at the change instant fires with its old expiry.
     Models never recompute timers/counters; they see changes only via the optional reaction.
  6. Precision: `Freq` becomes an exact fraction with 64-bit numerator/denominator (fractional PLLs
     `in × (N + FRACN/8192) / (M × R)` represented exactly); cycle↔time conversion per epoch in 128-bit
     arithmetic, at most 1 ps rounding per conversion, never accumulating. A change mid-cycle starts the new
     epoch at the change instant (the partial cycle restarts at the new speed: < 1 old cycle deviation per
     change, deterministic), as QEMU, Renode, gem5 and TLM platforms do; exact phase carry-over rejected
     (two-epoch transitions in every conversion, still not exact w.r.t. real synchronizers; real switching
     latency is modeled by the producer's timers). Clocks are ideal (nominal frequency, first edge at
     switch-on); per-oscillator configurable deviation is a later option.
  7. Core clock: the core is a component with `processor_clock: Input<Clock>` (RCC HCLK line). The JIT budget is
     computed in cycles of that clock up to the next event (frequency changes only happen via register
     writes, which end the block, so the next block uses the new clock); clock off (sleep/stop) = no execution,
     time jumps to the next event. SysTick: two clock inputs (processor, reference = HCLK/8 on U5) with
     `Trigger`/`Linear` (formerly `ClockTimer`), selected by CLKSOURCE (replaces the restart-anchored SysTick, removing its phase
     error); DWT CYCCNT = `Linear` on the processor clock; flash wait states stay cycles in the cost model.
- **Clock amendments (decided 2026-10-21, human):**
  1. One clock type: a producer's `#[output]` returns its frequency as `Option<Freq>` (`None` = off; `div`/`mul`
     on `Freq`, `when(enabled)` becomes `.filter(..)`); a receiver holds `Input<Clock>`, whose value is the time
     base the framework maintains (`freq()`, `ticks_at()`, `time_of()`). v1 (A-lazy-reconcile step 2): the field is
     `Input<Clock>` and `get()` returns the time base as a `ClockIn` value (`Clock::Delivered`); the name
     `ClockIn` and the producer-side value type `Clock` stay. v1.1 (A-strobe-rename): `ClockIn` becomes `Clock`,
     the old value type disappears, `Clock::Produced = Option<Freq>`. `Input<K>` stores `K::Delivered`.
  2. A timer may count on one of the model's own `#[output]` clocks (decided as `#[clock(hclk)]` on a `ClockTimer`,
     replaced in L1b cut 2 by a `Trigger` armed on `self.hclk()`) as well as on a clock input; the framework binds it to that output's line, everything else is
     unchanged. The RCC times its gate and switch latencies (RCC-051-clock-enable-latency, RCC-052-clock-disable-latency, 060..062, SWS) on its own HCLK/PCLKx
     this way (replaces the plain-`Timer` debt D-RCC-10); no feedback wires.
  3. Time->cycle conversions are the exact inverse of `time_of` (cycle starts rounded up to whole ps); fix item
     A-clock-rounding (split runs diverged at 48 MHz).
  4. Private clocks: `#[clock] fn name(&self) -> Option<Freq>` is a clock line of the model that is not a port
     (not wirable); the framework keeps and re-evaluates it like an `#[output]` clock, and `Trigger`s/`Linear`
     counters may count on it (formerly `ClockTimer`s). For clocks selected or generated inside a peripheral (LPTIM clock select, ADC
     synchronous/asynchronous clock, own oscillator, fixed divider without firmware-visible phase). Firmware-visible
     counting with phase (prescaler with preload, oversampling) stays model logic in cycles of the input clock.
  5. Own and private clocks have a time-base field (decided 2026-10-22, human): `#[clock(<freq method>)] name: Clock`
     next to the producer method `fn <freq method>(&self) -> Option<Freq>` (for an `#[output]` clock and for a
     private clock alike); the framework maintains the field like an `Input<Clock>`, so snapshots and `Linear`
     counters work without a `ClockTimer` (now removed), the per-timer time-base copies and the instance's duplicate line for a
     wired own output go away. Every clock line a model sees is then a `Clock` field. With the A-strobe-rename
     item (one clock type), after v1, before the first LPTIM/ADC model.
     Revised (human 2026-10-29, l1b-own-clock-field): no generated field. `#[clock] fn x(&self) -> Option<Freq>` is a
     private clock; `#[output] #[clock]` (output first) is also a port; `self.x()` returns `Clock`; a plain
     `#[output] -> Option<Freq>` is not a clock. The time base lives in the model's `sys: Sys<Self>` field
     (l1b-own-clock-home (a)); no `sys` field is a compile error. The port accessor mirrors the method's visibility;
     cross-crate ports are `pub`. Built in L1b cut 2 (`ClockTimer` removed): `self.x()` returns `Own<Clock>` (the
     committed `Clock` with the filters of its line, time-functions.md "Changes from rev 2").
- **Inputs, reactions and triggers (human 2026-10-28; design in time-functions.md rev 3, signed off 2026-10-28):**
  three kinds of input (external ports, the system input `self.sys.time`, internal own clocks);
  `#[on(self.input)]` and `#[on(self.input.filter..)]` replace `#[input]` and `#[timer]`; `Trigger`
  (`trigger.arm(self.kernel_clock.at(k))`) replaces
  `Timer` and `ClockTimer` (built, L1b; both removed); filters are declarative data and start at the
  input (`.at/.after/.from/.every/.take`), stored as a model-local `ClockRef::Input(port)|Own(i)` (l1b-clock-ref (b)).
  After restore `every` resumes at the first match strictly after `ticks_at(now)` (l1b-every-restore (a)). Points above
  that still say timer mean a `Trigger` (`ClockTimer` removed in L1b cut 2).
- **One source per clock (escalation 12, direction and seam human 2026-10-31):** every clock line
  has exactly one owner that computes it; for an `#[output]` clock that is the producer's own line, and the
  machine's line of the output adopts the producer's `ClockIn` at the quiet point (a per-output flag in the
  producer, no machine-side pending list). Design, migration and the sentences of this section it makes stale:
  [clock-one-source.md](clock-one-source.md).
- **Port kinds as two marker traits (decided 2026-10-22, human; with the A-strobe-rename item after v1):**
  `PortKind` with `const DELIVERY` and `type Delivered` becomes `trait State` (on-change delivery; requires
  `Default` + serde) and `trait Event` (always delivered). `Input<K: State>` fields and `#[on(self.x)] fn(&K)` for
  `K: Event` are checked by the compiler instead of a const assertion; per-kind delivery stays (both ends of a
  connection agree by type); `Delivered` disappears with the clock type merge in v1.1 (`Input<Clock>` holds the time base, clock amendment 1);
  in v1 `Input<K>` stores `K::Delivered` and `get()` returns it by value (`Clock::Delivered` is `ClockIn`).
  `Delivery::OnChange`/`Always` remain only as names in docs and port metadata if still needed.
- **Implementation (A-clock; crates `sim-types`, `sim-time`, `sim-periph`, `sim-regs-macro`, `sim-cortex-m`):**
  - `Freq` is a reduced `u64 / u64` fraction (`checked_mul`, `checked_div`: exact, error beyond 64 bits).
    `ClockDomain` (`sim-time`) is the epoch `(t0, tick0, freq)` (`with_epoch`, accessors for generated code,
    serde); conversions are 128-bit (64-bit picoseconds × 64-bit numerator), rounded once per conversion. One
    rounding defines the cycle grid: cycle `n` starts at `time_of(n)`, its exact start rounded up to whole
    picoseconds; every instant→cycle conversion is the exact inverse on that grid (`ticks_at(t)`: the last cycle
    starting at or before `t`; `next_tick(t)` / `ClockIn::next_cycle(t)`: the first starting at or after `t`;
    `ticks_until` counts between the two), so a cycle start converts back to its own cycle also when the period
    is not a whole number of picoseconds (48 MHz) and a run split at any instant loses no cycle (A-clock-rounding).
  - `Clock` (the kind of clock lines): `div`/`mul` are the operators `Div<u32>`/`Mul<u32>` (`hclk / 8`,
    `hse * n`), exact; a factor of 0 gives off, a divisor of 0 or a fraction beyond 64 bits panics (a host
    bug, like `Duration * u32`: register-bounded factors of real clock trees stay far below); `when(enabled)`,
    `Clock::OFF`. Off propagates.
  - Clock input field: an `Input<Clock>`, an input port of kind `Clock` with the one input handle type,
    `InputPort<M, Clock>` (A-model-seams): `Clock::Delivered` is `ClockIn`, so its delivery hands the line's time
    base to the field and calls the reaction on a change; `get()` returns the `ClockIn` by value. A field of type
    `ClockIn` is rejected by the derive, with a hint to use `Input<Clock>`. Queries (on the `ClockIn` value): `freq()`, `ticks_at(now)` (saturating; frozen
    while off), `time_of(ticks)` (documented: `Timed` validity only), `ticks_until(now, deadline)` (the CPU
    budget; `None` while off), `epoch()` (for generated code). Unconnected: `ClockIn::OFF` (off at cycle 0).
  - `ClockLine<T>`: the framework's clock object of one line; every line has one owner that computes it
    (clock-one-source.md §1). `set(now, Clock)` is the owner's: it applies the producer's net change at the
    instant's quiet point (a running clock starts a new epoch at `now` from the cycle count reached there; off
    freezes the count; on again resumes it, the next cycle one period after switch-on); a copy of a line another
    one owns (the machine's line of an `#[output]` clock, a stand-in's line) takes the owner's time base with
    `adopt(ClockIn) -> bool` (keeps the armed timers and their cycles); the receivers get `clock()` through their
    clock input ports (`Instance::deliver`) after an adoption that changed it. Armed clock timers are
    kept sorted by `(deadline cycle, start order)`; `next_key()` is the line's entry for the global event queue
    (time of the earliest deadline, constant time after a change), `pop_due`, `arm` (a deadline the instance
    resolved, or restored after a snapshot) and `cancel`. `T` identifies a timer: `(SlotId, timer index)`, the
    instance and its timer; an instance reaches the lines of its clock inputs through the owner's
    `ClockLines` (a supertrait of the owner's `RegisterHost`, reached as `Env::host`: one stand-in per clock input in
    the harness, shared lines in the machine).
  - Triggers on clock lines (L1b; they replaced `ClockTimer`, which is removed): a `Trigger` armed with a filter on
    a clock input (`self.kernel_clock.after(n)`) or an own clock (`self.hclk().after(n)`) counts its cycles; units
    are checked by the compiler (`tests/compile/ui/fail_trigger_units.rs`). After every handler the `Instance`
    places the next match of each trigger the handler armed or canceled on its line (`trigger::Line::Input(port)`:
    the owner's line, `Line::Own(i)`: the instance's own line; time-functions.md "Changes from rev 2", filter
    storage and equal instants), `Instance::visit_clocks` and `Instance::relink` rebuild the lines' matches after a
    restore, and a popped match runs the reaction with its matched cycle. A match the clock has already reached is
    due at once. Equal matches (also against root time) run in rank order: slot, then trigger index (human 2026-10-29
    l1b-equal-instant-restore (1), time-functions.md "Changes from rev 2").
    Arrays of `Input<Clock>` are not built (no user yet); a `[Trigger; N]` may count one clock (the RCC).
  - Own and private clocks (amendments 2 and 4, implemented in A-clock-own-output; syntax human 2026-10-29
    l1b-own-clock-field, built in L1b cut 2): `#[clock] fn x(&self) -> Option<Freq>` is an own clock (private: not in
    `Ports`/`OUTPUTS`, not wirable), `#[output] #[clock]` (in this order) also a port; the macro rejects the other
    order, an array output, a wrong signature and a model with own clocks but no `sys: Sys<Self>` field (unit tests
    in `sim-regs-macro/src/model/tests.rs`, UI tests `fail_clock_before_output.rs`, `fail_clock_without_sys.rs`,
    `fail_clock_return_type.rs`, `fail_private_clock_signature.rs`, `fail_clock_output_array.rs`,
    `fail_output_freq_without_clock.rs`). `#[handlers]` moves the body to a hidden method and generates the
    accessor `x(&self) -> Own<Clock>` (the committed time base from `sys`, with the filters of `Line::Own(i)`). The
    own clocks of a model (every `#[clock]` method, in method order; clock-one-source.md §1) are
    `Model::OWN_CLOCKS` with their ports `Model::OWN_CLOCK_PORTS`, evaluated one by one (`Model::own_clock(i)`, the
    body). The instance's `TimerQueue` keeps one `ClockLine` per own clock (same sorted list, rescale and freeze
    code as every line) and sets every one from its body's value at the instant's quiet point
    (`Instance::set_own_clocks(sink)`, the net change since the last quiet point, in own-clock order; it returns
    whether one changed, and the machine then renews the slot's agenda entry); a changed time base is committed
    into the model's `sys` field (l1b-own-clock-home (a)). A consumed `#[output]` clock whose own line changed sets
    its unread flag and is handed to `sink` as `(port, Clock)` once, its flag cleared; the owner's line of that
    output adopts it, so the producer's and the consumers' triggers count one time base by construction. The
    matches are merged into `Instance::next_timer` / `fire_timer`. A snapshot restores every own line from `sys`
    (`Instance::restore`), and a `Linear` counter on an own clock reads its accessor. Tests:
    `crates/sim-periph/src/own_clock_tests.rs`, `crates/sim-periph/tests/own_clock.rs` (rescale, freeze, private
    clock, same-instant undo, arrays, snapshot split runs). The RCC times RCC-051-clock-enable-latency, RCC-052-clock-disable-latency, RCC-063-msi-range this way
    (`self.hclk()`, `pclk1()`, `pclk2()`).
  - `PeripheralHarness`: one stand-in line per clock input (by port index, off until driven),
    `drive_clock(h.ports().kernel_clock, clock)`; Timer and clock-timer expiries merged by `(time, order)`,
    never before the current time; `restore` rebuilds the lines from the `Input<Clock>` fields and re-arms the clock timers. Its
    quiet point is the end of each instant: it sets the own lines and drops the handed outputs (no machine lines;
    a clock port's history stays served from the log). The stand-in machine of
    `crates/sim-periph/tests/clock_path.rs` wires a producer's `Clock` output through one line to two receivers
    (the line adopts the producer's own line at the quiet point) and checks zero allocation for clock changes in
    steady state.
  - Core (A-core-ppb): `CortexM` has the clock inputs `processor_clock` and `reference_clock` (`Input<Clock>`); its `SysTick`
    is anchored in cycles of the clock CLKSOURCE selects and pends `SysTick` through the clock timer of that
    clock (`systick_processor` / `systick_reference`); `SYST_CVR` stays computed at the read time (a reload
    value written while counting applies at the next wrap: two periods, not one `Linear`). `DWT_CYCCNT` is read
    from a `Linear` counter on `processor_clock`. No clock reaction is needed: frequency changes and off phases act
    through the cycles. `CortexM::processor_clock()` is the same input, for the JIT budget
    (`ClockIn::ticks_until`). The machine-side lines shared by several slots, the wiring of `Clock` outputs to
    `Input<Clock>` inputs and the clock-tree view come with A-machine.
  - **Core clock seam (decided 2026-10-19, option B):** the processor clock is declared where the core is
    added: `b.core(CortexM::new(..)).clock(rcc.ports().hclk).add()` (like `.bus_clock`; missing = build
    error). The machine holds that line, the adopted copy of the producer's own `hclk` line
    (clock-one-source.md §4), computes the JIT budget from it and connects the same line to the
    core's own processor-clock input (`CortexM` `processor_clock`, which `SysTick` and `CYCCNT` count), so
    budget and SysTick/CYCCNT cannot diverge.
    Which core input that is, is a builder-side declaration of the core type in the machine crate; `CoreModel`
    is unchanged. Rejected: option A (the core reports its clock through `CoreModel`: a second clock type in
    `sim-types` alongside `ClockIn`, and every core model would have to report scheduling data). Precedent:
    gem5 (`clk_domain` in the configuration), Arm Fast Models (CPU clock port wired in the platform); QEMU
    (`-icount` shift) and Renode (`PerformanceInMips`) decouple CPU speed from the clock tree. Performance:
    same as A (one budget computation per slice; per-block counting unchanged).
- Rejected: `self.now()` via a framework-stamped field (stale outside handlers); `self.bus()` via a field
  (`Rc<RefCell>` or `unsafe`); a context object/`Env`; a send-order counter (thread-local hidden state);
  methods as wiring handles (function identity not reliable in Rust); `set` for event outputs (suggests
  overwrite); state outputs set explicitly (can be forgotten).
- **Implementation (A-model-fields, revised in A-model-seams; crates `sim-periph`, `sim-regs-macro`):**
  - `#[derive(Peripheral)]` on the struct and `#[handlers]` on one inherent impl after it, in the same module,
    together generate `impl sim_periph::__private::Model` (the hidden supertrait of `Peripheral`) and the
    port-handle struct `<Model>Ports`; `Peripheral` follows for every complete model (a blanket impl over
    `__private::Model`, serde and `Send`: there is no framework reset, "Power and reset"), a model with bus
    registers has a `#[register_hooks]` impl (its table `Peripheral::MAPPED`; was `MemoryMappedPeripheral` with
    `mmio!()`, replaced by A-mmio-fuse step 1b); `M::Ports` names the handle struct
    (through the supertrait). A derive sees only the struct and an attribute only its impl, so the derive emits a
    `macro_rules!` bridge carrying the struct, which `#[handlers]` invokes with its methods' signatures; one
    generator (`__peripheral_model!`) checks and generates everything. Every model therefore has one
    `#[handlers]` impl (it may be empty; a missing one is the error "`M` is not a complete peripheral model",
    carried by `__private::Model`). `#[handlers]` and `#[register_hooks]` may annotate the same impl.
  - Port indices (and the delivery order between outputs): inputs are the `Input` fields (clock inputs included) in field
    order, then the event-input methods in method order; outputs the `Output` fields in field order, then the
    `#[output]` methods in method order. Array output methods give their length: `#[output(len = 16)] fn
    pins(&self, n: usize) -> Level`. Event inputs take `&K`, or `K` by value for `Copy` kinds.
  - Fields are recognized by type name (`Input<K>`, `Output<K>`, `Timer`, arrays of them (`[Input<K>; N]`, `[Timer; N]`, `OutputArray<K, N>`); `Sys<Self>` at most
    once, optional; human 2026-10-26/27, A-model-reinit, replacing `Output<Warning>` exactly once and
    `Output<ExitRequest>` at most once, no alias). Framework types nested in other types are rejected; every
    other field gets a compile-time check that it is not a framework type under another name (a type alias). A
    wrapper struct around a `Timer` cannot be seen through: framework types are direct fields.
  - Bound handles: `__private::Model::bound_ports(SlotId)` builds the handle struct for one instance (`SlotId`:
    a machine slot, instance 0 in the harness); `Instance::ports()` and `PeripheralHarness::ports()` hand it
    out, there is no `M::PORTS`. An `InputPort<M, K>` carries its target (`InputTarget`: for a state or clock
    input the projection to its `Input` field, which only the framework can set; or the event input's method),
    an `OutputPort<M, K>` a read-only view of its values (`OutputValues`: the `Output` field or the state
    buffer); both are generated descriptions, function pointers that project fields or call the model's methods
    (also the `#[timer]` dispatch `on_timer` and the input reactions' dispatch `on_input`). `PortKind::Delivered`
    is what an input is handed (`ClockIn` for `Clock`, the value otherwise). Delivery (`InputPort::deliver`) is
    crate-private. Removed by A-model-reinit (human 2026-10-26/27): the framework's copy of the wire values
    (`Wired`, the generated `__private::Model::InputValues`, `Adopt`), `__private::input_field()`, the per-port
    `visit_input(port)` that paired a field with its `Wired` copy, and the instance's live-input set.
  - `Instance<M>` (crate `sim-periph`): the model with its framework state, `Signals` (one `StateBuffer` per
    `#[output]` method, the event values of the round, the state changes of the instant), its warning buffer, the
    build-time copy of the model (A-model-reinit) and `TimerQueue` (timers, the clock timers' deadlines on their
    lines, the event of input reactions deferred from a register access), all crate-private. `new` takes the model
    as constructed (power-on) and keeps the build-time copy of it before anything else runs, `start` runs its first
    instant (what the constructor set up: timer requests, the initial state output values as changes). Its
    operations take an `Env<'_, R>` (time and the owner's host: `RegisterHost` or `BusHost`, with order counter and `ClockLines`; the bus only in `BusHost`) and each runs one handler,
    reconciles ("Power and reset": timers, a requested `reinit`) and collects its effects (timer and clock-timer
    requests, warnings drained from `sys`, state outputs evaluated, values listed): `deliver(port, &value)`,
    `fire_timer` / `fire_clock_timer`, and
    for a model with registers `read` / `write` of an `Mmio` (offset, size, bus attributes `Attrs`;
    plus `peek`; `read` answers a `Read { value, handled }`: a pure read (`read_pure`) runs no reconciliation and
    the owner books nothing after it);
    the owner then delivers the instant ("Instant semantics and nets"): `events()` / `end_round()` per event
    round, `changes()` / `commit()` per commit phase, `set_own_clocks(sink)` at the quiet point (the own clock
    lines and the hand-over of changed `#[output]` clocks, clock-one-source.md §3), `end_instant()` at the end,
    `drop_instant()` to drop the
    rest (`value(port, signal)`, `debug(signal)`, `take_warnings`; `take_exit_request` removed,
    A-core-boundary). `restore` /
    `visit_clocks` / `relink` after a snapshot (in place: `restore_state` with `save_state` / `decode_state`), `check()` the debug staleness check (outputs),
    `into_model` ends the instant and gives the model back at a snapshot point.
    `PeripheralHarness` is built on it (instance 0; it copies the values it logs, so its history does not
    depend on the model's buffers); the stand-in machines of `tests/signal_path.rs`, `tests/clock_path.rs` and
    `tests/instant.rs` use it with `Wire`.
  - Inputs from wiring only, by visibility: `sim_periph::__private` holds only what generated code names
    (`Model`, `InputTarget`, `OutputValues`/`Values`, the input and output
    visitor traits, `StateBuffer` for the generated buffer struct, the port-handle constructors, `copied`, the
    framework-type check); every operation that changes framework state (`Input::set`, `Output::drain`/`clear`,
    taking `sys`'s warnings and reinit request,
    the `StateBuffer` updates, `Signals`) is crate-private, so generated code and models can build descriptions but never set an
    input or retract an output (`tests/compile/ui/fail_model_writes_its_ports.rs`, `fail_unbound_handle.rs`). A model
    without registers implements only `Peripheral` (`tests/compile/ui/fail_access_without_registers.rs`).
  - Window size: `register_block!` generates `RegisterBlock::EXTENT` (end of the last register, e.g. the
    core's `PpbRegs` 0xEF4C within its 0xF000 window); `Peripheral::WINDOW` does not exist. The builder's size
    check is A-machine.
  - Not built (no user yet): array event inputs, delayed emits (a timer plus an emit in its `#[timer]` method does
    it), the unconnected-input warning (A-machine). The machine delivers every model's initial state output
    values in the commit phase of its first instant (`Instance::start`), its initial clock values at that instant's
    first quiet point; unconnected inputs keep the kind's
    default.

## Peripheral builder and bus-clock gating (decided 2026-10-18; implemented in A-machine)
```rust
let u1 = b.memory_mapped(Usart::new(UsartInstance::Usart1))   // name, base address, alias, size from the SVD instance
          .bus_clock(rcc.ports().usart1_pclk)
          .add();                                          // registers in the parent builder, returns a Copy handle
let lcd = b.memory_mapped(Lcd::new()).name("lcd").at(0x6000_0000).size(0x100).add();   // no SVD: all mandatory
let hse = b.peripheral(Hse::new(Freq::mhz(16)?)).name("hse").add();   // no bus registers: no address, no size
```
- **Window size comes with the address (decided 2026-10-19, replaces "size from the model"):** base address and
  size are entries of the chip's memory map, so both come from the SVD instance, or for models without SVD from
  `.at(base).size(bytes)` (two steps; missing = compile error, typestate). The model only knows the extent of
  its register list (`register_block!` generates it); `build()` errors if the extent exceeds the mapped size; a
  larger window is fine (the gap answers with the model's unmapped policy, applied by the register-policy layer).
  `Peripheral::WINDOW` is removed. Name: from the SVD instance, otherwise `.name(..)` (mandatory). A name override
  for SVD peripherals only when a user needs it.
- `.add()` ends the chain (`#[must_use]` chain); `build()` is reserved for producing the machine/assembly. Rejected:
  `build()` for both (double meaning), closure form.
- **Bus-clock gating:** the clock gating register access is declared at the mapping (`.bus_clock(..)`), not as a
  model input; models only have the clocks their function uses. While the clock is off the window answers by the
  off-rule of the access policy of its address range ("Access policies per address range": `GateOff`; STM32
  `GATE_OFF`: writes ignored, reads 0, no trace warning; other families: bus fault); a mapping with
  `.bus_clock(..)` outside every policy range is a build error (`Ungoverned`). The bus layer switches the peripheral's pages to the
  slow path so JIT direct access to plain registers is gated too. Clock gating is general across vendors; the
  consequence is per chip (verified from each chip's manual when modeled). No `.bus_clock` = always accessible
  (core registers, test machines, the RCC itself), also inside a policy range.

## Access policies per address range (decided 2026-10-21, human; P8 revised; mechanism since A-machdesc-2)
- Chip bus topology that changes accesses (e.g. an AHB-to-APB bridge) and the chip's off-rule for a window whose
  bus clock is off are declared once per address range in the board description, not per peripheral and not in
  the core: `b.access_policy(range, policy)`. Generic trait in sim-periph; implementations live in chip crates
  (sim-periph-stm32: `Stm32Apb`, RM0456 r7 §2.1.12 p.133: 8/16-bit accesses to APB registers become 32-bit
  accesses with the data duplicated into all lanes, plus the P8 warning, by the `ApbBridge` middleware; it stays
  STM32-supplied middleware in front of the windows' generic register-policy layer, which knows no chip rule
  (human 2026-10-27, machine-description.md §4, mmio-fuse.md rev 7);
  `Stm32Ahb`: no middleware, accesses unchanged; both: off-rule `GATE_OFF` = reads 0 and writes ignored,
  RM0456 r7 §11.4.24 p.503).
- Since A-machdesc-2 (machine-description.md §4, §8 step 2) a policy is compiled at `build()` into the bus layers
  of the paths to the windows in its range: its middleware chain and the off-rule of its gated windows.
  ```rust
  pub trait Layer {                                   // everything on an access's path
      fn access(&mut self, req: Request, next: &mut dyn Next) -> Response;   // forward (changed), answer, change
      fn take_warnings(&mut self, out: &mut Vec<Warning>) {}                 // its warning output
      fn transparent(&self, addr: u32, size: Size, attrs: Attrs) -> bool { false } // skippable (route cache)
  }
  pub struct Request { addr, size, data: Option<u32>, at: SimTime, attrs: Attrs }   // addr rebased to the target
  pub type Response = Result<u32, BusError>;
  pub enum GateOff { ReadZeroIgnoreWrite, BusFault }  // what a component answers while its bus clock is off
  pub trait AccessPolicy {
      fn compile(self) -> CompiledPolicy;             // once per range, at `access_policy` / `with_policy`
  }
  pub struct CompiledPolicy {
      pub middleware: Chain,                          // the layers on the path, outermost first; one chain per range
      pub gate_off: GateOff,                          // the chip's off-rule for gated windows in the range
  }
  b.access_policy(0x4001_2C00..0x4002_0000, Stm32Apb);   // APB2: USART1 inside is behind an ApbBridge
  ```
- Applies to every bus master (CPU, DMA, debugger, core stacking): `build()` flattens the address map into one
  table per master (range → middleware on the path, answering layer; the CPU's table also holds the core's own
  window, the PPB, which no other master reaches; the debugger uses the CPU's), one lookup per access. Mappings
  outside every range have no middleware and pay nothing. `PeripheralHarness::with_policy` puts the same
  middleware in front of the model (bus clock running) so L3 tests see the bridge behavior; the harness, like the
  machine, always places the register-policy layer behind it (2026-10-27). Models are unchanged: APB models
  only ever see 32-bit accesses; AHB models keep per-lane sub-word accesses (P8) and the read-size hook
  (A-hook-read-size).
- Gating in the answering component (machine-description.md §4): `.bus_clock(..)` stays per mapping (it connects
  the window's bus clock line); the window, the answering layer of the path, reads that line at the access time and
  answers by its range's off-rule while it is off (the model sees nothing, no warning); the clock line changes in the
  quiet point of the instant its producer changed it. A mapping with a bus clock outside every policy range is a
  build error (no off-rule). The middleware in front still acts (the APB bridge widens and warns before the gated
  window answers); the register-policy layer sits behind the gate, so a gated window answers by its off-rule
  without a policy warning (2026-10-27).
- Rejected: `.apb()` on the mapping (chip knowledge in generic code; APB itself is generic AMBA, the duplication
  is ST's bridge), a property of the core (DMA goes through the same bridge; AHB peripherals see real byte
  accesses). Names rejected: Bridge, BusSegment, AccessAdapter, Interconnect.
- **Implementation (A-access-width, reworked in A-machdesc-2; crates `sim-periph`, `sim-machine`,
  `sim-periph-stm32`, `sim-board-stm32u585`):** sim-periph: `Layer`, `Next`, `Open` (an open bus output: every
  access a bus error; the `next` of an answering layer), `Request`/`Response`, `Chain` (middleware of one path),
  `GateOff`, `AccessPolicy`. `b.access_policy(range: Range<u32>, policy)`; `build()` errors `PolicyOverlap` (two
  ranges share addresses), `PolicySplit` (a window or one of its aliases partly inside a range) and `Ungoverned` (a
  window with `.bus_clock(..)` with a placement in no range). `.alias(base)` on a mapping places the same window at
  a second address (e.g. a secure alias), each placement with the middleware of its own range. The machine
  (`sim-machine/src/table.rs`, `host.rs`): one `Table` per master (`Topology { cpu, bus }`, the table chosen by
  the request's master), entries `(base, size, Target::{Memory, Window})`, a window carrying its slot, its clock
  line with the off-rule and the index of its middleware chain (`None` outside every range or for a range without
  middleware: no call); the chains live in `Shared` and are lent like slots while they run (an access into a
  running chain, possible only on the open nested path of A-machdesc-1, is `BusError::Denied`); memories and
  windows answer as `MemoryEnd` / `WindowEnd` layers. The middleware's warnings are the window's model's, at the
  access time (`Machine::take_warnings`, `PeripheralHarness::warnings`). STM32: `sim_periph_stm32::bus::{ApbBridge,
  Stm32Ahb, Stm32Apb, GATE_OFF}` (`ApbBridge` stays with A-mmio-fuse, human 2026-10-27); the U585 board declares
  the AHB1-3 and APB1-3 ranges with secure aliases (`sim_board_stm32u585::{AHB, APB}`,
  crates/sim-board-stm32u585/spec/ref/memory-map.md §4). Model bus masters (DMA through `Bus`), the core's stacking and the debugger
  take the same path (A-bus-host).

## Builder (target syntax as designed in A-machine; the builder is crate-private since A-machdesc-5, descriptions are the public way: machine-description.md)
```rust
let mut b = MachineBuilder::new();
let rcc = b.memory_mapped(Rcc::new()).add();
let cpu = b.core(CortexM::new(CortexMSpec::CORTEX_M33))
           .clock(rcc.ports().hclk)                           // processor clock: JIT budget + the core's processor_clock
           .add();
b.memory("flash", Addr::new(0x0800_0000), Memory::flash(2 << 20));
let u1 = b.memory_mapped(Usart::new(UsartInstance::Usart1))   // name, address, alias, size from the SVD instance
          .bus_clock(rcc.ports().usart1_pclk)
          .add();                                             // Copy handle of the Usart instance
b.connect(rcc.ports().usart1_ker_ck, u1.ports().kernel_clock); // output → input of the same kind (Clock)
b.connect(u1.ports().irq, cpu.ports().irq[61]);                // output → input of the same kind (Level)
let mut m = b.build()?;   // Machine<Built>
m.load(&image)?;
let exit = m.run_for(SimDuration::from_ms(100))?;          // Exit::{TimeReached, SemihostingExit(code), Lockup, Breakpoint, …}
```
- Typing: the port handles come from the instance handle (`u1.ports()`, generated per model, see "Port
  handles"); `connect<K>(OutputPort<_, K>, InputPort<_, K>)` accepts only an output and an input of the same
  kind; core ports come typed from the core handle. Port handles are constructed only by the framework.
- Flash wait states: the flash interface's `Value` state output to the memory timing of the flash region; the
  syntax is decided with A-machine.
- `build()` errors: overlapping windows, fan-in without resolution (an interrupt line beyond the configured count
  warns at run time).
  Trace warnings: unconnected inputs.
- Board-file readiness: port names + serde `Config` per model, generated by derive.
- **Since A-machdesc-5 the builder is crate-private:** `Machine::build` drives it from a description
  (machine-description.md: `Part`, `Core`, `MemoryBlock`, `AddressSpace`, `BuildOptions` for JIT options, probes and
  the warning limit); the call syntax in this section and in the examples below is the builder's. `Handle<M>`,
  `Memory` and `ProbeId` stay public; `core(..).clock(..)`, `.window(..)`, `probe(..)` and the public
  `access_policy(..)` of the builder are gone (their descriptions are `Core::processor_clock`, `AddressSpace::window`,
  `BuildOptions::probe`; placement and bus-clock gating are in the segments and the models, machine-description.md
  §3, §4).
- **Implementation (A-machine-1a-β; crate `sim-machine`):** `MachineBuilder<C: Cpu>` (non-generic since A-machdesc-4); `b.core(c).clock(out).add()`
  (typestate: no `add` without the clock); `b.memory(name, base, Memory::ram(n) | Memory::flash(n))`;
  `b.memory_mapped(m).name(..).at(..).size(..)[.bus_clock(out)].add()` and `b.peripheral(m).name(..).add()`
  (typestate); `.name(..).window(w)` instead of `.at(..).size(..)` takes a generated SVD window
  (`sim_periph_stm32::u585::USART1`, a `sim_types::Window`, A-machine-1a-γ; defaults from the model's own SVD
  instance are not built: no generated model carries its instance yet); handles
  `Handle<M>` (`ports()`, `slot()`); `b.connect` for every kind whose inputs take the value (a net) and for
  `Clock` (a clock line), told apart by `(K, K::Delivered)` (sealed `Connect`); `b.probe(p) -> ProbeId`;
  `b.jit(EngineConfig)`. `MappedMemory::extent` (from `#[register_hooks]`) is the register extent the size check
  uses. `build()` errors: `MissingCore`, `DuplicateCore`, `Overlap`, `Placement` (empty or wrapping window),
  `Extent`, `FanIn`, `Region` (memory the JIT
  refuses), `Start` (the first instant oscillates). **Pin nets (A-machine-1b S5a):** `PinTwoNets` (two explicit
  `PinNet`s in one net), `PinParts` (a pin port's drive output and level input of different parts); the builder
  forms the nets by union-find over the pin ports and explicit nets; the level inputs of a net count as driven
  and as fan-in targets (the exception to "fan-in is an error": the net drives them, so a wire to one as well is
  `FanIn`), and the drive outputs of a net are consumed. The undriven state inputs are listed by
  `Machine::unconnected()` (the trace sinks come later); model warnings by `Machine::take_warnings()`.
  **Bounded warning log** (human 2026-10-31, A-warnings-drain): the machine keeps the first `limit` warnings
  (`BuildOptions::warning_limit`, default 10 000, 0 keeps none) and only counts the later ones, so a host that
  never drains (CLI, benchmark, embedder; a firmware polling a stubbed register) cannot grow it without bound.
  `take_warnings()` returns `TakenWarnings { kept, dropped }` (the kept warnings in log order, the number dropped
  since the last take) and starts both over; a host that reports warnings also reports a nonzero `dropped`.

## Model API seams (decided 2026-10-19, human; A-machine-1 attempt 2)
1. **Bound port handles only:** `M::PORTS` is removed. Handles come from an instance: `u1.ports()` (builder),
   `h.ports()` (`PeripheralHarness`, its single model). The handle's instance is mandatory (`instance: SlotId`,
   no `Option`): an unbound handle cannot exist; only the foreign-handle check (handle of another builder)
   remains. The generated constructor `__private::Model::bound_ports(instance)` replaces `__private::Bind`.
2. **One wiring call:** `b.connect(output, input)` replaces the generated `<Model>Wires` (`b.wire(u1).port(..)`)
   and the `Wires` GAT on the model trait; the same call wires the core and models without registers.
3. **One input handle type; the kind decides delivery:** `InputPort<M, K>` also serves clock inputs
   (`Input<Clock>` fields, `InputPort<M, Clock>`); `PortKind` gets `type Delivered` (the line's time base for `Clock`, the value
   otherwise); the builder branches on `K::DELIVERY` (clock line vs net) internally. Removed: `Wiring`,
   `WireTarget`, `ClockInPort`, `ClockHandler`.
4. **Window size from the mapping:** see "Peripheral builder" (`.at(base).size(bytes)` or SVD instance;
   `Peripheral::WINDOW` removed; build error if the register list does not fit).
5. **Models with and without bus registers:** `Peripheral` (formerly `PeripheralModel`; ports, timers, outputs;
   no framework reset since 2026-10-20, "Power and reset") and a model with registers, one with `Peripheral::MAPPED: Option<MappedMemory<M>>` (`read`, `read_pure`,
   `write`, `peek`; was `MemoryMappedPeripheral: Peripheral` with `mmio!()`, replaced by A-mmio-fuse step 1b). Builder: `b.peripheral(m)` (no address) and `b.memory_mapped(m)`
   (`.add()` only after `.at().size()` or with an SVD instance: compile-time check). No dummy bus methods.
6. **Framework part hidden by real visibility (no convention where the compiler can enforce it):**
   - `Instance<M>` (public, `sim-periph`): one model with its framework state (`Signals`, `TimerQueue`); only
     rule-preserving operations (deliver to an input port, MMIO read/write, fire due timers,
     list the instant's output values, end the instant with commit/clear in the right order). The machine slot
     and `PeripheralHarness` both use it (replaces their duplicated collect → deliver → commit → clear
     sequences). `Signals`, `StateBuffer`, `Input::set`, `Output::drain`/`clear` are `pub(crate)`.
   - `sim_periph::__private` (`pub` + `#[doc(hidden)]`, needed only because proc-macro output expands in the
     model's crate) keeps only side-effect-free descriptions: port tables, the generated trait
     `__private::Model` (supertrait of `Peripheral`, carries the "not a complete peripheral model" hint),
     function pointers that call the model's methods or return its framework fields
     (`fn(&mut M) -> &mut Input<Level>`), `bound_ports(instance)`. Generated code never changes framework state
     itself; the framework does it with `pub(crate)` operations. Calling `__private` from a model can build a
     description, never set an input or retract an output.
   - Public `Peripheral` is a marker over the generated `__private::Model`, which names `type Ports`. A hand-written
     `impl Peripheral` is not supported: models are macro-generated only (`#[derive]`/attribute macro), and a model
     author never names `Ports` (human 2026-10-29 model-seams-ports-wording (b); Rust cannot complete a
     hand-written impl of the generated supertrait);
     the bus methods are the register table `MappedMemory` (was the `MemoryMappedPeripheral` trait; wording updated 2026-10-20 by orchestrator after A-core-ppb, 2026-10-27 after A-mmio-fuse step 1b).

## Debug probe (decided 2026-10-18; interface revised 2026-10-19)
- A debug probe is a machine component that is plugged in explicitly; a machine has **no probe unless one is
  plugged in** (a bare board has none). Without a probe (or when no probe takes a `Breakpoint`), every BKPT
  (including 0xAB) escalates to HardFault with `HFSR.DEBUGEVT`, as on a device without a debugger
  (crates/sim-cortex-m/spec/ref/u585-core-config.md).
- **Interface (2026-10-19, memory-mapped debug):** `Probe` is a trait in `sim-types` (no layer edge from the
  machine to any probe crate). Implementations are named without suffix: `Semihosting` (in `sim-semihost`,
  replacing its own `GuestMemory` trait by `DebugAccess`), `Gdb` (in `sim-gdb`). Several probes may be attached
  (`b.probe(Semihosting::new(..)); b.probe(Gdb::new(..))`), asked in attach order. A probe has only what a real
  probe has: bus access through the access port; it controls the core through the architecture's debug registers
  (Arm: Debug Control Block DHCSR/DCRSR/DCRDR/DEMCR/DFSR, FPB comparators, AIRCR), as OpenOCD/pyOCD do.
```rust
pub trait Probe: Send {
    fn on_event(&mut self, ev: DebugEvent<'_>, t: &mut dyn DebugAccess) -> ProbeAction;
}
pub enum DebugEvent<'a> {
    Attached,                 // probe enables halting debug (DHCSR.C_DEBUGEN), as a real probe on connect
    Halted,                   // core entered debug state (instead of polling DHCSR.S_HALT); reason in DFSR
    Wake,                     // a wakeup this probe scheduled (wake_at)
    HostRequest(&'a [u8]),    // a logged host request addressed to this probe (host-input inbox)
}
pub trait DebugAccess {       // valid only during on_event
    fn read(&mut self, a: Addr, buf: &mut [u8]) -> Result<(), MemFault>;   // bus access at `now`, with side
    fn write(&mut self, a: Addr, data: &[u8]) -> Result<(), MemFault>;     // effects (AHB-AP)
    fn now(&self) -> SimTime;
    fn wake_at(&mut self, t: SimTime);
}
pub enum ProbeAction { Continue, Pass, Exit(i32) }   // Pass: Halted goes to the next probe; Exit: end the run
```
- Routing: `Attached`/`Halted` go through the probes in attach order until one does not return `Pass`; `Wake`
  and `HostRequest` only to their probe. Host requests (e.g. GDB packets from the socket thread) enter through
  the host-input inbox, are logged and delivered at a sync point (immediately at the current time while halted).
- Follows from the architecture without extra rules: no probe (C_DEBUGEN clear) → BKPT escalates to HardFault
  with `HFSR.DEBUGEVT`; semihosting = on `Halted`, DFSR.BKPT and `BKPT 0xAB` at PC → registers via DCRSR/DCRDR,
  r0 written, PC advanced, C_HALT cleared; GDB register numbering is translated to REGSEL inside `Gdb`; FPB
  comparator count as on silicon (M33: 8), GDB falls back to software breakpoints. The core (`sim-cortex-m`)
  implements the Debug Control Block, FPB and debug state per the Arm ARM.
- **Snapshot restore (decided 2026-10-20):** probes are not part of a snapshot; after a restore every probe gets
  `Attached` again and re-initializes (debug registers, breakpoints); semihosting answers unknown file handles
  with an error.
- **Halted freezes simulated time** (as QEMU, Renode): while the core is in debug state (S_HALT) no time
  advances; a halt mode where time runs on (real board + DBGMCU freeze) is a later option with the v2 "debug
  freeze" interface. A semihosting halt is invisible to firmware.
- Control through registers and the return value, not methods: effects apply after `on_event` returns; multi-step
  logic is a state machine in the probe; an async adapter (`async fn(Target)` as a probe, for test scripts) may
  come later on top (not the base interface: suspended futures cannot be snapshotted).
- **Implementation (A-machine-1a-β):** the types above are in `sim-types` (with `MemFault`; `Probe: Send + Any` so
  `Machine::probe::<P>(id)` hands a probe back, e.g. a captured console). `Semihosting<C: Console>` is in
  `sim-semihost`; its host keeps the `GuestMemory` port (the Unicorn oracle uses it), which the probe serves
  through `DebugAccess`. A debugger access is privileged, `debug`, master `u32::MAX`, made at the current time and
  split into naturally aligned pieces of at most a word; its handlers' effects are delivered right after the
  probe call. Host requests (`Machine::host_request`) are queued and delivered in order at the next step of a
  run, also while halted (the persistent host-input log comes with A-machine-2).
- The test harness, benchmark runner and GDB server attach their probes at their single setup point; forgetting
  it shows up as a HardFault, not silent misbehavior. CLI default is decided with the CLI. The probe setup is
  part of the machine configuration and recorded with it (determinism unaffected).
- **Board probes (A-board-probe, human 2026-10-31):** the U585 board plugs in semihosting itself; a caller that needs
  another probe (a test probe making exact-instant register accesses, later the GDB server) passes it at
  construction: `Board::with_probe(assembly, console, jit, probe) -> (Board, ProbeId)`, attached after semihosting,
  read back with `board.machine().probe::<P>(id)`. Probes stay build-time only; `Board::new`/`with_jit` are the same
  board without one.

## Instant semantics and nets (decided 2026-10-20, human)
- Within one simulated instant (zero time; latencies visible to firmware are modeled explicitly with timers):
  ```
  repeat:
      event rounds until quiet      (event outputs delivered immediately, round by round, slot order;
                                     contributions to bus nets are collected by the net, not yet resolved)
      commit phase                  (every pin net with changed drives and every bus net with collected
                                     contributions is resolved over ALL its inputs at once; state values are
                                     delivered only as net change of the instant; bus nets deliver start/end)
  until quiet, or round limit reached → error "oscillation without time progress"
  ```
- State values never show zero-duration glitches (cycle-based sampling semantics: receivers see the settled value
  of the instant, as registers at a clock edge). Events are never merged.
- Nets are framework objects, not parties: pin nets resolve state drives; bus nets (`TransactionNet<P: Protocol>`)
  collect the instant's starts/replies, resolve them in the commit phase (`Protocol::arbitrate`, `resolve`,
  `duration`), hold the transfer phase and deliver `end` through their own timer. Parties only emit events and
  hold no drive state. Rejected: per-round commit (SystemC/VHDL delta glitches), immediate depth-first calls (QEMU,
  Renode: glitches, recursion), a minimum delay on every connection (invented latencies, slower; lookahead not a
  goal), a `#[settled]` model reaction, contributions held as state by every party.
- Test harness: `same_instant(|h| ..)` expresses several stimuli in one instant, so harness and machine agree.
- Extension (decided 2026-10-20, human; interfaces revision 1):
  ```
  repeat:
      event rounds until quiet
      commit phase:
          1. state nets (pins, link/role state) resolve and deliver their net change
          2. transaction nets resolve if their window is complete (no state net changed in this commit phase)
             and deliver start / end / idle
  until quiet, or round limit → error
  ```
  - ~~`Protocol` hooks~~ superseded 2026-10-20 (human): nets implement one small framework trait `Net`
    (`type Contribution`, `type Delivery`, `resolve(&mut self, cx, contributions)` in the commit phase once the
    window is closed, `on_timer`; `NetCx`: `now`, `parties`, `deliver(to, d)`, `deliver_all`, `timer_at`,
    `drive_pin`, `observe` other nets, `trace`). Framework guarantees: contributions collected and sorted by
    `PartyId` (each party's in emission order), `resolve` in the closing commit phase, deliveries take part in the
    instant semantics, net state in snapshots, `MAX_PARTIES` checked at wiring. Pin nets and every bus are `Net`
    implementations; shared parts (arbitration, `BitTime`, `Sampled`, pattern buffers, busy-until-idle) are a
    helper library net authors may use; users implement their own nets (LIN, 1-Wire, …) the same way. Rejected:
    a framework transaction phase machine with per-protocol hooks (grows with every protocol).
  - Party inputs `start`, `end` and, where the protocol has it, `idle`: events delivered by the net (its own timer).
  - Nets may observe other nets (a transaction net reads its link/role state net, I2C its SCL pin net) and drive the
    pin view of their lines.
  - Determinism: contributions are sorted by `PartyId` before `arbitrate`/`resolve` (no dependence on the order of
    `connect` lines); a party's own contributions keep their emission order.
  - `MAX_PARTIES` per interface (UART, USB, Ethernet: 2; otherwise any); `tap` = read-only observer of a net.
  - Completions (orchestrator; interfaces revision 1): "quiet" = no open window and no pending hold release; "state
    net" = every state value delivered in commit step 1 (plain state ports included); per-party delivery and a
    declared default for a missing partner are `Net` behavior (`deliver(to, ..)`).
- **Implementation (A-model-v3; crate `sim-periph`):** an `Instance` lists the event values not delivered yet
  (`events()`, output by output, emit order) and hands them out with `end_round()` (they stay readable until the
  instant ends; occurrences emitted later form the next round); `changes()` lists the state outputs with a net
  change against the last delivered value, `commit()` counts them as delivered, `end_instant()` commits and
  empties the buffers; `drop_instant()` drops the rest of the instant (undelivered events discarded; changed state
  outputs stay pending for the next commit). The round loop and its limit are the machine's
  (`tests/instant.rs`: rounds, commit, no zero-duration glitch, events never merged, the limit error with
  `drop_instant`). Nets (`TransactionNet`, pin resolution) come with their users.
- **Pin nets at run time (A-machine-1b S5a; s5-pin-design Q5 (a)):** a drive output of a pin net has a drive step
  among its routes (beside its plain nets): the commit phase copies its committed drive into the net's party
  (parties sorted by port, i.e. flatten order) and marks the net dirty. After the commit phase's deliveries, the
  dirty nets resolve over all their drives at once (`Resolve::resolve`) and deliver the result to every level
  input only when it changed, so drivers changing in one commit phase give no glitch. A pin-net delivery counts
  as commit progress (a ring oscillator meets the round limit; at time zero `BuildError::Start`); every net starts
  dirty, so a pull applies in the start instant. The net raises no warning: a contention is a delivered level,
  which the reader traces. Net state (drives, last level) is serde
  machine state, no model's, so an SoC reset leaves it alone. Without pin nets the commit phase pays one
  empty-vec test and the `deliveries`/`commits` counters are unchanged; with them a drive step counts as a
  delivery, like each level delivered. `PeripheralHarness` logs each
  handler's event values right after it and the state changes at the end of the instant; every handler call is
  an instant of its own, `same_instant(|i| ..)` runs several in one (a `SameInstant` handle: drive, drive_clock,
  read/write (`_as`), peek, no time advance).

## Conditional reactions (decided 2026-10-20, human)
Superseded (human 2026-10-28, never built): `#[input(when = fn)]` is imperative; it is replaced by declarative
filters, `#[on(port, filter)]` and filters armed in a `Trigger` (time-functions.md rev 3 §2-3); port value filters
come as a separate item before the first EXTI-like model. The text below is kept for the reasoning.
- `#[input(when = Self::method)]`: optional, for every input reaction; `method` is an ordinary `fn(&self) -> bool`
  (`fn(&self, n: usize) -> bool` for array ports), checked by the derive. The framework evaluates it after each
  handler of the model (like `#[output]` methods) and remembers the result; while false, the reaction is not called.
- While inactive: state inputs keep tracking their value (no catch-up calls when the reaction becomes active again);
  event inputs are dropped for this model (a switched-off block does not hear); nets generate nothing derived for
  it (no edges from pin patterns, no threshold crossings from waveforms).
- Without `when` a reaction is always active; an `if` inside the method stays allowed (`when` is the variant the
  framework sees in advance). Example: EXTI line reaction `when = Self::edge_detect` (RTSR/FTSR bit set).

## Nets at their own time points (decided 2026-10-20, human; supersedes the window rule, quiet points and the
## commit-phase order of the "Extension" above)
- A net delivers at the times its behavior defines. Bus nets (I2C, SPI, CAN, USB, MDIO, UART, Ethernet) collect
  contributions and decide only at the time points of their protocol, through their own timers (I2C: address
  complete after bit 8 → targets decide with their state then; ACK resolved at the end of bit 9; CAN: ACK slot
  after the CRC; USB: handshake after token + data and turnaround; SPI: the frame start, MISO ready before the first
  edge). A contribution is never answered in the instant it is made. Starts made in the same instant are collected
  and arbitrated at the next protocol time point.
- The pin net is a wire: no protocol time, so it delivers immediately (commit phase of the same instant, net change,
  no glitches). Real input delays (GPIO synchronizer, EXTI edge detection, I2C filters) are receiver behavior.
- `Net` trait (framework): `type Contribution`, `type Delivery`, `const MAX_PARTIES`, `contribute(&mut self, cx,
  from, c)`, `on_timer(&mut self, cx, id)`; `NetCx`: `now`, `parties`, `deliver(to, d)`, `deliver_all`,
  `timer_at(id, t)` (several timers), `drive_pin`, `observe` (with notification), `reacting(party)`, `trace`; board
  parameters through the net's constructor. State deliveries count as net change per instant. The framework does
  not know kinds of nets. Removed: the window rule, quiet points, `wake_next_phase`, `NetKind`, the
  state-before-bus commit order.

## Power and reset (decided 2026-10-20, human)
- `Power` (On | Off) and `Reset` (asserted | released) are plain state port kinds (own kinds for type safety).
  Models declare them where silicon has them, several where a block hangs on several supplies (ADC: VDDA + VCORE;
  RTC: backup domain + VCORE); behavior (state loss on power-off, ignoring the bus while off or in reset, register
  reset) is the model's. A model without a power input is always on.
- Supplies are outputs of components (v1: a board `Supply`, switchable by a host action or a GPIO; later the PWR
  model with internal domains and the VBAT switch); reset lines are outputs of the reset controller (v1
  `ResetController` holding the line for a duration after SYSRESETREQ; later the RCC). Wired with `b.connect`.
- Peripheral reset (RCC reset bits) is a reset input of that block, same mechanism.
- No framework reset (decided 2026-10-20, human): `Peripheral::reset`, `ResetKind`, the register reset classes
  (`Sticky`/`NoReset`), the generated `reset(kind)` and the `sticky`/`no_reset` SVD overrides are removed. Power-on
  = the constructor; a reset = the model's reaction to its reset input, typically `self.regs = Regs::new(..)`;
  what survives a reset (RCC reset flags, core debug registers) is the model's own code citing the reference
  manual. The register block keeps only `new()` (SVD reset values).
- **Model reinitialization (human 2026-10-26/27, A-model-reinit; replaces the guarantee "`*self = Self::new(..)`
  is safe in any handler" of 2026-10-20/21 and A-restore-on-construct):** a model replaces itself by asking the
  framework, through its optional `sys: Sys<Self>` field:
  - `self.sys.reinit()`: the model as constructed (power-on, a full reset);
  - `self.sys.reinit_keeping(|new: &mut Self, old: &Self| { .. })`: the same, then the closure copies what
    survives from the old model (RCC reset flags and backup domain, rcc.rs:197-208; the core's warm reset,
    core-machine.md §7), citing the reference manual. The closure is a boxed `FnOnce` (a non-capturing closure is
    zero-sized: no allocation); it runs right after the handler, so it is never pending in a snapshot (`Sys`
    serializes as unit); the last request of a handler wins. No `#[reinit]` hook and no reset-kind type.
  - The build-time copy: `Instance::new` (and `CoreInstance::new`; builder.rs:123, 204, harness.rs:192) keeps a
    copy of the model as constructed in the snapshot format (postcard, `sim_periph::state`), before `start` and the first deliveries; it equals `Self::new(..)`
    for every production model today. The snapshot includes timer requests (review R4, human sign-off
    2026-10-27): the requests of `Timer` and `ClockTimer` (both replaced by `Trigger` in L1b) become serde state (today `#[serde(skip)]`,
    timer.rs:42, 109), so a timer the constructor armed is armed again after a reinit. At snapshot points every
    request is `None` except the ones a constructor armed (the framework takes requests after every handler);
    A-machine-2 relies on the same. A machine restores in place (human 2026-10-30 Q1): every instance keeps its
    build-time copy.
  - After the requesting handler the framework (1) carries the old model's `Output` buffers and `sys` over into
    the copy (review R2: occurrences emitted before the request are still delivered, e.g. USART's
    `BusDrive::Abort` at reset, USART-117-reset-input, usart.rs:148-155; warnings are not lost), (2) replaces the model in
    place with the copy (the JIT's register-block pointer stays valid, core-machine.md §7), (3) runs the keep
    closure, (4) redelivers the state and clock inputs whose wire value differs from the kind's default (their
    values from the old model's fields, which by type hold the wire values) through the normal delivery path: each
    of these counts as a change and its reaction runs, so an IRQ line held High is latched again; an input at its
    default is not redelivered and runs no reaction (the copy already holds the default; equivalent to today's
    restore, which never restored a field equal to its wire value). A reinit requested during this redelivery (a reset input still asserted
    re-runs the reset reaction) is dropped (review R3: no loop). After a register access the redelivered inputs'
    reactions run in the instance's event at the access time (`TimerQueue::defer_reactions`), since a register
    access never masters the bus. `Timer`s and `ClockTimer`s (replaced by `Trigger`s in L1b) of the copy are then reconciled as after every handler
    (field vs queue entry or line).
  - Conventions (documented only, no check, like `mem::swap`; reviewer and implementer checklists): no `*self =
    ..` and no `self.x = Input::new()` in a handler (use `reinit`/`reinit_keeping`); no moving values between
    input fields (`mem::swap`, slice swap/rotate/reverse on input arrays); no hand-called `Deserialize` of an input.
    Replacing plain state (`self.regs = Regs::new(..)`) or a `Timer` field stays allowed. By its type an `Input`
    field holds only its wire value or the default: no setter, no `Clone`/`Copy`, `get()` returns the value,
    `Input::new()`/`Default` give the default; a `ClockIn` field is rejected by the derive. Kind defaults:
    `Power::On`, `Reset::Released` (unconnected models run).
  - Removed: `restore_inputs`, `Restore`, the after-handler input compare, the counter/stamp of
    A-restore-on-construct, `Wired`, `InputValues`, `Adopt`, `__private::input_field`, the live-input set
    (lazy-reconcile.md §3, superseded part), `Output<Warning>` (no alias: protected ui golden
    `fail_no_warnings.stderr` and sim-board-stm32u585 tests/usart_traffic.rs:50 change, approved in principle, diff
    shown before commit). Register-DSL policy warnings never reach the instance: the register-policy layer logs
    them (human 2026-10-27, machine-description.md §4; supersedes "framework warnings go directly into the
    instance's warning buffer"); the instance drains `sys`'s warnings after every handler. `sys` has no `exit()`
    (A-core-boundary: no production user). Order (**proposed**, mmio-fuse.md rev 6 §11.3, pending sign-off):
    A-mmio-fuse step 1a before A-model-reinit, so A-model-reinit never builds the instance-warning path for policy
    warnings.
  - Migration (review): the seven production self-replacements (core.rs:137-143 and `warm_reset` 222-228,
    rcc.rs:197-208, usart.rs:148-155, gpdma.rs:145-149, gpio.rs:39-43, tim.rs:91-95) become
    `reinit`/`reinit_keeping`; the self-replacing tests (instance_tests.rs 480-544, harness_tests.rs:47) likewise.
- Superseded framework guarantee (2026-10-20, wording amended 2026-10-21, human, A-handler-requests; as built
  until A-model-reinit): after every handler that can change state the framework reconciled its bookkeeping with
  the model's fields, so `*self = Self::new(..)` was safe in any handler: `Timer`s (queue entry vs field) and
  `ClockTimer`s (entry on their line; both replaced by `Trigger`s in L1b), which stays, and `Input<Clock>` fields and state `Input`s from a generated
  shadow of the wire values (a restored value counted as a net change and ran the input's reaction), which goes.
  (Scope decided by orchestrator 2026-10-20, rule: consequence of the decision; feasibility review.)
- Rejected: `ResetKind`, reset domains, framework-managed power (freeze, initial-state restore), mandatory
  `.power(..)`, generated power/reset ports.
- Rejected or deferred with A-model-reinit (human 2026-10-26/27): option B, input values held in the instance
  (read through a handler context) — held for A-output-deps: it still needs a replacement detector (restored inputs
  must count as a change), a thread-local context and `unsafe` in sim-periph (against mmio-fuse's no new `unsafe`),
  reads outside a handler return defaults, `get()` 10-25 Ir instead of 1-6 (option-B review 2026-10-26); the
  A-restore-on-construct counter/stamp (keeps a check after every handler and the whole restore machinery;
  replaced by this design, human 2026-10-26); a `#[reinit]` hook with a reset-kind type (the closure covers every kind of reset); an
  `Output<Warning>` alias; `sys.exit()`.
- **Implementation (A-model-v3; crates `sim-periph`, `sim-regs-macro`, `sim-svd`):** `Power { On, Off }`
  (`is_on`) and `Reset { Asserted, Released }` (`is_asserted`) are state kinds with `From<bool>`. The register
  block generates `new()` (and `Default`) with the reset values. (As built; the input part of this paragraph, the
  `instance_tests.rs` replacement tests and the core's `*self = Self::new(..)` are superseded by A-model-reinit
  above.) After every handler that can change state `Instance` reconciles: the
  live input fields are compared with the framework's copy of their wire value (`Wired`, kept per input
  in the generated `InputValues`; a delivery sets that copy, a snapshot restore adopts the fields). The instance
  keeps the exact set of live inputs (state and clock inputs whose wired value is not the default; a delivery
  marks it with one compare against the default, a restore recomputes it). A handler compares only the live
  inputs plus the one just delivered, through the generated `visit_input(port)`, in index order; any other
  field holds the default by its type, which is its wire value (lazy-reconcile.md §3). A field that
  differs is restored and its reaction runs (after a register access: in the instance's event at the access
  time, `TimerQueue::defer_reactions`), once per input after a handler (so a reset reaction that replaces
  the model, with the reset input asserted, does not loop: the restore of the input that triggered it is
  silent); `Timer`s are scheduled as their fields say (the queue keeps each timer's scheduled deadline), clock
  timers likewise on their lines (the instance keeps each one's armed deadline; `ClockLine::arm` / `cancel`).
  The tests in `instance_tests.rs` replace the whole model from an event input, a reset reaction, a timer, a clock
  timer, a register read and a register write (their reactions deferred), and check that the steady state still
  does not allocate. The
  core (A-core-ppb, core-machine.md §7) has `power: Input<Power>` (power-on: `*self = Self::new(..)`, power-off
  holds it off) and `reset: Input<Reset>` (asserted: a Warm reset, `*self = Self::new(..)` with what survives it
  copied back by explicit code citing debug.md §7, held off; released: its reset sequence pending).
- **Cost of the reconciliation (A-mmio-fastpath, options A and D of the MMIO fast-path design review of
  2026-10-21):** the input fields are no longer all compared: only the live
  inputs and the one just delivered (above). GPDMA has 1-3 live of 128; GPIO and USART have 2 inputs each, where
  walking the live set costs about 5 Ir more per access than the old two-compare scan (s2_const_mmio +1.83 %,
  s2_ptr_mmio +1.88 %, accepted; A-few-inputs-fast-path in v1.1). Timer and clock timer fields are still compared
  after every handler, but framework state is touched only where a field differs or has a request. A `Timer` or `ClockTimer` (both replaced by `Trigger` in L1b) without a request whose field holds the deadline the
  queue or its line has is left alone: its clock line is not reached
  (reaching a line marks it for the machine's event queue) and the machine-wide order counter is read only to
  schedule or arm a timer. The machine takes a handler's effects without a `dyn` call (A-mmio-fuse step 2a: the
  instance books itself through its static host, `RegisterHost::after(slot, Effects)`: whether the instant has
  output values, the key of the slot's earliest `Timer`; was `Slot::effects` with the exit request, removed by
  A-core-boundary); the agenda ignores an
  unchanged key; an access whose policy raised no warning adds none (as built; with the register-policy layer,
  2026-10-27, policy warnings never pass the instance). A replaced field still differs from what
  the framework holds and is reconciled, so the guarantee above is unchanged (`tests/usart_traffic.rs` of
  `sim-board-stm32u585` splits USART traffic into fine slices and compares the whole state).
  With A-model-reinit (human 2026-10-26/27) the input part goes: no input is compared after a handler, only the
  `sys` reinit request is tested (review: `restore_inputs` ~92 Ir → ~3 Ir per non-pure access); the timer part
  stays.
- **Pure reads (A-handler-requests, option B of the same review, decided 2026-10-21, human):** a read the
  register DSL serves from a `&self` read method or plain storage without read actions is answered by
  `MappedMemory::read_pure` (`&M`): it cannot change the model, so `Instance::read` skips the
  reconciliation and the machine skips its bookkeeping after the handler (`Book::after`). `Book::touch` only marks
  the slot *seen* (the first-handler debug check, the handler time); it does not touch the slot, so a run of pure
  reads ends without an instant when nothing else is touched or due, and `now` still advances (A-lazy-reconcile §1).

## Signal path (decided 2026-10-18, option E; work item A-signal-path, before A-machine)
- Per output, one typed buffer in the output's value type: an event output's `Output` field (`emit` appends to it
  directly), a state output's framework-side `StateBuffer` (order across outputs: see "Delivery order" above).
- Per wire, the builder generates a typed delivery step (it knows sender, receiver and kind at `wire`): it hands
  the receiver's typed handler a reference to the value in the sender's buffer. Fan-out shares the value, no copy.
- State outputs: per output a typed buffer with the last delivered value; changes detected by comparing in the
  real type.
- **Net change per instant (decided 2026-10-18):** a state output changed several times within one simulated
  instant delivers only its final value, and only if it differs from the last delivered value (a zero-duration
  high/low never exists on silicon; receivers see results, not handler statement order). Intended pulses use an
  event kind (`Strobe`, every occurrence delivered in order, never merged) or a real duration (schedule the
  release at a later time). Coding guideline: levels → state kinds, occurrences → event kinds. No debug warning
  for a state output returning to its last delivered value within one instant (dropped 2026-10-19: state outputs
  are computed from state by `#[output]` methods and cannot be set, so a deliberate pulse on a state kind cannot
  be expressed).
- Buffers are cleared after the delivery phase and keep their capacity: no allocation in the run loop, no
  encoding, no `Any`/downcast per value, no `unsafe`, no size limit on values.
- One `dyn` call per delivery into the target slot remains (runtime-built machine).
- Implementation (A-signal-path, revised in A-model-fields and A-model-seams; crate `sim-periph`): the
  crate-private `Signals<M>` of an `Instance` keeps one `StateBuffer<K>` per `#[output]` method
  (`__private::Model::StateOutputs`, generated) and the delivery list (`Signal { port, pos }`, positions in the
  output's buffer), reached by the instance's operations only. Only touched slots collect (A-lazy-reconcile §1,
  slot order kept). Collecting evaluates the `#[output]` methods of *consumed* state outputs only (wired to an input
  or net, or driving a clock line; fixed after build through `Instance::consume`, §2); an event output that emitted is
  always recorded and cleared at `end_instant` but listed for delivery only when consumed, and an unconsumed output
  never ends a block. A state output holds at most one pending value per instant (dropped again when it returns
  to the last delivered value, compared in the real type) and keeps its last delivered value across the commit;
  `end_instant` also empties the `Output` fields ("Instant semantics and nets", implementation). The test
  harness treats each handler call as one instant unless `same_instant` groups several. `Wire<S, R, K>` is the typed delivery step: `deliver(value, &mut
  Instance<R>, env)` hands `&K::Delivered` (`Instance::value` of the sender, or a clock line's time base) to
  the target carried by `InputPort<R, K>` (a state or clock input's field set plus its reaction on a change, an
  event input's method; by-value methods of `Copy` kinds get a copy). The machine boxes the step behind its one `dyn` call per delivery. A wire from a model to itself cannot borrow the
  sender's buffer while the receiver's handler runs; the machine handles it (A-machine). Zero allocation
  (outputs, timers, warnings): `crates/sim-periph/tests/signal_path.rs`.
- Rejected: boxing (allocates), fixed-width encoding (16-byte limit, encode/decode), arena queue (`unsafe` via
  `bumpalo`), compile-time generated machine (compile time, no board files/bindings, type gymnastics) —
  revisit the last only if P0 profiling of S3 shows signal delivery > 10 % of host time.

## Invariants not enforced by types
- A due agenda entry of a slot has a due timer (`debug_assert!` in `System`, where the entry is run). Reason: the
  agenda is a priority index over the timers the models own, derived in one framework place (`Book::after`); an index
  over another structure's values cannot be a type, and a miss would livelock the instant until the round limit. The
  check reads a bool the dispatch computes anyway (no cost). (Debug-checks sweep 2026-10-28, #19.)
