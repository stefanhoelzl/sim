# Write a peripheral model

Planned: published to `docs/guides/` by phase 4 of the planned design `A-reactive-state`, the last phase its steps
need; its examples become doctests then. The publishing phase drops this line.

This guide writes a model of a basic timer, like TIM6 and TIM7 of the STM32U585, from the first line to a passing
test. The timer has a prescaler, an autoreload register with preload, a counter, an update flag, one-pulse mode, an
update interrupt request output, and a kernel clock input. Each step says what to write, shows the code, and says
what it achieves. Links point to the pages as they are published in `docs/`.

## Before you start
- Read [the model reference](../reference/model/model.md) for cells, views, and actions, and
  [ports](../reference/model/ports.md) and [time](../reference/model/time.md) for inputs, outputs, and timelines.
- The register list comes from the System View Description (SVD) of the chip: `svd2regs` emits the macro
  `tim6_regs!`, which hands every register and field of TIM6 to the model.
- The behavior comes from the reference manual RM0456 revision 7, chapter 57 "Basic timers (TIM6/TIM7)". Each
  step cites its section.

## What you build
```text
 ker_ck ──► counter clock ──► counter() ──► wraps() ─┬─► overflow action: PSC, ARR, OPM
 (input)    gate CEN,         Counter               │
            divide PSC + 1                          └─► update_flag() ──► SR.UIF read
                                                         Latch            irq() output ──► NVIC
 EGR.UG write ──► restart, load 0, update event; ug_at ────┘
 SR.UIF write 0 ──► uif_from
```
- `ker_ck` is the kernel clock input, `tim_ker_ck` in RM0456.
- `counter()` is the counter (`CNT`) as a timeline: its value at every instant, built from the clock and the
  active autoreload value.
- `wraps()` is the timeline of the counter's overflows. An action runs at an overflow only when it has
  something to do.
- `update_flag()` is the update interrupt flag `UIF` as a latch: it's set by any update event since the last clear,
  and it costs no action per overflow.
- `irq()` is the update interrupt request output, wired to the nested vectored interrupt controller (NVIC).

## Step 1: declare the model
Write a module with the `#[model]` attribute. It holds the description, the struct that machine authors see, and
`Model`, the struct that holds the state.

```rust
#[model(regs = tim6_regs)]
mod basic_timer {
    use sim_periph::{
        Anchored, Clock, ClockEnable, Counter, FieldWrite, Latch, LatchSource, Polled, Stamp, State, Step,
        Timeline,
    };
    use sim_types::Level;

    /// A basic timer of the STM32U585: TIM6 or TIM7 (RM0456 r7 §57).
    pub struct BasicTimer {}

    struct Model {
        // Step 3 and step 4 fill this in.
    }

    impl Model {
        // Steps 4 to 8 fill this in.
    }
}
pub use basic_timer::BasicTimer;
```
What it achieves: `#[model]` reads the register list of `tim6_regs!` and generates the register map, a field
cell for every field that has no read method, the dispatch from bus accesses to your methods, and `reset()`. `Model`
stays private to the module; a machine author sees only `BasicTimer`. You write no constructor: the framework
makes the `Model` from the description.

## Step 2: add parameters
A parameter is a build-time setting of the description: a field of the `pub struct`. A parameter without
`#[default(..)]` is required; one with it is optional. TIM6 and TIM7 are the same design, so `BasicTimer` has
none. A model with variants has some, for example the universal synchronous and asynchronous receiver-transmitter
(USART):

```rust
pub struct Usart {
    synchronous: Feature,          // required: CR2.CLKEN, CPOL, CPHA, and LBCL exist only if Present
    smartcard: Feature,            // required: CR3.SCEN and GTPR.GT exist only if Present
    #[default(Feature::Present)]
    erratum_2_21_2: Feature,       // optional, Present unless the machine author sets it
}

let usart1 = Usart::builder().synchronous(Feature::Present).smartcard(Feature::Present).build();
```
What it achieves: the macro generates a builder, `Usart::builder()`, with one setter per parameter; its `build()`
exists only once every required parameter is set, so a missing one is a compile error. A parameter with two values
is an enum such as `Feature`, not a `bool`, so that each setter call says what it sets. A description without
required parameters, such as `BasicTimer`, also implements `Default`: `BasicTimer::default()` is the finished
description. Inside `Model`, the parameters are read-only values: `*self.synchronous`.

## Step 3: add the state
List the state that the registers don't hold. The generated field cells already hold `CR1.CEN`, `CR1.ARPE`,
`CR1.OPM`, `CR1.URS`, `DIER.UIE`, `PSC.PSC`, and `ARR.ARR`, with their reset values from the SVD. Add the active
values that the update event loads, and the two instants that the update flag is built from.

