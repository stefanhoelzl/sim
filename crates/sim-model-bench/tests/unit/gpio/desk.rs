//! The chip and the board of the GPIO model's tests: a peripheral that publishes a byte as signals, the bench GPIO
//! model, 20 nets, and an external model with a pad on each.
//!
//! ```text
//!  chip: shifter ──► gpio: mux ──► pin k ──► net k ◄── pad k of the probe (external)
//!           ▲          │  ▲ └─ own input ◄───┘ └─────► pad k of the probe
//!           └──────────┘  └ registers of port A and B
//! ```

use core::fmt::Debug;
use core::num::NonZeroU32;

use sim::memory::{
    Access, Board, BusFault, CallbackRange, Chip, Connection, Consumer, LineOf, MemoryView, Model,
    ModelId, NetOf, OnChip, PadOf, Producer, Shape, Target, View,
};
use sim::signal::{
    Change, Digital, Input, Level, MicroVolts, Net, Outputs, Pad, PadInput, PadOutput, PinOutputs,
    Pull, Word,
};
use sim::time::{Clock, Freq, Instant, SimDuration};
use sim_arch_armv8m::Fpu;
use sim_model_bench::gpio::{ENTERING, Gpio, LEAVING, PINS, Port};
use sim_model_bench::memory::{Flash, Ram};
use sim_model_cortex_m::CortexMChip;

/// The bases of the two ports, of the shifter, the flash, and the RAM.
pub(crate) const PORT: [u32; 2] = [0x4200_0000, 0x4200_0400];
pub(crate) const SHIFTER: u32 = 0x4200_0800;
pub(crate) const FLASH: u32 = 0x0800_0000;
pub(crate) const RAM: u32 = 0x2000_0000;

/// The supply of every pad, and its threshold.
pub(crate) const VDD: MicroVolts = MicroVolts::from_mv(3_300);
pub(crate) const THRESHOLD: MicroVolts = MicroVolts::from_mv(1_650);

/// The shifter's registers: a write of `DATA` sends a byte, a write of `CLOCK` starts an endless clock of that many
/// hertz, or stops it for 0.
pub(super) const DATA: u32 = 0;
pub(super) const CLOCK: u32 = 4;

/// A bit of the shifter in ps, and half of it.
pub(crate) const BIT: u64 = 1_000_000;
pub(crate) const HALF: u64 = 500_000;

/// The peripheral that sends a byte, the lowest bit first, its clock's rise in the middle of each bit.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Shifter {
    outs: Outputs<Digital, LEAVING>,
    /// The two signals that enter the chip.
    pub(super) ins: [Input<Digital>; ENTERING],
}

impl MemoryView for Shifter {
    const SIZE: u32 = 8;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: 8,
        read: true,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        Ok(0)
    }

    fn write(
        &mut self,
        _: &mut View<'_>,
        _: usize,
        access: Access,
        value: u32,
    ) -> Result<(), BusFault> {
        let (one, at) = (NonZeroU32::MIN, Instant::from(access.instant()));
        if access.offset() == CLOCK {
            let clock = Freq::from_hz(value.into()).map(|freq| Clock::new(freq, at));
            self.outs.set(0, clock.map_or(Digital::LOW, Digital::clock));
            return Ok(());
        }
        // Two ticks per bit; the clock's first rise is half a bit after the first bit's start.
        let ticks = |start| Clock::new(Freq::from_hz(2_000_000).expect("2 MHz"), start);
        let word = Word::new(value.into(), 8).expect("8 bits");
        let clock = ticks(at + SimDuration::from_ps(HALF));
        self.outs.set(
            0,
            Digital::periodic(clock, one, one, NonZeroU32::new(8), Level::Low),
        );
        let before = self.outs.values()[1].level_from(at);
        let last = Level::from(value >> 7 & 1 == 1);
        self.outs.set(
            1,
            Digital::bits(ticks(at), one.saturating_add(1), word, before, last),
        );
        Ok(())
    }
}

/// The chip, `S` the peripheral whose signals its pins carry.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Mcu<S = Shifter> {
    flash: Flash<0x1000>,
    ram: Ram<0x1000>,
    pub(super) gpio: Gpio,
    pub(crate) shifter: S,
    clock: Input<Digital>,
}

