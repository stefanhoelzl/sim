# Model API: models declare, the framework's timelines evaluate, the framework owns time

Status: draft after review rounds 1 to 3 and the framework-core spike with its follow-up (spikes/core.md), not
agreed; its mechanisms are built and measured on the bench board.
Rework item 3 of guideline-check.md, after the human's review (R33 to R41) and the walk of every peripheral
(session scratchpad spikes/walk-model-api.md). Public API: the human reads it word for word before agreeing.
Built on dependencies.md, advance.md, now.md, and legacy's `sim_periph::time` and
planned `transfers.md` (reused, R38 Q8).

## Why
Peripherals are fast and lazy by default, so that an author can't write a model that isn't (R36). Model code never
sees a time or the current value of anything that changes with time: time behavior lives only in timelines, whose
changes the framework knows, so the framework works only when someone observes a result. Data a model receives
(a register write, a stream item, a word a transfer read) is data, not time, and model code may branch on it.

Most model code is written by agents (R33): one way to do each thing, plain Rust, no syntax for particular
peripherals, and mistakes that don't compile.

## The picture
```text
 model code (agents, per peripheral)        framework (sim-periph and the machine)
 ───────────────────────────────────        ──────────────────────────────────────
 state: fields, timeline fields, inputs     the operation record: instant, read and write masks
 views (&self): #[read], outputs            timelines: running counts (Val, Lin, Per), Counter, crossings,
   return a value or a Timeline               combinators; the only code that evaluates time
 handlers (&mut self):                      advance: triggers, deliveries, the agenda
   #[write], #[read_effect], #[when]        serving: inline or a constant until its end
 transfers (BusMaster): a declared view     the transfer runner
```

## Roles
A model implements the role traits its hardware has (R34); a model with ports only (an off-chip sensor, a UART
partner) implements none. The set is closed, with its reason: these are the ways a component meets the bus and the
instruction stream on any SoC; what a model does inside a role is open.