```rust
struct Model {
    /// The counter clock `tim_ker_ck`; on TIM6 and TIM7, the APB clock `tim_pclk` (RM0456 r7 §57.3.3 p.2456).
    pub ker_ck: Polled<Clock>,
    /// The prescaler in use; the update event loads it from PSC (RM0456 r7 §57.3.4 p.2457).
    psc_active: State<u16>,
    /// The autoreload value in use (the shadow register); ARR resets to 0xFFFF (RM0456 r7 §57.4.8 p.2471).
    #[default(0xFFFF)]
    arr_active: State<u32>,
    /// UIF counts update events from this instant on: the instant of the last clearing write.
    uif_from: Stamp,
    /// The instant of the last UG write that sets UIF.
    ug_at: Stamp,
}
```
What it achieves: each `State<T>` is a cell. The framework records every read of a cell and sees every change
through `*self.cell = v`, so the views that read a cell are computed again only when it changes. `#[default(expr)]`
is the cell's reset value; without it, the cell starts at `T::default()`. A `pub` field is a port: `ker_ck` is a
polled input, and `*self.ker_ck` is the clock that the source provides.

A `Stamp` is a cell for the instant of an event: an action records the event with `record()`, and the framework
fills in the instant. The model records instants (`uif_from`, `ug_at`), not counts at an instant: the framework
builds the timelines from them in the next steps.

## Step 4: count
The counter counts the counter clock from 0 to the active autoreload value, then restarts from 0 (RM0456 r7
§57.3.5 p.2458). The counter clock is the kernel clock while `CEN` is set, divided by `PSC + 1` (RM0456 r7
§57.4.7 p.2471).

```rust
impl Model {
    #[continuous]
    fn counter_clock(&self) -> Clock {
        self.ker_ck.gate(ClockEnable::from(*self.cr1.cen)).divide(u32::from(*self.psc_active) + 1)
    }

    #[continuous]
    fn counter(&self) -> Counter {
        Counter::on(self.counter_clock()).width(16).wrap(*self.arr_active)
    }
}
```
What it achieves: `counter()` returns a timeline of the counter value, not a number. Nothing runs per count. The
`#[continuous]` attribute memoizes it and keeps it continuous: when `CEN`, the active prescaler, or the active
autoreload value changes, the framework computes `counter()` again and continues the new counter from the old
counter's value at that instant. A timer stopped and started again resumes at the count it stopped at, with no
code of yours. `counter_clock()` carries `#[continuous]` too, so that the prescaler keeps its phase and an action can
restart it (step 5). `.width(16)` is the width of the basic timers' `CNT`: a `CNT` written above the autoreload
value counts on to `0xFFFF` and then rolls over to 0 without an update event, then counts to the autoreload value.

## Step 5: write the register methods
A register field with its own behavior gets a method; every other field stays a plain cell. A `&self` method is
a view, a `&mut self` method is an action, and `fx: &mut Effects` gives an action the framework's services, such as
warnings.

```rust
impl Model {
    /// CNT reads the counter at the read instant (RM0456 r7 §57.4.6 p.2470).
    #[read(CNT.CNT)]
    fn cnt(&self) -> Anchored<Counter> {
        self.counter()
    }

    /// A CNT write sets the counter; it counts on from the written value.
    #[write(CNT.CNT)]
    fn write_cnt(&mut self, req: FieldWrite<Tim6Cnt, u16>) {
        self.counter_mut().load(req.written().into());
    }

    /// With ARPE = 0, ARR is not buffered: a write takes effect at once (RM0456 r7 §57.4.1 p.2467).
    #[write(ARR.ARR)]
    fn write_arr(&mut self, req: FieldWrite<Tim6Arr, u32>) {
        let arr = req.written();
        *self.arr.arr = arr;
        if !*self.cr1.arpe {
            *self.arr_active = arr;
        }
    }

    /// UG restarts the counter and the prescaler and generates an update event (RM0456 r7 §57.4.5 p.2470).
    /// It sets UIF only while URS = 0 (RM0456 r7 §57.4.4 p.2470).
    #[write(EGR.UG)]
    fn generate_update(&mut self, req: FieldWrite<Tim6Egr, bool>) {
        if !req.written() {
            return;
        }
        self.update();                          // the preload values take effect
        self.counter_clock_mut().restart();     // the prescaler starts over
        self.counter_mut().load(0);             // the counter starts over
        if !*self.cr1.urs {
            self.ug_at.record();
        }
    }

    /// The update event: load the preload values; in one-pulse mode, stop (RM0456 r7 §57.3.5 p.2458,
    /// §57.4.1 p.2467).
    fn update(&mut self) {
        *self.psc_active = *self.psc.psc;
        *self.arr_active = *self.arr.arr;
        if *self.cr1.opm {
            *self.cr1.cen = false;
        }
    }
}
```
What it achieves: a read of `CNT` returns the counter timeline, and the bus reads its value at the access
instant; the read memoizes and costs no action. A write method stores only what it decides to store: `ARR.ARR` is
the preload register, and `arr_active` follows it only while `ARPE` is 0. `EGR.UG` stores nothing, so `EGR` reads
0. Each `#[continuous]` method gets a handle for actions: `self.counter_mut().load(v)` sets the count, and
`self.counter_clock_mut().restart()` restarts the prescaler's phase. At the end of the instant, the framework
applies the changed preload values first and the restart and the load after them, so UG leaves the counter at 0
with a fresh prescaler. Only the bus calls `#[read]` and `#[write]` methods; model code shares logic through plain
helpers such as `update()`.

