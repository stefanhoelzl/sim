# Time: timelines, clocks, and counters

A peripheral model never moves time forward and never schedules anything. It describes how values change over
time as timelines, and the framework answers reads, triggers actions, and samples inputs from them. This page is
for authors of peripheral models: it covers `Instant` and `SimDuration`, the `Timeline` and `Seek` traits,
clocks, counters, anchor continuity with `#[continuous]`, triggers on timelines, stamps, values in actions,
latches, steps, and a model's own timeline. The examples come from the reset and clock controller (RCC), the timers
(TIM), and the system timer (SysTick).

## Before you start
- [Model](model.md): cells (`State<T>`), views (`&self`), actions (`&mut self`), and `fx: &mut Effects`.
- [Ports](ports.md): `Polled<T>` and `Sampled<T>` inputs, value outputs, and `#[on(input)]`.
- [Testing](testing.md): driving a model with clocks and timelines in a harness.

## Instants and time spans
- `Instant` is a point in simulated time: a count of the root clock `Clock::root()`, a `u64` at 1 ps per count
  (about 213 days). `Instant::ZERO` is the start of the machine. A model never reads the current instant: an
  action records it in a `Stamp` cell ([Stamps](#stamps)) and asks a timeline for its value now with
  `fx.value(&timeline)` ([Values in actions](#values-in-actions)).
- `SimDuration` is a span in physical units (seconds, milliseconds, microseconds, nanoseconds).
- Arithmetic is exact: `Instant + SimDuration` and `Instant - SimDuration` give an `Instant`, and
  `Instant - Instant` gives a `SimDuration`: a conversion ends at `start + conversion`. Past the range, the
  operators saturate: a sum past `Instant::MAX` is `Instant::MAX`, an instant that never comes, and a difference
  below zero is `Instant::ZERO` or `SimDuration::ZERO`. `checked_add` and `checked_sub` return `None` there.

## Timelines
A timeline is a value over time. The framework asks it two questions:

```rust
# use sim_periph::Instant;
pub trait Timeline {
    type Value: PartialEq + Clone;
    /// The value at instant `t`.
    fn value_at(&self, t: Instant) -> Self::Value;
    /// The first instant after `t` at which the value may change; the value is constant before it. `None` when it
    /// never changes after `t`.
    fn next_change(&self, t: Instant) -> Option<Instant>;
}
```

A timeline may report a change at which its value stays the same. The framework compares the values before it
fires a trigger or delivers an output, so such a change costs one evaluation and changes no result, and an expiry
taken from it comes early, never late.

A view whose value depends on time returns `impl Timeline<Value = V>`. Views never read time themselves: a view
describes the whole timeline from the cells, and the framework evaluates it at the instant it needs. A read view of
a field or a register may return a timeline besides `V` ([model](model.md#read-and-write-methods)). It serves reads
without a model call until `next_change`, from the register image: inline at a constant address, by the access
path's handler at a run-time address. A counter register thus costs a formula, not a model call:
`#[read(CNT.CNT)] fn cnt_register(&self) -> Anchored<Counter> { self.cnt() }`.

Two combinators build a timeline from others:
- `t.map(|v| ..)`: the value of `t` passed through the closure; it changes at most where `t` changes, and it reports
  every change of `t`, also one the closure maps to the same value.
- `a.zip(b)`: the pair of both values; its next change is the earlier of the two.

```rust
# macro_rules! tim_regs {
#     (@model { $($args:tt)* } { $($module:tt)* }) => {
#         ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
#             DIER @ 0x0C reset 0x0 { UIE @ 0 rw; }
#             SR @ 0x10 reset 0x0 { UIF @ 0 rw; }
#         } }
#     };
# }
# #[sim_regs_macro::model(regs = tim_regs)]
# mod tim {
#     use sim_periph::time::{Latch, Stamp, Timeline, TimelineExt, Wraps};
#     use sim_periph::{Anchored, Clock, Counter, Level, Polled};
#     pub struct Tim {}
#     struct Model {
#         pub ker_ck: Polled<Clock>,
#         uif_cleared: Stamp,
#     }
#     impl Model {
#         #[continuous]
#         fn cnt(&self) -> Counter { Counter::on(*self.ker_ck) }
#         #[continuous]
#         fn uif_flag(&self) -> Latch<Wraps> { Latch::since(self.cnt().wraps(), &self.uif_cleared) }
#         #[read(SR.UIF)]
#         fn uif(&self) -> Anchored<Latch<Wraps>> { self.uif_flag() }
pub fn irq(&self) -> impl Timeline<Value = Level> {      // TIM: UIF (see Latches) and UIE
    let uie = *self.dier.uie;
    self.sr().uif().map(move |uif| Level::from(uie && uif))
}
#     }
# }
# fn main() {}
```

## Seek timelines and their queries
`Seek` extends `Timeline` for timelines that can find a value ahead of time: the first instant at or after `t` at
which the timeline has `value`.

```rust
# use sim_periph::{Instant, Timeline};
pub trait Seek: Timeline {
    fn seek_from(&self, t: Instant, value: Self::Value) -> Option<Instant>;
}
```

Only `Seek` timelines have the queries. Each query is itself a timeline:

| Query | Changes |
|---|---|
| `reaches(v)` | when the count reaches `v` and when it leaves it (a compare match: `cnt.reaches(ccr)`) |
| `below(v)` | when the count crosses `v` (a pulse-width modulation output: `cnt.below(ccr)`) |
| `wraps()` | at each wrap of a counter (the update event); a down counter wraps from 0 to `top` |

An anchored clock and an anchored counter implement `Seek`
([Anchored clocks and counters](#anchored-clocks-and-counters)). Sampling with `#[sampled(clock = ..)]` takes any
`impl Timeline`.

## Clocks
A clock counts edges. Every clock derives from the root clock `Clock::root()`, which never stops. A clock input
is a `Polled<Clock>` field, or a `Sampled<Clock>` field where the model reacts to a change of the clock
([ports](ports.md#polled-inputs)), and `*self.ker_ck` is the input's anchored clock. A clock output is a `pub fn`
returning `Clock`. `Anchored<Clock>` is `Copy`, a small framework value, so `*self.ker_ck` copies it out of the
input.

| Operation | Meaning |
|---|---|
| `clock.ratio(n, m)` | `n` edges for every `m` edges of `clock` (a phase-locked loop, PLL: x N / M) |
| `clock.divide(n)` | one edge for every `n` edges, `n: u32` (a prescaler) |
| `clock.gate(e)` | edges only while `e` is `ClockEnable::Enabled`; `ClockEnable::from(bit)` converts an enable bit; a gate in front of a prescaler stops the prescaler, a gate behind it only hides its edges |
| `match` over anchored clocks | a mux: the arm selected by the cells is the clock; each arm is an anchored clock ([Anchored clocks and counters](#anchored-clocks-and-counters)) |
| `Clock::counting(&input, predicate)` | one edge for every change of `input` that passes `predicate` over its `Change`; for a stream input, one edge per item |

Composition is exact: the framework keeps the ratio along the chain as a fraction of root counts, so edges that
coincide in hardware coincide in the simulator. A model writes its chain in the hardware's order, because a gate's
place decides where the next edge falls after the gate opens again: in front of a prescaler the period starts
over, behind it the prescaler kept counting. A form holds up to two pairs of a gate and a prescaler after its
ratio; that covers every clock path of the STM32U585, where a third stage sits in another model behind an anchored
input. A longer chain in one expression folds its extra prescaler into the one before the gate, which changes only
the phase across that gate's restart; a `#[continuous]` method between them keeps it exact.

The clock chain of the examples on this page, from the root clock to the counter of TIM2:

```text
 Clock::root()                      root clock: 1 count = 1 ps
   │
   ▼
 divide(62_500)                     HSI16: 16 MHz
   │
   ├──► ratio(N, M) ─► divide(R)    PLL1_R
   │                       │
   ▼                       │
 match SWS ◄───────────────┘        SYSCLK: the mux reads the SWS cell
   │
   ▼
 divide(HPRE), divide(PPRE1)        HCLK, then PCLK1
   │
   ▼
 gate(TIM2EN)                       tim2_ker_ck: RCC's output, TIM2's Polled<Clock> input
   │
   ▼
 gate(CEN)                          CK_PSC: the prescaler's input; TIM2 from here on
   │
   ▼
 divide(PSC + 1)                    CK_CNT: the prescaler's output
   │
   ▼
 Counter::on(..).wrap(ARR)          CNT
```

RCC builds the chain down to `tim2_ker_ck` and offers its clocks as outputs; TIM2 receives `tim2_ker_ck` as a
`Polled<Clock>` input and builds the rest. Each step is one operation of the table; the right column names its clock.
Every clock the `SWS` mux selects is a `#[continuous]` method (`msis` and `hse` too), so each oscillator keeps its
own edges while the mux selects another one, and a switch back lands on them.

```rust
# macro_rules! rcc_regs {
#     (@model { $($args:tt)* } { $($module:tt)* }) => {
#         ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
#             CR @ 0x00 reset 0x0 { MSISON @ 0 rw; HSION @ 8 rw; HSEON @ 16 rw; }
#             CFGR1 @ 0x1C reset 0x0 { SWS @ 2:2 ro values { Msis = 0, Hsi16 = 1, Hse = 2, Pll1 = 3 }; }
#             PLL1CFGR @ 0x28 reset 0x0 { PLL1M @ 8:4 rw; }
#             PLL1DIVR @ 0x34 reset 0x0 { PLL1N @ 0:9 rw; PLL1R @ 24:7 rw; }
#             APB1ENR1 @ 0x9C reset 0x0 { TIM2EN @ 0 rw; }
#         } }
#     };
# }
# #[sim_regs_macro::model(regs = rcc_regs)]
# mod rcc {
#     use sim_periph::{Clock, ClockEnable};
#     type Sws = Cfgr1Sws;
#     pub struct Rcc {}
#     struct Model {}
#     impl Model {
#         #[continuous]
#         fn msis(&self) -> Clock { Clock::root().divide(250_000).gate(ClockEnable::from(*self.cr.msison)) }
#         #[continuous]
#         fn hse(&self) -> Clock { Clock::root().divide(62_500).gate(ClockEnable::from(*self.cr.hseon)) }
#         #[continuous]
#         fn pclk1(&self) -> Clock { self.sysclk().divide(1) }
#     }
impl Model {                                                     // RCC
    #[continuous]
    fn hsi16(&self) -> Clock {
        Clock::root().divide(62_500).gate(ClockEnable::from(*self.cr.hsion))   // 1 THz / 62 500
    }

    #[continuous]
    fn pll1_r(&self) -> Clock {
        let (n, m) = (u64::from(*self.pll1divr.pll1n) + 1, u64::from(*self.pll1cfgr.pll1m) + 1);
        self.hsi16().ratio(n, m).divide(u32::from(*self.pll1divr.pll1r) + 1)
    }

    #[continuous]
    pub fn sysclk(&self) -> Clock {
        let selected = match *self.cfgr1.sws {                   // the status, not SW: see below
            Sws::Hsi16 => self.hsi16(),                          // each arm: an anchored clock
            Sws::Pll1 => self.pll1_r(),
            Sws::Msis => self.msis(),
            Sws::Hse => self.hse(),
        };
        selected.into()
    }

    #[continuous]
    pub fn tim2_ker_ck(&self) -> Clock {
        self.pclk1().gate(ClockEnable::from(*self.apb1enr1.tim2en))
    }
}
# }
# fn main() {}
```

A delay in hardware, such as a mux that switches a few cycles after the write, is a plain cell that the logic
reads. The mux matches on `SWS`, and an action writes `SWS` when the switch completes. A clock that runs on
another model's events is `Clock::counting`<!-- vale Google.Colons = NO -->: TIM's<!-- vale Google.Colons = YES -->
external clock mode 2 counts rising edges of `ETR`, `Clock::counting(&self.etr, |change| change.is_rising())`
with `etr: Sampled<Level>`. The clock keeps the input's identity, not the borrow, and the predicate is a
`fn(Change<T>) -> bool`: a closure that captures nothing.

## Counters
A `Counter` counts the edges of a clock and maps the count through a wrap and a direction:

- `Counter::on(clock)`: counts the edges of `clock`, a `Clock` or an `Anchored<Clock>`.
- `.wrap(top)`, `.direction(d)`: up, the value after `top` is 0; down, the value after 0 is `top`.
- `.width(bits)`: the register's width, 32 without the call. Counting up, a value greater than `top` (a load past the
  auto-reload value) counts on to `2^bits - 1` and then rolls over to 0, as a timer's `CNT` does. The roll-over is no
  wrap: `wraps()` changes only where the count passes `top`.

## Anchored clocks and counters
A `Clock` or `Counter` built by an expression, such as `Clock::root().divide(62_500)`, describes a form: its ratio
to the root clock, its gates, its wrap and direction. It has no count yet, so it composes but isn't a timeline. The
framework anchors it: the accessor of a `#[continuous]` method returns `Anchored<Clock>` or `Anchored<Counter>`, and
`*self.ker_ck` of a clock input is an `Anchored<Clock>`. Only an anchored clock or counter is a `Timeline` and a
`Seek` and has the queries, so every count a model sees continues across every change of its form. An anchored value
is a typed view of its form: it has a `Deref` to `Clock` or `Counter`, and an operation on it starts a new form whose
source is the anchored value, so `self.ker_ck.gate(..)` continues from the input's own edges. An anchored clock converts
into its form with `into()` (`From<Anchored<Clock>> for Clock`), as the mux's `selected.into()` does.
`clock.freq()` gives an anchored clock's current rate as an exact `Freq` (none while the clock stands still), for a
model that needs a rate rather than a count, such as the bit time of a baud rate.

Each `#[continuous]` method `name` gets a generated handle `self.name_mut()`, for actions only, like the `DerefMut` of a
cell. On a counter, `self.cnt_mut().load(v)` sets the value to `v` at the current instant (a `CNT` write, an update
generation, a slave reset). On a clock, `self.ck_cnt_mut().restart()` restarts the phase at the current instant:
the next edge comes a full period later.

TIM2's counter, with the active `ARR` and `PSC` held as cells (the preload registers are the field cells
`self.arr.arr` and `self.psc.psc`):

```rust
# macro_rules! tim_regs {
#     (@model { $($args:tt)* } { $($module:tt)* }) => {
#         ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
#             CR1 @ 0x00 reset 0x0 { CEN @ 0 rw; DIR @ 4 rw; }
#             CNT @ 0x24 reset 0x0 { CNT @ 0:32 rw; }
#         } }
#     };
# }
# #[sim_regs_macro::model(regs = tim_regs)]
# mod tim {
#     use sim_periph::{Clock, ClockEnable, Counter, Direction, FieldWrite, Polled, State};
#     pub struct Tim {}
struct Model {
    pub ker_ck: Polled<Clock>,
    arr_active: State<u32>,      // the shadow registers: cells the logic reads
    psc_active: State<u16>,
}

impl Model {
    #[continuous]
    fn ck_cnt(&self) -> Clock {
        self.ker_ck.gate(ClockEnable::from(*self.cr1.cen)).divide(u32::from(*self.psc_active) + 1)
    }

    #[continuous]
    fn cnt(&self) -> Counter {
        let dir = if *self.cr1.dir { Direction::Down } else { Direction::Up };
        Counter::on(self.ck_cnt()).wrap(*self.arr_active).direction(dir)
    }

    #[write(CNT.CNT)]
    fn write_cnt(&mut self, req: FieldWrite<TimCnt, u32>) {
        self.cnt_mut().load(req.written());
    }
}
# }
# fn main() {}
```

## Anchor continuity with `#[continuous]`
A clock or counter has an anchor: the count and the phase where its current form began. The framework owns
every anchor ([Rules](#rules)). A method that returns a clock, a counter, or a latch ([Latches](#latches)) whose
form changes at run time carries `#[continuous]`:

```text
#[continuous] [pub] fn name(&self[, index: I]) -> R    // R: Continuous; the only parameter is a PortIndex

pub trait Continuous {
    /// What a continuation needs of the value before: for a clock or a counter its anchored value, for a latch
    /// the moment it was set (its instant and its place in that instant), if it was.
    type Carried: Clone + PartialEq + Serialize + DeserializeOwned;
    /// The carried part of `self` at instant `at`.
    fn carried(&self, at: Instant) -> Self::Carried;
    /// The value that continues the value before, whose carried part at `at` is `previous`.
    fn continue_from(self, previous: &Self::Carried, at: Instant) -> Self;
}
```

The framework memoizes the method together with the carried part of its result. When a cell the method read
changes at instant `t`, the framework recomputes it and calls `recomputed.continue_from(&previous, t)`: a recomputed
counter starts from the previous counter's value at `t`, a recomputed clock continues from the previous clock's edge
count and phase, and a recomputed latch keeps every set before the hardware's place at `t`, and the recomputed
source decides a hardware set at `t` itself, from the state after `t`'s accesses. A `PSC` change at the update
event, a write of `CEN`, or a mux switch therefore never makes the count jump, and never loses a flag. `Clock`,
`Counter`, and `Latch` implement `Continuous`. A helper that returns a `Clock` without the attribute is a plain
expression inside the `#[continuous]` method that calls it, built again at each evaluation; a clock a mux selects
is never such a helper, because a helper's edges restart from its form at each switch back.

At the commit of an instant, the continuations apply first, then the loads and restarts: an explicit `load` or `restart`
wins over a continuation in the same instant, and two loads of one counter apply in the order of their actions
([model](model.md#the-order-of-actions-in-one-instant)).

## Triggers on timelines
`#[on(<timeline expr>[, when = <expr>])]` runs an action at each change of a timeline, at the exact instant,
without a synchronizer. The macro wraps the expression into a generated view. The action takes `&mut self` and
optionally `fx` and `change`: `fn name(&mut self, [fx: &mut Effects,] [change: &Change<T>])`.

`when` works as for inputs ([Ports](ports.md)): a `when` that's false without reading `change` leaves the
timeline not watched, and on a `Seek` timeline of a `bool` or `Level` the framework schedules only the changes that
pass. Without `#[on]` a timeline is never watched, so a free-running counter costs nothing per wrap.

TIM's preload: `ARR` and `PSC` take their preload values at the update event. The framework watches the trigger
only while a preload value differs from the active one:

```rust
# macro_rules! tim_regs {
#     (@model { $($args:tt)* } { $($module:tt)* }) => {
#         ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
#             CR1 @ 0x00 reset 0x0 { CEN @ 0 rw; OPM @ 3 rw; ARPE @ 7 rw; }
#             PSC @ 0x28 reset 0x0 { PSC @ 0:16 rw; }
#             ARR @ 0x2C reset 0xFFFF_FFFF { ARR @ 0:32 rw; }
#         } }
#     };
# }
# #[sim_regs_macro::model(regs = tim_regs)]
# mod tim {
#     use sim_periph::{Clock, ClockEnable, Counter, FieldWrite, Polled, State};
#     pub struct Tim {}
#     struct Model {
#         pub ker_ck: Polled<Clock>,
#         #[default(u32::MAX)]
#         arr_active: State<u32>,
#         psc_active: State<u16>,
#     }
#     impl Model {
#         #[continuous]
#         fn ck_cnt(&self) -> Clock {
#             self.ker_ck.gate(ClockEnable::from(*self.cr1.cen)).divide(u32::from(*self.psc_active) + 1)
#         }
#         #[continuous]
#         fn cnt(&self) -> Counter { Counter::on(self.ck_cnt()).wrap(*self.arr_active) }
#[on(self.cnt().wraps(), when = self.preload_pending())]
fn apply_preload(&mut self) {
    *self.arr_active = *self.arr.arr;
    *self.psc_active = *self.psc.psc;
}

fn preload_pending(&self) -> bool {
    *self.arr_active != *self.arr.arr || *self.psc_active != *self.psc.psc
}

#[write(ARR.ARR)]
fn write_arr(&mut self, req: FieldWrite<TimArr, u32>) {
    let value = req.written();
    *self.arr.arr = value;
    if !*self.cr1.arpe {
        *self.arr_active = value;        // without preload: effective at once
    }
}

#[on(self.cnt().wraps(), when = *self.cr1.opm && *self.cr1.cen)]
fn one_pulse_end(&mut self) {
    *self.cr1.cen = false;               // one-pulse mode: the gate closes, and #[continuous] holds the count
}
#     }
# }
# fn main() {}
```

## Stamps
A `Stamp` is a cell that holds the instant of an event: `None` until the first one, then the instant of the last.
Only an action writes it, and the action never sees the instant:

- `stamp.record()`: the event happens at the instant of the running action.
- `stamp.record_after(d)`: the event happens `d` (a `SimDuration`) after the instant of the running action, such
  as the end of a computation that takes a fixed time.
- `stamp.record_after_edges(&clock, n)`: the event happens at the `n`-th edge of the anchored `clock` after the
  instant of the running action, as the clock runs at that instant; a later change of the clock doesn't move it.
  A general-purpose I/O (GPIO) port takes a written drive one cycle of its port clock after the write, with `n = 1`.
  On a stopped clock the `n`-th edge never comes, and the stamp holds `Instant::MAX`.
- `*stamp` reads the recorded `Option<Instant>`, like any cell; views build timelines from it.

A stamp also keeps the event's place in the order of its instant
([model](model.md#the-order-of-actions-in-one-instant)): the bus accesses first, then the hardware actions. Two
events of one instant are therefore never simultaneous for a latch (see [Latches](#latches)).

A `Stamp` has no `DerefMut`: an instant in a cell always comes from `record`, `record_after`, or
`record_after_edges`. A clock count in a cell comes from `fx.value(&clock)` ([Steps](#steps)): unlike a stamp, a
count follows later changes of the clock.

## Latches
A latched flag set by time, such as UIF or COUNTFLAG, has no cell for its value. The model records its last clear in
a `Stamp`, and the flag is a latch over the setting timeline:

- `Latch::since(source, &cleared)` is true once `source` set it after the clear recorded in the `Stamp` `cleared`;
  with no clear recorded, every event since `Instant::ZERO` counts. In the clear's own instant the order of the
  instant decides: a set by hardware (a wrap, a reach, a hardware action) comes after every bus access, so it leaves
  the flag set, while the clear removes a set recorded by an earlier action of that instant, such as an update
  generation written before the clearing write.
- A source implements `LatchSource`, which says what sets the latch: a `Seek` timeline of `bool` sets it at each
  change to `true` (`reaches(v)`, `below(v)`, a `Step`, and `left()`/`right()` of them), `wraps()` at each wrap,
  `Step::events(&stamp)` at the recorded instant, and `a.either(b)` at the events of both. A `bool` source must be a
  `Seek` timeline, because a timeline may report changes that change nothing, and only a seek finds the next rise in
  bounded time; a source gated by a cell chooses between two `Seek` timelines instead of a `map`:
  `if ude { cnt.reaches(0).left() } else { Step::now(false).right() }`.

A latch's source only knows its own history since its last anchor (a counter loaded, restarted, or continued after a
change of its form), so a latch is always the result of a `#[continuous]` method: the framework carries "already set"
across each re-anchor ([Anchor continuity](#anchor-continuity-with-continuous)). Like a clock, `Latch::since(..)`
builds a form; only the accessor's `Anchored<Latch<S>>` is a `Timeline`, so a latch without the attribute doesn't
compile where the code needs a timeline. Its type names the source as `impl LatchSource`.

Each wrap sets TIM's UIF, and so does an update generation (UG) write with `URS = 0`. The UG write records its
instant, and `Step::events` turns the recorded instant into a timeline (see [Steps](#steps)). UG makes the
preload values take effect, restarts the prescaler, and loads 0 into the counter:

```rust
# macro_rules! tim_regs {
#     (@model { $($args:tt)* } { $($module:tt)* }) => {
#         ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
#             CR1 @ 0x00 reset 0x0 { CEN @ 0 rw; URS @ 2 rw; }
#             SR @ 0x10 reset 0x0 { UIF @ 0 rw; }
#             EGR @ 0x14 reset 0x0 { UG @ 0 wo; }
#             PSC @ 0x28 reset 0x0 { PSC @ 0:16 rw; }
#             ARR @ 0x2C reset 0xFFFF_FFFF { ARR @ 0:32 rw; }
#         } }
#     };
# }
# #[sim_regs_macro::model(regs = tim_regs)]
# mod tim {
#     use sim_periph::time::{Latch, LatchSource, Stamp, Step, Timeline};
#     use sim_periph::{Clock, ClockEnable, Counter, FieldWrite, Polled, State};
#     pub struct Tim {}
struct Model {
    uif_cleared: Stamp,
    ug: Stamp,
#   pub ker_ck: Polled<Clock>,
#   #[default(u32::MAX)]
#   arr_active: State<u32>,
#   psc_active: State<u16>,
}

# impl Model {
#     #[continuous]
#     fn ck_cnt(&self) -> Clock {
#         self.ker_ck.gate(ClockEnable::from(*self.cr1.cen)).divide(u32::from(*self.psc_active) + 1)
#     }
#     #[continuous]
#     fn cnt(&self) -> Counter { Counter::on(self.ck_cnt()).wrap(*self.arr_active) }
#[continuous]
fn uif_flag(&self) -> Latch<impl LatchSource> {
    let ug = Step::events(&self.ug);
    Latch::since(self.cnt().wraps().either(ug), &self.uif_cleared)
}

#[read(SR.UIF)]
fn uif(&self) -> impl Timeline<Value = bool> {
    self.uif_flag()
}

#[write(SR.UIF)]
fn write_uif(&mut self, req: FieldWrite<TimSr, bool>) {
    if !req.written() {
        self.uif_cleared.record();       // rc_w0
    }
}

#[write(EGR.UG)]
fn update_generation(&mut self, req: FieldWrite<TimEgr, bool>) {
    if !req.written() {
        return;
    }
    *self.arr_active = *self.arr.arr;
    *self.psc_active = *self.psc.psc;
    self.ck_cnt_mut().restart();
    self.cnt_mut().load(0);
    if !*self.cr1.urs {
        self.ug.record();
    }
}
# }
# }
# fn main() {}
```

## Values in actions
An action that needs a timeline's value at its own instant asks the framework: `fx.value(&timeline)` returns the
value now and records the timeline's next change as the expiry of the action's result. An action that wrote nothing
is then memoized until a cell it read changes or the expiry passes. `fx.value` is the only way time enters an
action, so every memoized result knows when it expires.

SysTick's COUNTFLAG turns true when the counter reaches 0 (Armv8-M Architecture Reference Manual, `SYST_CSR`), one
edge before the wrap, and a read clears it: an action that writes the clear only while the flag holds. After a read
that returns 0 and writes nothing, the framework serves reads without a model call until the count reaches 0 again:

```rust
# macro_rules! systick_regs {
#     (@model { $($args:tt)* } { $($module:tt)* }) => {
#         ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
#             CSR @ 0x00 reset 0x4 {
#                 ENABLE @ 0 rw;
#                 CLKSOURCE @ 2 rw values { External = 0, Processor = 1 };
#                 COUNTFLAG @ 16 ro;
#             }
#             RVR @ 0x04 reset 0x0 { RELOAD @ 0:24 rw; }
#         } }
#     };
# }
# #[sim_regs_macro::model(regs = systick_regs)]
# mod systick {
#     use sim_periph::Effects;
#     use sim_periph::time::{Latch, LatchSource, Stamp};
#     use sim_periph::{Clock, ClockEnable, Counter, Direction, Polled};
#     type ClkSource = CsrClksource;
#     pub struct Systick {}
struct Model {
    pub core_clock: Polled<Clock>,
    pub stclk: Polled<Clock>,
    countflag_cleared: Stamp,
}

impl Model {
    #[continuous]
    fn cvr(&self) -> Counter {
        let source = match *self.csr.clksource {
            ClkSource::Processor => *self.core_clock,
            ClkSource::External => *self.stclk,
        };
        let clock = source.gate(ClockEnable::from(*self.csr.enable));
        Counter::on(clock).wrap(*self.rvr.reload).direction(Direction::Down)
    }

    #[continuous]
    fn countflag(&self) -> Latch<impl LatchSource> {
        Latch::since(self.cvr().reaches(0), &self.countflag_cleared)
    }

    #[read(CSR.COUNTFLAG)]
    fn read_countflag(&mut self, fx: &mut Effects) -> bool {
        let set = fx.value(&self.countflag());
        if set {
            self.countflag_cleared.record();
        }
        set
    }
}
# }
# fn main() {}
```

## Steps
`Step<V>` is a timeline built from known changes, for a value whose next change the model knows in advance:

- `Step::now(v)`: the value `v`, with no change; `.then_at(instant, w)`: the value `w` from `instant` on.
- `.then_at_count(clock, count, w)`: `w` from the instant `clock` reaches the edge count `count` (a frame end in
  kernel-clock edges). The `then_` calls chain without a limit: each call wraps the step before it, so a chain is
  a value of its own type, built without allocation.
- `a.left()` and `b.right()`: two timelines of different types with the same `Value`, as one type `Either<A, B>`,
  for the arms of a `match` that build different timelines.
- `Step::events(&stamp)`: a timeline that changes at the instant a `Stamp` recorded.

A count recorded in a cell must come from an anchored clock, a `#[continuous]` result or a clock input, whose count
continues across every change of its form; each evaluation builds a helper clock without `#[continuous]` again.
An action reads the count with `fx.value(&clock)`, the clock's edge count now. The transmission complete flag (TC)
of a universal synchronous and asynchronous receiver-transmitter (USART) turns true at the end of the frame in the
shift register; at the frame's start, the model records the count of the kernel clock input at which the frame ends:

```rust
# macro_rules! usart_regs {
#     (@model { $($args:tt)* } { $($module:tt)* }) => {
#         ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
#             ISR @ 0x1C reset 0xC0 { TC @ 6 ro; }
#         } }
#     };
# }
# #[sim_regs_macro::model(regs = usart_regs)]
# mod usart {
#     use serde::{Deserialize, Serialize};
#     use sim_periph::Effects;
#     use sim_periph::time::{Step, Timeline, TimelineExt};
#     use sim_periph::{Clock, Polled, State};
#     #[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#     pub struct Frame { data: u16, end_count: u64 }
#     pub struct Usart {}
#     struct Model {
#         pub ker_ck: Polled<Clock>,
#         tx_shift: State<Option<Frame>>,
#     }
#     impl Model {
#         fn frame_edges(&self) -> u64 { 16 * 10 }
fn start_frame(&mut self, fx: &mut Effects, data: u16) {
    let end_count = fx.value(&*self.ker_ck) + self.frame_edges();
    *self.tx_shift = Some(Frame { data, end_count });
}

#[read(ISR.TC)]
fn tc(&self) -> impl Timeline<Value = bool> {
    match *self.tx_shift {
        Some(frame) => Step::now(false).then_at_count(*self.ker_ck, frame.end_count, true).left(),
        None => Step::now(true).right(),
    }
}
#     }
# }
# fn main() {}
```

## Your own timeline
A model may implement `Timeline`, and `Seek`, for a value the framework types don't cover: a real-time clock (RTC)
calendar, a frame in a shift register, pulse-width modulation with dead time. The framework relies on one contract:
`value_at` and `next_change` agree. The value is constant from `t` up to `next_change(t)`, and may change there; with
`None`, it never changes after `t`. A timeline may report a change at which the value stays the same
([Timelines](#timelines)); it may never change before `next_change(t)`.

No type carries this contract. It's the named exception `timeline-value-and-next-change-agree` of the coding
guidelines' invariants not enforced by types. Each implementation carries the reason at its site and a property
test that calls the framework helper `check_timeline(&timeline)`: it probes the instants the timeline reports and
instants between them, and panics with the first defect. A `Seek` implementation also calls `check_seek(&timeline)`,
which checks that `seek_from(t, v)` is the first instant at or after `t` with the value `v`:

```rust
# use proptest::prelude::*;
# use sim_periph::time::check::check_timeline;
# use sim_periph::{Instant, Timeline};
# const PS_PER_S: u64 = 1_000_000_000_000;
# /// A stand-in of an RTC calendar: the seconds counted from `start`.
# #[derive(Clone, Debug)]
# pub struct Calendar { start: u64 }
# pub type DateTime = u64;
# impl Calendar {
#     fn date_at(&self, t: Instant) -> DateTime { self.start + t.as_ps() / PS_PER_S }
#     fn next_second(&self, t: Instant) -> Option<Instant> {
#         (t.as_ps() / PS_PER_S + 1).checked_mul(PS_PER_S).map(Instant::from_ps)
#     }
# }
# fn any_calendar() -> impl Strategy<Value = Calendar> {
#     (0u64..1_000).prop_map(|start| Calendar { start })
# }
// invariant-not-enforced: timeline-value-and-next-change-agree; checked by check_timeline in tests/props
impl Timeline for Calendar {
    type Value = DateTime;
    fn value_at(&self, t: Instant) -> DateTime { self.date_at(t) }
    fn next_change(&self, t: Instant) -> Option<Instant> { self.next_second(t) }
}

proptest! {
    #[test]
    fn calendar_value_and_next_change_agree(calendar in any_calendar()) {
        check_timeline(&calendar);
    }
}
# fn main() {
#     check_timeline(&Calendar { start: 0 });
# }
```

## Rules
- A model never stores an anchor; it records events in cells (an instant in a `Stamp`, or a count of an anchored
  clock, a `#[continuous]` result or a clock input, read with `fx.value`) and builds timelines from them.
- Views never read time; a time-dependent view returns a timeline.
- A model never reads the current instant: an action asks a timeline for its value now with `fx.value`, and records
  an instant with `Stamp::record`.
- Delays, such as a mux synchronization, and preload values are plain cells that the logic reads.
- A method whose clock or counter changes its form at run time carries `#[continuous]`; actions load and restart
  through its `_mut` handle.
- A mux selects anchored clocks: each arm is a `#[continuous]` method or a clock input.
- A chain follows the hardware's order of gates and prescalers.
- A flag set by time is a latch over a timeline, cleared by recording the clear in a `Stamp`; a latch is the result
  of a `#[continuous]` method.