/// A peripheral at `SHIFTER`, whose outputs leave the chip as the signals 0 and 1.
pub(crate) trait Serial: MemoryView + Clone + Debug + PartialEq + 'static {
    /// Its model, where it has one, and its connections into the chip.
    const MODELS: &'static [Model<Mcu<Self>>];
    const CONNECTIONS: &'static [Connection<Mcu<Self>>];
    fn outputs(&mut self) -> &mut Outputs<Digital, LEAVING>;
}

impl Serial for Shifter {
    const MODELS: &'static [Model<Mcu>] = &[gpio()];
    const CONNECTIONS: &'static [Connection<Mcu>] = &[
        Connection::of::<Pins, 0, Enters<0>>(),
        Connection::of::<Pins, 1, Enters<1>>(),
        Connection::of::<Sent, 0, Leaves<0>>(),
        Connection::of::<Sent, 1, Leaves<1>>(),
    ];

    fn outputs(&mut self) -> &mut Outputs<Digital, LEAVING> {
        &mut self.outs
    }
}

impl Mcu {
    /// The chip at reset with the shifter, its core on `clock`.
    pub(super) fn new(clock: Digital) -> Self {
        let shifter = Shifter {
            outs: Outputs::new([Digital::LOW; LEAVING]),
            ins: [Input::new(Digital::LOW); ENTERING],
        };
        Self::with(shifter, clock)
    }
}

impl<S: Serial> Mcu<S> {
    /// The chip at reset with `shifter`, its core on `clock`.
    pub(crate) fn with(shifter: S, clock: Digital) -> Self {
        Self {
            flash: Flash,
            ram: Ram,
            gpio: Gpio::new(VDD, THRESHOLD),
            shifter,
            clock: Input::new(clock),
        }
    }
}

/// The GPIO model, which never wakes, for a list of models.
pub(crate) const fn gpio<S: Serial>() -> Model<Mcu<S>> {
    Model::at(&PORT, |_, _, _| {})
}

const fn port<S: Serial, const P: usize>() -> Target<Mcu<S>> {
    Target {
        base: PORT[P],
        shape: Shape::of::<Port<'_, P>>(),
        read: |m, view, access| sim::memory::read(&mut Port::<P>(&mut m.gpio), view, access),
        write: |m, view, access, value| {
            sim::memory::write(&mut Port::<P>(&mut m.gpio), view, access, value)
        },
    }
}

/// The GPIO model's outputs, the input of each pin's pad, and the signals that leave the chip by its pins; the
/// shifter's outputs, and its inputs.
pub(crate) struct Pins;
pub(crate) struct Pin<const P: usize>;
pub(crate) struct Leaves<const N: usize>;
pub(crate) struct Sent;
struct Enters<const S: usize>;

impl<S: Serial> Producer<Mcu<S>> for Pins {
    type Outputs = PinOutputs<ENTERING, PINS>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(PORT[0]));
    const OUTPUTS: fn(&mut Mcu<S>) -> &mut Self::Outputs = |m| m.gpio.outputs();
}

impl<S: Serial, const P: usize> Consumer<Mcu<S>> for Pin<P> {
    type Value = PadInput;
    const MODEL: Option<ModelId> = Some(ModelId::Target(PORT[P / 16]));
    const INPUT: fn(&mut Mcu<S>) -> &mut Input<PadInput> = |m| m.gpio.pin(P);
    const REACTION: fn(&mut Mcu<S>, &mut View<'_>, Change<PadInput>) = |m, _, _| m.gpio.on_pin(P);
}

impl<S: Serial, const N: usize> Consumer<Mcu<S>> for Leaves<N> {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(PORT[0]));
    const INPUT: fn(&mut Mcu<S>) -> &mut Input<Digital> = |m| m.gpio.signal(N);
    const REACTION: fn(&mut Mcu<S>, &mut View<'_>, Change<Digital>) =
        |m, _, change| m.gpio.on_signal(N, change.at);
}

impl<S: Serial> Producer<Mcu<S>> for Sent {
    type Outputs = Outputs<Digital, LEAVING>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(SHIFTER));
    const OUTPUTS: fn(&mut Mcu<S>) -> &mut Self::Outputs = |m| m.shifter.outputs();
}