## Step 6: react to the overflow
The update event at an overflow loads the preload values and, in one-pulse mode, clears `CEN`. That needs an
action, but only when it changes something.

```rust
impl Model {
    #[on(self.counter().wraps(), when = self.update_changes_state())]
    fn overflow(&mut self) {
        self.update();
    }

    fn update_changes_state(&self) -> bool {
        *self.cr1.opm || *self.psc.psc != *self.psc_active || *self.arr.arr != *self.arr_active
    }
}
```
What it achieves: `#[on(timeline)]` runs the action at each change of the timeline, at the exact instant, here at
each overflow. The `when` guard is a view: while it's false, the overflow is unwatched and the framework schedules
nothing. A free-running timer with nothing preloaded therefore runs no action at all, however many times it
overflows. A write to `PSC`, `ARR`, or `CR1.OPM` changes the guard, and the framework watches the next overflow.

## Step 7: set the update flag by time
`UIF` is set by hardware on an update event and cleared by software writing 0 (RM0456 r7 §57.4.4 p.2470): an
overflow, or a `UG` write while `URS` is 0.

```rust
impl Model {
    #[continuous]
    fn update_flag(&self) -> Latch<impl LatchSource> {
        let events = self.counter().wraps().either(Step::events(&self.ug_at));
        Latch::since(events, &self.uif_from)
    }

    #[read(SR.UIF)]
    fn uif(&self) -> impl Timeline<Value = bool> {
        self.update_flag()
    }

    /// SR.UIF is rc_w0: writing 0 clears it, writing 1 has no effect (RM0456 r7 §57.4.4 p.2470).
    #[write(SR.UIF)]
    fn clear_uif(&mut self, req: FieldWrite<Tim6Sr, bool>) {
        if !req.written() {
            self.uif_from.record();
        }
    }
}
```
What it achieves: `Latch::since(events, &from)` is true from the first event after the clear recorded in `from`; an
overflow at the clearing instant itself wins, because hardware comes after the bus access in that instant, while a
`UG` write before the clearing write in the same instant is cleared. The flag needs no action at an overflow: a read of `SR` reads the latch at its
instant. A clearing write records only its instant, and the latch starts over from there. `#[continuous]` keeps the
flag set when the counter changes its form after an overflow, such as at a `CEN` write: the framework carries the
latch across, as it carries the counter's value.

## Step 8: add the interrupt request output
The update interrupt is pending while `UIF` and `UIE` are both set (RM0456 r7 §57.3.11 Table 597 p.2466). An
output is a `pub fn` on `Model`.

```rust
impl Model {
    /// The update interrupt request to the NVIC.
    pub fn irq(&self) -> impl Timeline<Value = Level> {
        let uie = *self.dier.uie;
        self.update_flag().map(move |uif| Level::from(uie && uif))
    }
}
```
What it achieves: `pub` alone marks the output; its value depends on time, so it returns a timeline. The
framework memoizes it and delivers each change to the input wired to it, at the instant of the overflow, with no
event of yours. The description gets a port handle of the same name: `tim6.irq()`.

## Step 9: wire it into a machine
A board's machine description holds the timer as a field and connects its ports with `.to`. This excerpt places
TIM6 at its register window, clocks it, and routes its interrupt to NVIC line 49.

```rust
pub struct Board {
    tim6: BasicTimer,
    // more models
}

let tim6 = BasicTimer::default();
apb1.output(TIM6).to(&tim6);              // 0x4000_1000, 1 KB (RM0456 r7 §2.3.2 Table 6)
rcc.tim6_ker_ck().to(tim6.ker_ck());      // output to input: the types must match
tim6.irq().to(nvic.irq(49));              // a numbered port takes a plain number
```
What it achieves: the build checks every connection. A type mismatch doesn't compile; an NVIC line out of range
is a `BuildError`. An input you leave unconnected reads its default value, and `Machine::unconnected()` lists it.

