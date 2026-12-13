# Feature 4: the API drafts of the wiring and the core

Status: drafts for the human, word for word, of [signals.md](signals.md#public-api)'s public API of the core and of
its crate interfaces. Milestone: [connections](README.md). The value types and the module `sim::signal` are in
[signals-api.md](signals-api.md).

The texts below are what the author builds, word for word as the human agrees them; the examples are doctests, which
the author makes compile without changing their claims. Where the design behind a text is explained, it is in
[signals.md](signals.md#how-it-works).

## Public API

### CortexMConfig and CortexM
In `sim-model-cortex-m/src/lib.rs`, whose `CortexM<C>` takes the bound [`CortexMChip`](#cortexmchip) in place of
`Chip`. **`CortexMConfig`** (`:40-49`) loses `clock`; its doc becomes "The options of a Cortex-M33; its clock is an
input in the chip's state ([`CortexMChip::CLOCK`])." **`CortexM::new`** (`:139-144`) adds "The core starts on the
clock its clock input holds, from that clock's first edge at or after instant 0, its cycle count 0." The bound of
`__private::translator` (`:27`) and of the `Debug` impl (`:126-136`) becomes `CortexMChip`, and the impl shows the
clock, the segment's clock, and the segment's first cycle in place of the fixed clock. **`CortexM`'s example**
(`:71-114`) becomes:

```rust
/// use sim::memory::{Bus, Chip, Shape, Target};
/// use sim::signal::Input;
/// use sim::time::{Clock, Freq, Instant};
/// use sim_engine::Translator;
/// use sim_isa_armv8m::Stop;
/// use sim_model_bench::memory::{Flash, Ram};
/// use sim_model_cortex_m::{CortexM, CortexMChip, CortexMConfig};
///
/// #[derive(Clone, Debug, PartialEq)]
/// struct MyChip {
///     flash: Flash<12>,
///     ram: Ram<0x400>,
///     clock: Input<Clock>,
/// }
///
/// impl Chip for MyChip {
///     type State = Self;
///     const TARGETS: &'static [Target<Self>] = &[
///         Target {
///             base: 0,
///             shape: Shape::of::<Flash<12>>(),
///             read: |c, view, access| sim::memory::read(&mut c.flash, view, access),
///             write: |c, view, access, value| sim::memory::write(&mut c.flash, view, access, value),
///         },
///         Target {
///             base: 0x2000_0000,
///             shape: Shape::of::<Ram<0x400>>(),
///             read: |c, view, access| sim::memory::read(&mut c.ram, view, access),
///             write: |c, view, access, value| sim::memory::write(&mut c.ram, view, access, value),
///         },
///     ];
/// }
///
/// impl CortexMChip for MyChip {
///     const CLOCK: fn(&Self) -> &Input<Clock> = |c| &c.clock;
/// }
///
/// // The vector table: the stack, then the reset handler at 8, Thumb; movs r0, #42; bkpt.
/// let mut flash: Vec<u8> = [0x2000_0400_u32, 9].iter().flat_map(|w| w.to_le_bytes()).collect();
/// flash.extend([0x2A, 0x20, 0x00, 0xBE]);
/// // The core's clock, 160 MHz from instant 0, an input that no connection reaches.
/// let clock = Input::new(Clock::new(Freq::from_hz(160_000_000)?, Instant::from_ps(0)));
/// let mut bus = Bus::<MyChip>::new(MyChip { flash: Flash, ram: Ram, clock });
/// bus.view_mut(0).expect("the flash has a view").copy_from_slice(&flash);
/// let config = CortexMConfig { vtor: 0, halting_debug: true };
/// let mut core = CortexM::new(config, bus, Translator::new()?);
/// core.run_until(Instant::from_ps(1_000_000));
/// let stop = core.stop().ok_or("stopped")?;
/// assert_eq!((stop.reason, stop.pc, stop.at), (Stop::Halted, 10, Instant::from_ps(12_500)));
/// # Ok::<(), Box<dyn std::error::Error>>(())
```

**`CortexM::run_until`** (`:171-173`):

```rust
    /// Runs the core until `t`: returns the instant it reached, the edge of its cycle count at or after `t` (the
    /// overshoot of the last instruction), or `t` for a stopped core, also one that stops in this run. A sleeping core
    /// spends the time and stays asleep. The core runs on the clock its clock input holds when the run starts; on
    /// another clock than its last run's, its first cycle starts at that clock's first edge at or after the run's
    /// start. A change made during a run reaches the core at its next run.
```

**`CortexM::cycles`** (`:220-224`): "The core's cycle count: the cycles of every clock it ran on, through its last
instruction boundary." **`CortexM::drive`**, new, after `run_until`:

```rust
    /// Host code's operation on the chip at the core's now, between runs ([`Bus::drive`]): the core advances its bus's
    /// now to its own ([`Bus::advance`]), `drive` sets outputs in the chip's state, and the bus delivers their changes.
    /// The core forgets what it translated, as after any change of its bus outside a run, and runs on a clock input
    /// changed here from its next run.
    pub fn drive(&mut self, drive: impl FnOnce(&mut C::State));
```

## Crate interfaces
Temporary crate interfaces until the public API for building machines, as `Target` is.

### Connect, Connection, and Chip::CONNECTIONS
In `sim::memory`, beside `Target`. **`Chip::CONNECTIONS`** (`memory.rs:343-348`), with a default, so that no chip of
today changes:

```rust
    /// The connections between the chip's models, none by default, in the order of their producers' bases, the
    /// producers with no target first. A list out of that order, with a base that no target has, or of more than
    /// [`MAX_CONNECTIONS`] connections doesn't compile.
    const CONNECTIONS: &'static [Connection<Self>] = &[];
```

**`MAX_CONNECTIONS`**, beside `MAX_TARGETS` (`memory.rs:114`):

```rust
/// The most connections a chip lists: the bus marks the connections of a wave ([`Connection`]) one bit each, in an
/// array of this many bits.
pub const MAX_CONNECTIONS: usize = 1024;
```

**`Connect`** and **`Connection`**:

```rust
/// A connection of the chip `C` as its author describes it: from a producer's output to a consumer's input of the
/// same value type, and the consumer's reaction to a change.
///
/// [`OUTPUT`](Connect::OUTPUT) and [`INPUT`](Connect::INPUT) reach the two ends in the chip's state, both of the
/// value type [`Value`](Connect::Value), so that a connection of two value types doesn't compile. `FROM` names the
/// producer by the base of its target in [`Chip::TARGETS`]: the bus delivers along the connection after each callback
/// of that target, which is the target whose callbacks set the output. `TO` names the consumer's target, whose
/// [`View`] the reaction gets, and whose outputs the reaction may set. A base that no target has doesn't compile. The
/// chip lists the connection in [`Chip::CONNECTIONS`] as [`Connection::of`] of its type.
///
/// ```
/// use sim::memory::{
///     Access, Bus, BusFault, CallbackRange, Chip, Connect, Connection, MemoryView, Shape, Target, Transfer, View,
///     Width,
/// };
/// use sim::signal::{Change, Input, Level, Output};
/// use sim::time::Instant;
///
/// /// A switch: a write of its word sets its line, high for a value other than 0.
/// #[derive(Clone, Debug, PartialEq)]
/// struct Switch {
///     line: Output<Level>,
/// }
///
/// impl MemoryView for Switch {
///     const SIZE: u32 = 4;
///     const BACKED: u32 = 0;
///     const RANGES: &'static [CallbackRange] = &[CallbackRange { start: 0, end: 4, read: false, write: true }];
///
///     fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
///         Err(BusFault::new())
///     }
///
///     fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, value: u32) -> Result<(), BusFault> {
///         self.line.set(Level::from(value != 0));
///         Ok(())
///     }
/// }
///
/// /// A lamp: its word, plain bytes, holds the line's level in bit 0 and the count of its changes above it.
/// #[derive(Clone, Debug, PartialEq)]
/// struct Lamp {
///     line: Input<Level>,
///     changes: u32,
/// }
///
/// impl MemoryView for Lamp {
///     const SIZE: u32 = 4;
///     const BACKED: u32 = 4;
///     const RANGES: &'static [CallbackRange] = &[];
///
///     fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
///         Err(BusFault::new())
///     }
///
///     fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> {
///         Err(BusFault::new())
///     }
/// }
///
/// impl Lamp {
///     /// The reaction to a change of its line: its word updated.
///     fn on_line(&mut self, view: &mut View<'_>, change: Change<Level>) {
///         self.changes += 1;
///         let word = self.changes << 1 | u32::from(change.after == Level::High);
///         let _ = view.store(0, Width::W32, word);
///     }
/// }
///
/// #[derive(Clone, Debug, PartialEq)]
/// struct Board {
///     switch: Switch,
///     lamp: Lamp,
/// }
///
/// /// The switch's line into the lamp.
/// struct Line;
///
/// impl Connect<Board> for Line {
///     type Value = Level;
///     const FROM: Option<u32> = Some(0x100);
///     const TO: Option<u32> = Some(0x200);
///     const OUTPUT: fn(&Board) -> &Output<Level> = |b| &b.switch.line;
///     const INPUT: fn(&mut Board) -> &mut Input<Level> = |b| &mut b.lamp.line;
///     const REACTION: fn(&mut Board, &mut View<'_>, Change<Level>) = |b, view, change| b.lamp.on_line(view, change);
/// }
///
/// impl Chip for Board {
///     type State = Self;
///     const TARGETS: &'static [Target<Self>] = &[
///         Target {
///             base: 0x100,
///             shape: Shape::of::<Switch>(),
///             read: |b: &mut Board, view, access| sim::memory::read(&mut b.switch, view, access),
///             write: |b: &mut Board, view, access, value| sim::memory::write(&mut b.switch, view, access, value),
///         },
///         Target {
///             base: 0x200,
///             shape: Shape::of::<Lamp>(),
///             read: |b: &mut Board, view, access| sim::memory::read(&mut b.lamp, view, access),
///             write: |b: &mut Board, view, access, value| sim::memory::write(&mut b.lamp, view, access, value),
///         },
///     ];
///     const CONNECTIONS: &'static [Connection<Self>] = &[Connection::of::<Line>()];
/// }
///
/// let (switch, lamp) = (Switch { line: Output::new(Level::Low) }, Lamp { line: Input::new(Level::Low), changes: 0 });
/// let mut bus = Bus::<Board>::new(Board { switch, lamp });
/// let (word, ps) = (Transfer::new(0x100, Width::W32).ok_or("aligned")?, Instant::from_ps);
/// // A write at 1 000 ps sets the line high: the lamp reacts at that instant, and a plain read sees its word.
/// let answer = bus.write(word, 1, || ps(1_000))?;
/// assert_eq!(bus.fetch(0x200, Width::W32), Ok(0b11));
/// let line = bus.state().lamp.line;
/// assert_eq!(line.last(), Change { at: ps(1_000), before: Level::Low, after: Level::High });
/// assert_eq!((line.sample(ps(1_000)), line.sample(ps(1_001))), (Level::Low, Level::High));
/// // The answer's record holds the bytes the reaction stored, which the core tests against the code it translated.
/// assert_eq!((answer.map(|change| change.recorded()), bus.changed()), (Some(true), &(0x200..0x204)));
/// // The same level again is no change.
/// bus.write(word, 7, || ps(2_000))?;
/// assert_eq!(bus.state().lamp.changes, 1);
/// // Host code sets a value between runs, as a change at the bus's now: the last delivery's instant, or later.
/// assert_eq!(bus.now(), ps(1_000));
/// bus.advance(ps(3_000));
/// bus.drive(|b| b.switch.line.set(Level::Low));
/// assert_eq!(bus.fetch(0x200, Width::W32), Ok(0b100));
/// assert_eq!(bus.state().lamp.line.last().at, ps(3_000));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub trait Connect<C: Chip> {
    /// The signal's value type.
    type Value: Value;
    /// The base of the producer's target; `None` for a producer with no target, whose value only host code sets
    /// ([`Bus::drive`]).
    const FROM: Option<u32>;
    /// The base of the consumer's target, whose bytes the reaction's view holds; `None`, the default, for a consumer
    /// with no target, such as the core, whose reaction gets a view of no bytes and whose changes reach no further.
    const TO: Option<u32> = None;
    /// The producer's output in the chip's state.
    const OUTPUT: fn(&C::State) -> &Output<Self::Value>;
    /// The consumer's input in the chip's state.
    const INPUT: fn(&mut C::State) -> &mut Input<Self::Value>;
    /// The consumer's reaction to a change, which its input holds already, with the view of its target's bytes; none
    /// by default.
    const REACTION: fn(&mut C::State, &mut View<'_>, Change<Self::Value>) = |_, _, _| {};
}

/// A connection in [`Chip::CONNECTIONS`]: the delivery that the bus runs along it, which [`Connection::of`] makes from
/// a [`Connect`] type, its value type erased into a function pointer.
///
/// The bus delivers the changes of one instant in waves. The first wave holds the connections whose outputs an
/// operation may have set: those from its target after a callback, every connection after [`Bus::new`] and
/// [`Bus::drive`]. First, each connection of the wave compares its output's value with its input's, and where they
/// differ, the input takes the change at the bus's instant: no reaction of the wave has run yet, so every input takes
/// the value its producer's operation ended with. Then the reactions to those changes run, in the list's order. The
/// connections from the targets whose reactions ran make the next wave, at the same instant, until a wave changes no
/// input. An equal value is no change, so that a loop of models ends where nothing changes; a loop whose values never
/// settle never ends, as a ring oscillator doesn't. The list's order decides only the order of one wave's reactions.
pub struct Connection<C: Chip + ?Sized> { /* private */ }

// Clone, Copy, and Debug by hand, with no bound on `C`: the debug output names `FROM` and `TO`.
impl<C: Chip + ?Sized> Clone for Connection<C> { /* ... */ }
impl<C: Chip + ?Sized> Copy for Connection<C> {}
impl<C: Chip + ?Sized> Debug for Connection<C> { /* ... */ }

impl<C: Chip> Connection<C> {
    /// The connection that `W` describes.
    #[must_use]
    pub const fn of<W: Connect<C>>() -> Self;
}
```

### Bus and Change
`Bus::new` (`memory.rs:974-984`) adds "and delivers along every connection at instant 0, its now, in waves, so that
each input starts with its producer's value"; `Bus::read` and `Bus::write` (`:1066-1112`) add "After a callback,
before its answer, the bus delivers along each connection from its target at the access's instant, in waves
([`Connection`]); where a reaction stored bytes, the answer is a recorded [`Change`] whose record holds them";
`Bus::changed` (`:1050-1055`) adds "A record holds the bytes that the reactions of an access stored in other targets
as well, also of an access that faults"; `Bus::state_mut` (`:992-995`) adds "A value set through it reaches no
consumer: host code sets outputs through [`Bus::drive`]"; `Bus::READS_CHANGE` (`:956-972`) adds "or a connection's
producer has a target with a read callback and a connection's consumer a target that backs bytes". `Change::target`
(`:210-214`) becomes "The target of the access", and `Change::recorded` (`:216-220`) adds "; a record may hold bytes
of other targets, which a reaction stored". New, after `Bus::state_mut`, `Bus::now` and `Bus::advance` the human's
([signals.md](signals.md#decisions)):

```rust
    /// Host code's operation on the chip at the bus's now ([`Bus::now`]), between runs: `drive` sets outputs in the
    /// state, as a model's operation does; then the bus delivers along every connection, in waves ([`Connection`]).
    pub fn drive(&mut self, drive: impl FnOnce(&mut C::State));

    /// The bus's now: the latest instant it delivered a change at or was advanced to; instant 0 after [`Bus::new`].
    #[must_use]
    pub const fn now(&self) -> Instant;

    /// Moves the bus's now to `to`, the instant its core reached, where `to` is later; an earlier `to` changes nothing.
    pub fn advance(&mut self, to: Instant);
```

### CortexMChip
New in `sim-model-cortex-m/src/lib.rs`:

```rust
/// A chip a Cortex-M33 runs on: its state holds the core's inputs, which the chip's connections reach as any model's
/// ([`Connect`](sim::memory::Connect)).
///
/// A temporary crate interface, until the public API for building machines.
pub trait CortexMChip: Chip {
    /// The core's clock input in the chip's state: the core runs on the clock it holds.
    const CLOCK: fn(&Self::State) -> &Input<Clock>;
}
```

### TestMachine and CpuOnly
In `sim-model-bench/src/cpu_only.rs`. **`TestMachine`** (`:39-46`):

```rust
/// A test machine: a chip whose state is the machine, with its state at reset, the core's clock input among it.
///
/// The flash at [`FLASH`] and the SRAM at [`SRAM`] are among its targets, whose bytes the constructor fills and a
/// harness reads through its bus.
pub trait TestMachine: CortexMChip<State = Self> {
    /// The state at reset, its core's clock input holding `clock` with its edge 0 at instant 0.
    fn reset(clock: Freq) -> Self;
}
```

**`CpuOnly`** (`:48-55`) loses `Default` and gains the field `pub clock: Input<Clock>`, "The core's clock input."; it
implements `CortexMChip`, and `BenchMachine` reaches the input through its `memories`. `machine_with_clock`
(`:165-181`) passes its frequency to `reset`.