impl<const S: usize> Consumer<Mcu> for Enters<S> {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(SHIFTER));
    const INPUT: fn(&mut Mcu) -> &mut Input<Digital> = |m| &mut m.shifter.ins[S];
}

impl<S: Serial> Chip for Mcu<S> {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = &[
        Target {
            base: FLASH,
            shape: Shape::of::<Flash<0x1000>>(),
            read: |m, view, access| sim::memory::read(&mut m.flash, view, access),
            write: |m, view, access, value| sim::memory::write(&mut m.flash, view, access, value),
        },
        Target {
            base: RAM,
            shape: Shape::of::<Ram<0x1000>>(),
            read: |m, view, access| sim::memory::read(&mut m.ram, view, access),
            write: |m, view, access, value| sim::memory::write(&mut m.ram, view, access, value),
        },
        port::<S, 0>(),
        port::<S, 1>(),
        Target {
            base: SHIFTER,
            shape: Shape::of::<S>(),
            read: |m, view, access| sim::memory::read(&mut m.shifter, view, access),
            write: |m, view, access, value| sim::memory::write(&mut m.shifter, view, access, value),
        },
    ];
    const MODELS: &'static [Model<Self>] = S::MODELS;
    const CONNECTIONS: &'static [Connection<Self>] = S::CONNECTIONS;
}

impl<S: Serial> CortexMChip for Mcu<S> {
    const CLOCK: fn(&Self) -> &Input<Digital> = |m| &m.clock;
    const FPU: Fpu = Fpu::NONE;
}

/// The nets of the board: the 16 pins of port A, and the first 4 of port B.
pub(super) const NETS: usize = 20;

/// The external model: a pad per net. It counts the edges it takes, drives by a plan, and keeps what it heard.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Probe {
    pads: [Pad; NETS],
    outs: Outputs<PadOutput, NETS>,
    /// The changes that moved a line.
    pub(super) edges: u32,
    /// What its pads do later: instant, pad, and output, in order.
    pub(super) plan: Vec<(Instant, usize, PadOutput)>,
    /// How many of `plan` are done.
    done: usize,
    /// Whether it keeps the changes.
    pub(super) listens: bool,
    /// The changes of its lines, by pad: the instant, the edge, and the signal after it.
    pub(super) heard: Vec<(usize, Instant, Option<Level>, Digital)>,
}

/// The probe's pad, and the chip's.
pub(crate) const PAD: Pad = Pad::new(VDD, THRESHOLD);

impl Probe {
    /// The probe with its pads released.
    pub(super) const fn new() -> Self {
        Self {
            pads: [PAD; NETS],
            outs: Outputs::new([PAD.release(Pull::None); NETS]),
            edges: 0,
            plan: Vec::new(),
            done: 0,
            listens: false,
            heard: Vec::new(),
        }
    }

    /// What the plan has due at `at`, and the wake-up for the next.
    fn wake(&mut self, view: &mut View<'_>, at: Instant) {
        while let Some(&(when, pad, output)) = self.plan.get(self.done) {
            if when > at {
                view.wake_at(Some(when));
                break;
            }
            self.outs.set(pad, output);
            self.done += 1;
        }
    }
}

/// The board, `WIRES` its connections: `BARE`, `WIRED`, or `REVERSED`.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Desk<const WIRES: u8> {
    pub(super) mcu: Mcu,
    pub(super) nets: [Net<2>; NETS],
    pub(super) probe: Probe,
}

/// No connection of the board's: no pin has a net.
pub(super) const BARE: u8 = 0;
/// Each net with its two pads, the pin and the probe's.
pub(super) const WIRED: u8 = 1;
/// The same, listed in the reverse order.
pub(super) const REVERSED: u8 = 2;

impl<const W: u8> Desk<W> {
    /// The board at reset.
    pub(super) fn new(mcu: Mcu, probe: Probe) -> Self {
        Self {
            mcu,
            nets: [const { Net::new() }; NETS],
            probe,
        }
    }
}