| Role | Means | The model supplies | The framework gives it |
|---|---|---|---|
| `MemoryMapped` | answers bus accesses at its windows | its register description (from the SVD, through the framework's register-description type), views, and handlers | the access path, serving, write handling |
| `Memory` | content is bytes (SRAM, flash, a window, a peripheral's own RAM such as FDCAN message RAM or USB packet memory) | size, access rules, aliases; a peripheral's own RAM is a `Memory` window of the model, which its handlers reach through a `Window` member whose reads and writes are recorded per page, like code pages | the RAM fast path, code pages, page flags per memory page (on every alias) |
| `BusMaster` | moves data on its own (DMA) | transfers (below) | the transfer runner |
| `MemoryAccessStage` | checks, delays, or transforms accesses on a route (a security filter, ICACHE, flash wait states, an address remap such as a flash MMU, MEMRMP, or an XIP window, a data transform such as OTFDEC decryption) | its configuration as fields, its answer (below), its address mapping and data transform as fields | a place on the route; access resolution bakes its configuration, mapping, and transform, and units and transfer targets register on them (pipeline.md P3) |
| `Core` | executes instructions | below | the pipeline, the `CycleBudget` (now.md), the agenda |

### The `Core` role
A core supplies (R38 Q5): its front end (guest bytes to IR, one per ISA); its guest-state layout (the frame layout
the backend and the runtime share, with which registers may be pinned); the key its translation depends on (mode,
ITSTATE, privilege, security state); its cost table; its fault payload as an associated type (an Arm `FaultStatus`,
a RISC-V cause and `mtval`), with the mapping from the framework's bus error (which any target or stage, such as
GTZC, a Nordic SPU, or an ESP32-C3 PMS, can answer); its own protection units (MPU, SAU, PMP) as stages on its path;
its reset entry, its debug register description, and its semihosting trap (Arm `BKPT 0xAB`, RISC-V `ebreak` with
the semihosting sequence); and its exception model, including what that model needs synchronously within one step:
on Arm the NVIC and SCB (legacy's reason: the exception pseudocode reads and writes their state several times within
one step, FAILED_APPROACHES.md "A-core-scs-split"), on RISC-V the core-local CLINT or CLIC. Interrupt lines are
inputs of the core. An external controller that only presents a level (a RISC-V PLIC) is an ordinary model. The
instant of any instruction (not only of an access, for RISC-V `rdcycle`) is the IR's time op (pipeline.md).
The core is exempt from R36 as a named exception (R40 item 13): it isn't lazy by nature, its masks are its own state,
and it reads its line levels at instruction boundaries. Exception entry and return are Rust pseudocode run inside the run (irq spike), compiled only if the interrupt target
needs it.

## State
A model's state is its `Model` struct, and `#[model]` accepts exactly these kinds of member, and parts made of them
(a part is a struct of members indexed by the part's type, laid out struct-of-arrays):
- **a field** (`Field<T>`): plain data. Read `*self.x`, write `*self.x = v` or through a method; the operation record
  sees both (dependencies.md). Its type is plain snapshot data (`#[model]` checks the bound), so no member holds a
  pointer.
- **a storage register** (`StoreReg<R>`, `R` from the register description): the packed guest word; `get(field)`
  and `set(field, v)` per typed field; the generated store applies the SVD access types (read-only bits kept, W1C
  bits cleared) and a register lock the description declares; a handler on the same register runs after the store.
- **a count type** as a member (`Counter`, `EdgeCount`, `Elapsed`, `Fifo<T, N>`, the other count types below): the
  type itself is the
  member; model code never reads its value, it passes it to views and changes it with its operations. A plain value
  becomes a timeline with `Timeline::from(v)`.
- **an input** (`In<T>`), read-only: what a producer's output delivered, as a `Timeline<T>` (advance.md); an array of
  inputs (GPDMA's request lines) is `In<[T; N]>`, indexed per part. A clock is an input.
- **a window** (`Window`): a `Memory` model's own RAM (FDCAN message RAM, USB packet memory). Handlers read and write
  it through methods that record per page; while the model has a pending trigger whose may-read or may-write set,
  or a registered view or crossing, holds the window, its pages are flagged off the CPU's fast path as a transfer's
  pages are, so a CPU access advances
  the model first.
- **a port** of the model's own: an output view's slot, a stream.

Which piece of state is which:
- **Discrete hardware state a handler decides on is a field** (R37 H-A): a channel's `EN` cleared at the block end,
  `PLL1RDY`, `BSY`, `CEN` in one-pulse mode. A `#[when]` handler sets it at its crossing; a read at that instant sees
  it (advance.md "Order within one instant").
- **A decision against a running count is an operation of the count's timeline**, with reached-or-past semantics: a
  timeout threshold written behind the count, a watchdog window.
- **Configuration that compiled code bakes is a field**, never a timeline: a compiled unit has no expiry. A
  configuration that lands later is a field set by a `#[when]` handler; the unit is capped at that trigger
  (advance.md "Configuration that compiled code baked").

Registers come from the register description: `Cr1`, `Isr` with typed fields and enums (`C-BITFLAG`); model code uses
them, never raw masks. A register whose fields are storage is a `StoreReg`: it keeps the packed guest word, so
generated code stores and loads it inline, with one id per register field, so a view's read set is exact to the
field; its typed `get` and `set` and the generated store record only the fields whose bits changed (dependencies.md).
A part (a DMA channel, a timer's capture channel) is a struct of fields that `#[model]` lays out struct-of-arrays and
indexes by the part's index type (`self.ch[c].en`).

## Two sources of change
A register value changes for one of two reasons, and each has one mechanism (human, R43):

| Source | Examples | Mechanism |
|---|---|---|
| discrete changes of state | a write, a pop, a frame finishing, an item arriving, a PLL locking | plain fields; dependency tracking (dependencies.md); `#[when]` triggers for the deferred ones, whose handlers write fields at their instant; a served value ends at its horizon |
| a running count, and what derives from it | TIM `CNT`, SysTick CVR, wraps of a counter since a mark, a compare level, a FIFO's drain count while it sends on its own | timelines |

State is plain; only counts move with time. A timeline never predicts a discrete change: a `TDR` write that fills a
FIFO, or an arrival from another model, ends what was derived from the old state through dependency tracking and the
horizon, never through a timeline.

## Timelines: running counts, evaluated only by the framework
`Timeline<T>` is a running count, or a value derived from one. Its forms are a closed set with one reason: all
evaluation of time is in one reviewed place, which is where laziness is enforced (R36, R40 item 1). The arithmetic
reuses legacy's `sim_periph::time` and `Ratio` (reuse.md):

| Form | For | Served |
|---|---|---|
| `Val` | a plain value, or a value derived from a count until its next change (wraps since a mark, a compare level) | inline as a constant, until its end or its next change |
| `Lin` (up or down, exact prescale on the `Ratio` grid, wrap, width mask, overlay bits) | CNT, CVR, CYCCNT, SSR, one channel's BNDT | inline |
| `Per` (periodic) | a PWM output, a pulse train delivered to another model | as `Val` per edge where read; consumers derive from it (`EdgeCount`, a capture) |

The count types and their operations, each a plain-data struct whose evaluation is private to the framework (a sealed
trait; peripheral crates can't implement or call it):
- `Counter` (up, down, center-aligned, prescaler, reload, repetition, preload at the update, one-pulse, gate), built
  on its clock input (`Counter::on(&self.kclk)`); operations `restart_from(v)`, `preload_reload(v)`, `stop()`,
  `start()`, `mark() -> Mark`, `capture() -> Captured<u32>`; views `count()`, `wraps_since(mark)`,
  `compare_level(ccr)`, and the crossings `reaching(v)`, `reached(v)`;
- `EdgeCount`, built on an input that carries a `Per` timeline (`EdgeCount::over(&self.tim2_trgo)`): `restart_from(v)`,
  `mark()`; views `count()`, `rose_since(mark)` (EXTI `RPR` without a handler per edge), `reaching(v)` (TIM external
  clock, ITR chaining);
- `Elapsed`, cycles of a clock since a mark against a threshold, reached-or-past: `restart()`, `set_threshold(v)`;
  views `reached()`, `remaining()` (USART `IDLE` and `RTO`, watchdog windows);
- `Fifo<T, N>`: plain contents (a discrete state like any field) and, while it sends on its own, a drain count
  (frames sent at the baud rate since the last write): `push(v)`, `pop()`, `flush()`; views `level()`, `is_empty()`,
  `is_full()`, `pop_has_effect()`, which derive from the drain count while it drains and are plain otherwise; a push
  into a full FIFO drops the item and sets its overrun field;
- `Sampler`, periodic samples of an input (a count of sample periods): `start(period)`, `stop()`; views `latest()`,
  `overrun()` (ADC continuous conversion);
- `Captured<T>`: from `capture()`, a value a view can return but model code can't read (TIM input capture);
- crossings, the arguments of `#[when]`: `reaching`, `reached`, `later_of`, `rises()`, `falls()`, `changes()` of an
  input, `item()` of a stream, and `clk.after(&mark, n)` (n cycles of a clock after a mark a handler stored).

Everything that isn't a count is a field: a ready flag after a lock time is a field a trigger at
`clk.after(&mark, n)` sets; a drive that lands one cycle after its write is a field a trigger sets one cycle later;
software setting a flag is a field write.

Representation (core spike, spikes/core.md): `Timeline<T>` is one `Copy` enum of 56 bytes, `Val` (the value, its
end, its next value), `Lin`, and `Per`, private behind an opaque struct (`C-STRUCT-PRIVATE`), with no allocation.
Combinators on `Timeline<bool>` short-circuit: `a.and(|| b)` and `a.or(|| b)` run the right side inside the view, so
its reads are recorded and it runs only while `a` doesn't decide the value (a line whose enable is off doesn't
depend on the FIFO; this halved D in the core spike). `map` and `zip` take the handed value, and values the view
copied into the closure, never model state (R40 item 6); a timeline with such a closure is served as a constant until
its next change.

Every operation that changes a count returns nothing about time (a `Mark`, a `Captured`, or `()`), so no operation
hands model code a current value. Operations anchor at the operation's instant, which the framework holds in the
operation record; model code passes no instant and holds none. Counts anchor in their clock's cycles, and a view that
returns one reads its clock input, so a rate change of the clock (an input delivery) expires it.

A peripheral-specific timeline (an RTC calendar, the progress of DMA channels under arbitration) is a plain struct in
the peripheral crate that composes the framework's counts; it never evaluates. A behavior the counts can't compose
becomes a new framework form, reviewed hard, with a brute-force oracle that steps its clock tick by tick against its
closed form (facts/lessons.md).

## Views: timeless
A view is a `&self` method bound to a readable register by attribute (`#[read(ISR)]`) or to an output (`#[output]`).
It gets no instant. It returns the register's struct, generated from the register description with one typed field
per SVD field, when nothing in it derives from a count; or a `Timeline` of that struct when something does.

```rust
#[read(ISR)]
fn isr(&self) -> Isr {                                   // plain: every bit is a discrete state
    Isr { rxfne: !self.rx_fifo.is_empty(), tc: self.tx.is_idle(), txfnf: !self.tx_fifo.is_full(),
          ..self.isr_store.get() }                       // the remaining fields: storage, reserved read 0
}
#[read(SR)]
fn sr(&self) -> Timeline<Sr> {                           // UIF derives from the counter's wraps
    let base = self.sr_store.get();
    self.counter.wraps_since(*self.uif_mark).map(move |uif| Sr { uif, ..base })
}
#[read(CNT)]
fn cnt(&self) -> Timeline<u32> { self.counter.count() }  // Lin: served inline
```

- Rust makes a struct complete: every field is set, or comes from `..base`, the register's storage fields from its
  `StoreReg` (reserved fields read 0). An agent can't leave a flag out by accident.
- A plain result is served as a constant until its horizon (dependencies.md) or a notified field; a timeline result
  until its end, its next change, or a notified field, and a `Lin` is computed inline between changes (pipeline.md
  P3). Past that, the view runs again (S-2b). No model writes an expiry.
- `Timeline<T>` is one type, so a view may return different forms in different modes.
- A view is pure: a debugger peek runs it with no effect (O9; ST-Q5, R38 Q7).

## Handlers
A handler is a `&mut self` method with one of three causes, each with an explicit signature:

```rust
#[write(SR)] fn write_sr(&mut self, w: Write<Sr>) {          // rc_w0: writing 0 to UIF clears it
    if !w.value().uif { *self.uif_mark = self.counter.mark(); }      // UIF: wraps since this mark
}
#[write(CNT)] fn write_cnt(&mut self, w: Write<u32>) { self.counter.restart_from(w.value()); }

#[read_effect(RDR, active = self.rx_fifo.pop_has_effect())]   // the effect exists while this is true
fn pop(&mut self) { self.rx_fifo.pop(); }                       // `Read<Rdr>` only where the access matters

#[when(self.rx_line.item())]                                    // a stream item: data, not time
fn rx_symbol(&mut self, item: UartRx) { self.rx_fifo.push(item.data()); }

#[when(for c in Channel: self.ch[c].block_end())]               // one trigger per channel
fn block_done(&mut self, c: Channel, link: Link) { *self.ch[c].en = !link.is_last(); }   // `Link`: the next descriptor's words
```

- `Write<R>` and `Read<R>` carry the access: the typed value, size, lanes, attributes, and master; reading an attribute
  is data.
- `#[read_effect]`'s `active` is a `Timeline<bool>`, so the served value ends where the effect turns on (SysTick
  `CSR` is served inline while COUNTFLAG is 0). A firmware or DMA read runs the effect after the view; a peek never.
- `#[when]` takes a `Crossing`, a one-shot type (R38 Q2): it rises at most once until state the model writes moves it.
  A periodic timeline gives no crossing directly; recurring time behavior is a timeline (a PWM pin is
  `compare_level`, CC1IF is `wraps_since` a mark or a compare level since a mark), never a handler per period. A handler that re-arms its own
  crossing one period later is visible (it writes its own mark), and review rejects it unless each occurrence is
  data-driven work (a frame, a beat, a conversion).
- `#[when(for c in I: ..)]` declares one trigger per index; the handler gets the index.
- At one instant, the order is advance.md's: a read sees what is due at its instant; a write comes before it.

## Ports
- **An output** is a view (`#[output]`, indexed with `#[output(for c in Channel)]`): timeless, a value or a timeline.
  An output that is a register field is declared on the field and delivered from the write mask, with no view (core
  spike follow-up), but only where the output's level is the field's value. A U585 GPIO pin follows `ODR` only in
  output mode; in alternate-function, input, or open-drain mode its level is a view (about 125 Ir per changed pin,
  measured), so R41's E target holds for pins in output mode. The declaration names the mode field that selects
  it (`#[output(field = odr.pin(n), while = moder.pin(n).is_output())]`): writing the mode field notifies the output,
  and the framework switches between the field form and the view; the drive lands one cycle after the write
  (a field a trigger sets one cycle after the write, GPIO-042). A required test and design item of the GPIO feature (R42), with E measured on a port with
  modes.
- **An input** (`In<T>`) holds what the producer delivered, with its visible delay declared on the input (the same
  instant for a wire, one receiver cycle for a synchronized pin). A consumer reads it in views and handlers and
  triggers on it (`#[when(self.line.rises())]`).
- **A stream** carries items with data (a USART symbol): an output stream `self.tx.send(item)` in a handler, an
  input stream `#[when(self.rx.item())]`, items of one instant in order (R38 Q4), at most 8 per operation
  (advance.md). A DMA acknowledge is not an item: it is a mark the transfer runner sets on the request timeline, also
  when the requester isn't the transfer's target (GPDMA writing GPIO for a TIM request; R40 item 12).
- **A clock** is an input that offers timelines in its cycles (`self.kclk.after(&mark, n)`), never a number.
- The interface types of legacy `sim-iface` (pin, UART) are reshaped (R40 item 4, reuse.md).
- The `Deref` of `Field` and `In` are named cases of `C-DEREF` (a read of a recorded value), as legacy's `State<T>` was.

## Transfers: a bus master's data movement
A `BusMaster` never accesses the bus itself. It declares, per channel, the transfer that runs now, as a timeless view:
source and destination, beats and widths, increments, pacing (a request input, which the runner reads; it isn't
interest, so pacing costs no run end), the link that follows, and the crossing at which the transfer stops
(`until`, for a suspend at the next slot). The framework's runner executes the beats inside the master's `advance`,
through the same access resolution as the core's (pipeline.md P3: bulk or per beat, the target resolved once per
block, are its inputs), and the master's progress is a timeline the runner keeps (the beats done, per channel); the
master's handlers are `#[when]` on it (`block_end(c, link)`, which gets the next descriptor's words as data, and
`half`), and its served words end at the master's earliest predicted block end, else its next beat. The runner's
state (the free slot, round robin, acknowledges, starts) lives in the master, so it is in the snapshot, and it is
stepped per grant from the master's declared policy (priority classes, weights), O(1) per grant.

Built and measured in the framework-core spike (spikes/core.md; one hash against the eager reference and per-beat
runs):
- **Requests:** an edge request (a counter) is read by the runner; its acknowledge is the runner's count mark, moved
  to the requests at the channel's start (R40 item 12). A level request (a FIFO not empty) runs a beat while the level
  is up, and the beat's pop is the handshake. A counter-paced beat ends no run (0.03 run ends per beat).
- **Prediction:** one channel on the bus with free or periodic pacing gives its last beat in closed form, so a block
  end with its interrupt on costs one run end per block, not per beat. A level-paced channel with its interrupt on
  still ends a run per beat (no prediction for a level request).
- **Target advancing:** an access to a model that a transfer is aimed at advances the master first.
- **Page flags:** the SRAM pages of active transfers, applied between runs; a change ends the run (DMA spike: page
  flags by default, the agenda per step only if real firmware shows the losing cases).
- **Bulk:** a lone free channel from SRAM to SRAM runs every beat due in one loop, with no operation per beat (H mem
  37.5 k per 1 024-word block); the oracle is per-beat runs with a reach counter.
- H periph: 4.1 k per beat after the follow-up (reported against 250, the DMA feature's target); exception
  stacking into a transfer's page doesn't advance the master yet (to build).

The transfer view also has to express what the spikes' one-word step couldn't:
width conversion and packing, the channel FIFO, the linked-list port's grants, 2D addressing, and descriptor rings
with an owner bit and status write-back (the ESP32-C3 GDMA, an Ethernet MAC); legacy's `Slots` and `buffered()` are
the starting point.

## Memory access stages
A stage answers an access in one of four ways: pass it on (with a latency in its clock's cycles, or a crossing such as
`self.busy.done()` that the framework converts into `CycleBudget::stall_until(CycleAt)`); refuse it; answer
read-as-zero and write-ignored with an event on one of its outputs (GTZC, targets.md O7); or transform its address or
data. A refusal is the framework's bus error, opaque except for the identity of the stage that refused, which the
core maps to its fault payload (a core's own stages, its MPU, SAU, or PMP, answer in the core's payload directly);
a refused transfer beat goes to its master's progress as an error (a channel's transfer-error flag). A cache is an
inline stage with IR, and its tag state is framework-owned snapshot data. Costs settle with the FLASH and ICACHE
features (R40 item 10).

## Storage words
A register word whose write only stores is a `StoreReg`. Generated code reads it from the packed word with a read
cap, and stores into it inline while its store expiry holds (pipeline.md P3, dependencies.md): the expiry is 0 while
a view depends on one of its fields or a transfer is aimed at it, else the earliest pending trigger whose may-read or
may-write set holds one of its fields, and the end of an input such a trigger reads; otherwise the write is a call. The macro and the backend share one model layout type, with a contract test, and model storage never moves
(a slot arena; a restore writes in place). No Rust reference to a model is alive while native code runs.

## Required tests and design items of the features (R42)
The review rounds' open findings, each a required test or design item of the feature that first needs it; the
feature's plan cites it, and its review checks it.

| Item | Feature | What the feature settles and tests |
|---|---|---|
| a timeline form's bindings: each form is built from the input or clock it reads (`Counter::on(&self.kclk)`, `EdgeCount::over(&self.pin)`), in that clock's units | CoreMark milestone (the framework) | a compile test that a form can't be built without its source; the brute-force oracle per form |
| a register that mixes storage and computed fields (SysTick `CSR`: `ENABLE` and `TICKINT` stored, `COUNTFLAG` computed) | NVIC and SysTick | a `StoreReg` for the stored fields and a `#[read]` view that reads them and the computed one; served inline while COUNTFLAG is 0 |
| interest per architecture (`interest-sound`) | NVIC and SysTick | the cases of dependencies.md: a pulse on a disabled line, ICPR with the line high, WFE with SEVONPEND; the hub row at most 600 |
| field outputs by pin mode | GPIO | the `while =` switch; E on a port with modes; the drive one cycle late |
| input capture of a periodic input (TIM `CCRx` from a PWM or pulse train) without a handler per edge | TIM | a capture form `counter.capture_at(input.rises())`, overcapture (`CCxOF`, a second rise before the read), the input prescaler (`ICPSC`, every n-th edge through `EdgeCount`), and the filter (`ICF`, a minimum pulse width on the input timeline), each with its oracle |
| a DMA-fed transmitter reaching the host | USART, GPDMA | the host key from the producer's pending work, the master's next beat included |
| a refused transfer beat | GPDMA | the channel's transfer-error crossing raised by the runner; `DTEF` and the stop at the failing beat |
| transfers with stream endpoints and descriptor rings | GPDMA (and any later DMA) | the transfer view's endpoints and the owner-bit ring |
| a model's own RAM (`Window`) | the first model with one | page flags for triggers, views, and crossings that read the window |
| memory access stages' cost | FLASH, ICACHE | R40 item 10's spikes |

## Warnings
A model reports warnings (R37), not through a context; how is open: a return value of the handler, or an output
stream of the model.

## Mechanisms
| Concept | Mechanism | Replaces |
|---|---|---|
| state | fields, timeline fields, inputs, ports in the model struct | legacy cells, `State<T>`, `Stamp`, `Each` |
| time in models | framework timelines anchored in clock cycles, evaluated only by the framework; the operation's instant in the operation record | legacy timelines with instants in model code, `fx.value`; the `Now` token and the rebase of earlier drafts |
| reading a register | a timeless `#[read]` view | legacy read methods, accessors, read actions |
| a read effect | `#[read_effect]` with its `active` timeline | read actions deciding themselves |
| deferred work | `#[when]` on a one-shot crossing, indexed where needed (advance.md) | scheduled events, `plan`, `cancel`, posted effects |
| data between models | outputs delivered to inputs; streams for items | value outputs and stream outputs of legacy, sampled and pushed inputs of earlier drafts |
| a master's data movement | transfers, run by the framework inside the master's advance | DMA beats as events, bus access from model code |
| dependencies | the operation record's masks (dependencies.md) | static declarations, legacy tracking |

## Types
| Invariant | Type |
|---|---|
| model code never sees a time | no type in model code holds an instant or a cycle count (the core is the named exception, R40 item 13: it runs every instruction and reads its line levels and masks at boundaries in its Rust pseudocode); timelines are opaque; clocks offer timelines |
| only the framework evaluates | a sealed trait; its methods are reachable only through `sim_periph::__private`, which only framework crates name (gate statement 8) |
| no operation returns a current value | count operations return a `Mark`, a `Captured`, or `()` |
| views are timeless and pure | `&self`, no access to the operation record's instant |
| a trigger can't recur by itself | `#[when]` takes `Crossing`; periodic timelines don't produce one |
| a member is recorded | `#[model]` accepts only the member kinds of "State" (dependencies.md "Types") |
| state holds no pointers | every member's inner type implements the framework's snapshot-data trait |
| storage generated code writes doesn't move | the slot arena; one layout type with a contract test |

## Invariants not enforced by types
- **`next-change-lower-bound`:** a timeline's reported next change is never later than its real one. Why no type: a
  numeric property of each form. Exit: none. Tests: each form's brute-force oracle.
- **`inline-equals-evaluation`:** a form's inline IR computes what its interpreter evaluation computes. Why no type:
  two implementations by nature. Exit: none. Tests: the engine oracle (every configuration equals `compile_first()`)
  and a per-form property test.
- **`advance-idempotent`:** `advance(t1); advance(t2) == advance(t2)`. Why no type: a property of the whole run.
  Tests: a property test over random t1 and models; split runs at 1-cycle slices.
- **`masks-complete`:** dependencies.md.
- **`unit-retired-after-run`:** a compiled unit's memory is freed only when no run is inside it. Why no type: native
  code is outside the borrow checker. Tests: invalidation inside a running unit, under AddressSanitizer.

## Hot paths named for the allocation test
A field's OR, the end of an operation, a view run and its registration diff, a delivery, a trigger's move, `advance`,
the agenda update, `lower_deadline`, a transfer step (coding guidelines "Runtime hygiene").

## Costs (measured in the framework-core spike and its follow-up, spikes/core.md)
A 38, B 44, C hit 18.5 and the first read after a W1C about 208 per access, D 341 (target 350, R41), E 161 unconnected and
about 85 per changed connected pin (target 175 plus 85 per pin, R41), E' about 5 Ir over a RAM store, a hub write 584 with interest on (fail 600, R42)
at 16 changed fields, width flat (1 552 Ir at 2 and at 16 channels), interrupts T 4.5 k and C 5.4 k (fail
7 k), CoreMark -0.04 %, no framework allocation in steady state; one hash in 22 configurations, the eager reference
among them, and 37 spec self-checks.

## Open
- How a model reports a warning.
- Memory access stages: with the FLASH and ICACHE features.
- The `#[model]` macro's exact surface, reset kinds (legacy's `#[survives]` is the starting point), and snapshots of
  the framework's per-model state: written with the spike.