## Step 10: test it
`Harness::of(..)` builds a regular machine around one model: the model at address 0, and an implicit test core whose
accesses go through the real interconnect and which puts a source or a recorder on every unconnected port. The
harness takes the description by value, so the test takes the port handles it needs first. The test sets up one-pulse
mode with a period of 100 µs and checks the flag, the counter, and the interrupt request.

```rust
use std::error::Error;
use sim_machine::Harness;
use sim_periph::access::Request;
use sim_periph::Reply;
use sim_types::{Freq, Level, SimDuration};

const CR1: u32 = 0x00;
const DIER: u32 = 0x0C;
const SR: u32 = 0x10;
const EGR: u32 = 0x14;
const CNT: u32 = 0x24;
const PSC: u32 = 0x28;
const ARR: u32 = 0x2C;

#[test]
fn one_pulse_mode_stops_after_one_period() -> Result<(), Box<dyn Error>> {
    let tim6 = BasicTimer::default();
    let (ker_ck, irq) = (tim6.ker_ck(), tim6.irq());
    let mut h = Harness::of(tim6)?;
    h.clock(ker_ck, Freq::hz(4_000_000)?);           // 4 MHz kernel clock: one edge per 250 ns

    h.access(Request::write(PSC, 3));        // divide by 4: the counter counts at 1 MHz
    h.access(Request::write(ARR, 99));       // 100 counts per period
    h.access(Request::write(EGR, 1));        // UG loads PSC, restarts the prescaler, and sets UIF (URS = 0)
    assert_eq!(h.access(Request::read(SR)), Reply::ok(1));
    h.access(Request::write(SR, 0));         // clear UIF
    h.access(Request::write(DIER, 1));       // UIE
    h.access(Request::write(CR1, 0b1001));   // OPM and CEN
    let start = h.now();                     // the instant the CEN write completed

    h.advance(SimDuration::from_ps(250_000_000));                  // 250 µs
    assert_eq!(h.access(Request::read(SR)), Reply::ok(1));         // the overflow set UIF
    assert_eq!(h.access(Request::read(CR1)), Reply::ok(0b1000));   // one-pulse mode cleared CEN
    assert_eq!(h.access(Request::read(CNT)), Reply::ok(0));        // stopped at 0 after the overflow

    h.access(Request::write(SR, 0));
    let cleared = h.now();
    let history = h.history(irq);
    let period = start + SimDuration::from_ps(100_000_000);         // 400 kernel clock edges
    let edge = SimDuration::from_ps(250_000);                       // one kernel clock period
    assert_eq!(history.len(), 2);
    let (rise, level) = history[0];
    assert_eq!(level, Level::High);
    assert!(rise > period - edge && rise <= period);                // the 400th edge after CEN
    assert_eq!(history[1], (cleared, Level::Low));
    Ok(())
}
```
What it achieves: the test drives the model only through its registers and ports, as firmware and wiring do,
and checks the instants: the request rises at the 400th kernel clock edge after the `CEN` write, that is, within
one kernel clock period before `start` + 100 µs, depending on where between two edges the write completed; it falls
exactly at the clearing write. `h.history(port)` lists every change of an output with its instant.
`h.advance(..)` runs simulated time; nothing runs between the overflow and the next access, because no action is
watched there.

Run the test in the pinned environment:

```text
$ ./x env cargo test -p sim-periph-stm32 one_pulse_mode_stops_after_one_period
running 1 test
test basic_timer::tests::one_pulse_mode_stops_after_one_period ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

When a test needs a value that no register shows, `h.inspect(|m: &Model| ..)` reads the model read-only; it
compiles only inside the model's module and its child modules, such as the `tests` module of `basic_timer`.

## What this timer leaves out
The full TIM6 model covers more of RM0456 r7 §57: the update disable bit `UDIS`, the update DMA request (`UDE`),
the trigger output (`MMS`), `UIFREMAP`, dithering, the one-cycle delay of the counter enable after `CEN`, and the
debug freeze. Each is one more cell, method, or output of the kinds this guide shows.

## Next steps
- [Model reference](../reference/model/model.md): cells, parameters, register methods, and access rules.
- [Ports](../reference/model/ports.md): outputs, inputs, reactions, and connections.
- [Time](../reference/model/time.md): timelines, clocks, counters, triggers, latches, and steps.
- [Testing](../reference/model/testing.md): the harness and the test core.