const NAMES: [&str; NETS] = [
    "A0", "A1", "A2", "A3", "A4", "A5", "A6", "A7", "A8", "A9", "A10", "A11", "A12", "A13", "A14",
    "A15", "B0", "B1", "B2", "B3",
];
const PROBE: &str = "probe";

/// The net `N`, and the ends of the probe.
struct Wire<const N: usize>;
struct Says;
struct Hears<const N: usize>;

impl<const W: u8, const N: usize> NetOf<Desk<W>> for Wire<N> {
    type Net = Net<2>;
    const NAME: &'static str = NAMES[N];
    const NET: fn(&mut Desk<W>) -> &mut Net<2> = |b| &mut b.nets[N];
}

impl<const W: u8> Producer<Desk<W>> for Says {
    type Outputs = Outputs<PadOutput, NETS>;
    const MODEL: Option<ModelId> = Some(ModelId::Name(PROBE));
    const OUTPUTS: fn(&mut Desk<W>) -> &mut Self::Outputs = |b| &mut b.probe.outs;
}

impl<const W: u8, const N: usize> Consumer<Desk<W>> for Hears<N> {
    type Value = PadInput;
    const MODEL: Option<ModelId> = Some(ModelId::Name(PROBE));
    const INPUT: fn(&mut Desk<W>) -> &mut Input<PadInput> = |b| b.probe.pads[N].input();
    const REACTION: fn(&mut Desk<W>, &mut View<'_>, Change<PadInput>) = |b, view, change| {
        let probe = &mut b.probe;
        let edge = probe.pads[N].edge();
        probe.edges += u32::from(edge.is_some());
        if probe.listens {
            let signal = probe.pads[N].signal();
            probe.heard.push((N, change.at, edge, signal));
            if let Some(next) = probe.plan.get(probe.done) {
                view.wake_at(Some(next.0));
            }
        }
    };
}

/// The entries `$make!(k)` of each net `k`, one after the other.
macro_rules! each_net {
    ($make:ident) => {
        each_net!($make: 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19)
    };
    ($make:ident: $($n:literal)*) => { [$($make!($n)),*] };
}

macro_rules! model {
    ($n:literal) => {
        <Wire<$n> as NetOf<Self>>::MODEL
    };
}

macro_rules! wires {
    ($n:literal) => {
        [
            Connection::of::<OnChip<Pins>, $n, PadOf<Wire<$n>, 0>>(),
            Connection::of::<Says, $n, PadOf<Wire<$n>, 1>>(),
            Connection::of::<LineOf<Wire<$n>>, 0, Hears<$n>>(),
            Connection::of::<LineOf<Wire<$n>>, 0, OnChip<Pin<$n>>>(),
        ]
    };
}

impl<const W: u8> Desk<W> {
    const WIRES: &'static [[Connection<Self>; 4]; NETS] = &each_net!(wires);

    const NET_MODELS: [Model<Self>; NETS] = each_net!(model);
}

impl<const W: u8> Board for Desk<W> {
    type Chip = Mcu;
    type State = Self;
    const MODELS: &'static [Model<Self>] = &{
        let probe: Model<Self> = Model::named(PROBE, |b, view, at| b.probe.wake(view, at));
        let mut all = [probe; NETS + 1];
        let mut k = 0;
        while k < NETS {
            all[k + 1] = Self::NET_MODELS[k];
            k += 1;
        }
        all
    };
    const CONNECTIONS: &'static [Connection<Self>] = match W {
        BARE => &[],
        WIRED => Self::WIRES.as_flattened(),
        _ => &{
            let mut all = [Self::WIRES[0][0]; 4 * NETS];
            let mut k = 0;
            while k < all.len() {
                all[k] = Self::WIRES.as_flattened()[all.len() - 1 - k];
                k += 1;
            }
            all
        },
    };

    fn chip(state: &Self) -> &Mcu {
        &state.mcu
    }

    fn chip_mut(state: &mut Self) -> &mut Mcu {
        &mut state.mcu
    }
}
