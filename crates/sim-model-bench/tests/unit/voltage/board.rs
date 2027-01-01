//! The board of the voltage's tests: a chip with the bench GPIO, an ADC, and a digital input that a pin carries into
//! the chip; a source outside it; and one net with a pad of each.
//!
//! ```text
//!  chip: gpio ── pin 0 ──► net ──► the pads of pin 0, the adc, and the source
//!          │                ▲
//!          └──► tap         └───── source (external)
//! ```

use sim::memory::{
    Board, Chip, Connection, Consumer, LineOf, Model, ModelId, NetOf, OnChip, PadOf, Producer,
    Shape, Target, View,
};
use sim::signal::{
    Change, Digital, Input, MicroVolts, Net, Outputs, PadInput, PadOutput, PinOutputs,
};
use sim::time::Instant;
use sim_model_bench::gpio::{ENTERING, Gpio, PINS, Port};
use sim_model_bench::voltage::{Adc, Point, Source};

use crate::gpio::desk::{THRESHOLD, VDD};

/// The bases of the port and of the ADC.
pub(super) const PORT: u32 = 0x4200_0000;
pub(super) const ADC: u32 = 0x4200_0400;

/// The ADC's reference, 3.3 V.
pub(super) const REFERENCE: MicroVolts = MicroVolts::from_mv(3_300);

/// The chip: the GPIO model, the ADC, and the signal 0 that enters the chip, with its changes.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Mcu {
    gpio: Gpio,
    adc: Adc,
    tap: Input<Digital>,
    /// The instant of each change of `tap`, and the signal after it.
    pub(super) taken: Vec<(Instant, Digital)>,
}

struct Pins;
struct Pin;
struct Sensed;
struct Tap;

impl Producer<Mcu> for Pins {
    type Outputs = PinOutputs<ENTERING, PINS>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(PORT));
    const OUTPUTS: fn(&mut Mcu) -> &mut Self::Outputs = |m| m.gpio.outputs();
}

impl Consumer<Mcu> for Pin {
    type Value = PadInput;
    const MODEL: Option<ModelId> = Some(ModelId::Target(PORT));
    const INPUT: fn(&mut Mcu) -> &mut Input<PadInput> = |m| m.gpio.pin(0);
    const REACTION: fn(&mut Mcu, &mut View<'_>, Change<PadInput>) = |m, _, _| m.gpio.on_pin(0);
}

impl Consumer<Mcu> for Sensed {
    type Value = PadInput;
    const MODEL: Option<ModelId> = Some(ModelId::Target(ADC));
    const INPUT: fn(&mut Mcu) -> &mut Input<PadInput> = |m| m.adc.input();
}

impl Consumer<Mcu> for Tap {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(ADC));
    const INPUT: fn(&mut Mcu) -> &mut Input<Digital> = |m| &mut m.tap;
    const REACTION: fn(&mut Mcu, &mut View<'_>, Change<Digital>) =
        |m, _, change| m.taken.push((change.at, change.after));
}

impl Chip for Mcu {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = &[
        Target {
            base: PORT,
            shape: Shape::of::<Port<'_, 0>>(),
            read: |m, view, access| sim::memory::read(&mut Port::<0>(&mut m.gpio), view, access),
            write: |m, view, access, value| {
                sim::memory::write(&mut Port::<0>(&mut m.gpio), view, access, value)
            },
        },
        Target {
            base: ADC,
            shape: Shape::of::<Adc>(),
            read: |m, view, access| sim::memory::read(&mut m.adc, view, access),
            write: |m, view, access, value| sim::memory::write(&mut m.adc, view, access, value),
        },
    ];
    const CONNECTIONS: &'static [Connection<Self>] = &[Connection::of::<Pins, 0, Tap>()];
}

/// The board; `REVERSED`: its connections are listed in the reverse order.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Bench<const REVERSED: bool> {
    pub(super) mcu: Mcu,
    pub(super) net: Net<2>,
    source: Source,
    /// The instants of the source's wake-ups.
    pub(super) wakes: Vec<Instant>,
}

impl<const R: bool> Bench<R> {
    /// The board at reset, its source on `points`.
    pub(super) fn new(points: &'static [Point]) -> Self {
        Self {
            mcu: Mcu {
                gpio: Gpio::new(VDD, THRESHOLD),
                adc: Adc::new(REFERENCE),
                tap: Input::new(Digital::LOW),
                taken: Vec::new(),
            },
            net: Net::new(),
            source: Source::new(VDD, points),
            wakes: Vec::new(),
        }
    }
}

const SOURCE: &str = "source";

struct Line;
struct Drives;
struct Hears;

impl<const R: bool> NetOf<Bench<R>> for Line {
    type Net = Net<2>;
    const NAME: &'static str = "line";
    const NET: fn(&mut Bench<R>) -> &mut Net<2> = |b| &mut b.net;
}

impl<const R: bool> Producer<Bench<R>> for Drives {
    type Outputs = Outputs<PadOutput, 1>;
    const MODEL: Option<ModelId> = Some(ModelId::Name(SOURCE));
    const OUTPUTS: fn(&mut Bench<R>) -> &mut Self::Outputs = |b| b.source.outputs();
}

impl<const R: bool> Consumer<Bench<R>> for Hears {
    type Value = PadInput;
    const MODEL: Option<ModelId> = Some(ModelId::Name(SOURCE));
    const INPUT: fn(&mut Bench<R>) -> &mut Input<PadInput> = |b| b.source.input();
    const REACTION: fn(&mut Bench<R>, &mut View<'_>, Change<PadInput>) =
        |b, view, change| b.source.on_net(view, change.at);
}

impl<const R: bool> Board for Bench<R> {
    type Chip = Mcu;
    type State = Self;
    const MODELS: &'static [Model<Self>] = &[
        Model::named(SOURCE, |b: &mut Self, view, at| {
            b.wakes.push(at);
            b.source.wake(view, at);
        }),
        <Line as NetOf<Self>>::MODEL,
    ];
    const CONNECTIONS: &'static [Connection<Self>] = if R {
        &[
            Connection::of::<LineOf<Line>, 0, Hears>(),
            Connection::of::<LineOf<Line>, 0, OnChip<Sensed>>(),
            Connection::of::<LineOf<Line>, 0, OnChip<Pin>>(),
            Connection::of::<Drives, 0, PadOf<Line, 1>>(),
            Connection::of::<OnChip<Pins>, 0, PadOf<Line, 0>>(),
        ]
    } else {
        &[
            Connection::of::<OnChip<Pins>, 0, PadOf<Line, 0>>(),
            Connection::of::<Drives, 0, PadOf<Line, 1>>(),
            Connection::of::<LineOf<Line>, 0, OnChip<Pin>>(),
            Connection::of::<LineOf<Line>, 0, OnChip<Sensed>>(),
            Connection::of::<LineOf<Line>, 0, Hears>(),
        ]
    };

    fn chip(state: &Self) -> &Mcu {
        &state.mcu
    }

    fn chip_mut(state: &mut Self) -> &mut Mcu {
        &mut state.mcu
    }
}
