//! A chip on a board (specs/architecture/signals.md, "Boards"): firmware sets a pin, an external model answers through
//! nets by its own wake-up, and firmware reads the answer.
//!
//! ```text
//!  chip: port A, pin 0 ──► net `out` ──► echo ──► net `back` ──► chip: port B, pin 1
//!                              └──► chip: port A, pin 0   ▲
//!                                         host: button ───┴──► the core's interrupt 3
//! ```
//!
//! Every expected instant is worked out by hand from the cycles of `costs::m4` [100166 r0p1-04 Table 3-1] at 160 MHz, a
//! cycle 6 250 ps, never taken from a run of the code.

use sim::memory::{
    Access, Board, Bus, BusFault, CallbackRange, Connection, Consumer, LineOf, MemoryView, Model,
    ModelId, NetOf, OnChip, PadOf, Producer, Shape, Target, View, Width,
};
use sim::signal::{
    Change, Digital, Input, Level, MicroVolts, Net, Outputs, Pad, PadInput, PadOutput, PinOutputs,
    Pull, Waveform,
};
use sim::time::{Instant, SimDuration};
use sim_arch_armv8m::Fpu;
use sim_engine::Translator;
use sim_model_bench::memory::Ram;
use sim_model_cortex_m::{CortexM, CortexMChip, Line, Lines};
use sim_test_support::allocations;

use crate::{BKPT, ENTRY, FLASH, Flash, RAM, RAM_SIZE, at, clock, config};

// ---- the chip, whose author knows no board ----

/// The two ports, the targets of one model.
const PORTS: [u32; 2] = [0x4200_0000, 0x4200_0400];

/// The registers of a port: the level of its pin, a write sets it; the ports' wake-up, a write arms it that many
/// picoseconds later, and a read samples the port's pin; and plain bytes, the count of the pin's edges.
const PIN: u32 = 0;
const ARM: u32 = 4;
const CHANGES: u32 = 8;

/// Every pad of the chip and the board.
const PAD: Pad = Pad::new(MicroVolts::from_mv(3_300), MicroVolts::from_mv(1_650));

/// The model of both ports, a pin each, which drives its net; its wake-up turns pin 0 over.
#[derive(Clone, Debug, PartialEq)]
struct Gpio {
    outs: Outputs<PadOutput, 2>,
    pins: [Pad; 2],
    /// The level that each pin drives.
    driven: [Level; 2],
    changes: [u32; 2],
}

impl Gpio {
    /// Pin `pin` drives `level` from `at` on; without a net it reads it itself.
    fn set(&mut self, pin: usize, level: Level, at: Instant) {
        self.driven[pin] = level;
        let output = PAD.drive(level.into());
        self.outs.set(pin, output);
        self.pins[pin].reads_own(&output, at);
    }
}

/// The port `P` of the model.
struct Port<'a, const P: usize>(&'a mut Gpio);

impl<const P: usize> MemoryView for Port<'_, P> {
    const SIZE: u32 = 12;
    const BACKED: u32 = 12;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: CHANGES,
        read: true,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, access: Access) -> Result<u32, BusFault> {
        let level = self.0.pins[P].sample(access.instant().into());
        Ok(u32::from(level == Level::High))
    }

    fn write(
        &mut self,
        view: &mut View<'_>,
        _: usize,
        access: Access,
        value: u32,
    ) -> Result<(), BusFault> {
        match access.offset() {
            PIN => self
                .0
                .set(P, Level::from(value != 0), access.instant().into()),
            ARM => view.wake_at(Some(
                access.instant() + SimDuration::from_ps(u64::from(value)),
            )),
            _ => return Err(BusFault::new()),
        }
        Ok(())
    }
}

/// The chip: a flash, a RAM, the two ports, and the core's clock and interrupt lines.
#[derive(Clone, Debug, PartialEq)]
struct Mcu {
    flash: sim_model_bench::memory::Flash<0x1000>,
    ram: Ram<RAM_SIZE>,
    gpio: Gpio,
    clock: Input<Digital>,
    lines: Lines,
}

/// The target of port `P`.
struct PortTarget<const P: usize>;

impl<const P: usize> PortTarget<P> {
    const TARGET: Target<Mcu> = Target {
        base: PORTS[P],
        shape: Shape::of::<Port<'_, P>>(),
        read: |m, view, access| sim::memory::read(&mut Port::<P>(&mut m.gpio), view, access),
        write: |m, view, access, value| {
            sim::memory::write(&mut Port::<P>(&mut m.gpio), view, access, value)
        },
    };
}

impl sim::memory::Chip for Mcu {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = &[
        Target {
            base: FLASH,
            shape: Shape::of::<sim_model_bench::memory::Flash<0x1000>>(),
            read: |m, view, access| sim::memory::read(&mut m.flash, view, access),
            write: |m, view, access, value| sim::memory::write(&mut m.flash, view, access, value),
        },
        Target {
            base: RAM,
            shape: Shape::of::<Ram<RAM_SIZE>>(),
            read: |m, view, access| sim::memory::read(&mut m.ram, view, access),
            write: |m, view, access, value| sim::memory::write(&mut m.ram, view, access, value),
        },
        PortTarget::<0>::TARGET,
        PortTarget::<1>::TARGET,
    ];
    const MODELS: &'static [Model<Self>] = &[Model::at(&PORTS, |m, _, at| {
        m.gpio.set(0, !m.gpio.driven[0], at);
    })];
}

impl CortexMChip for Mcu {
    const CLOCK: fn(&Self) -> &Input<Digital> = |m| &m.clock;
    const FPU: Fpu = Fpu::FPV5_SINGLE;
    const INTERRUPTS: u16 = 4;
    const LINES: Option<fn(&mut Self) -> &mut Lines> = Some(|m| &mut m.lines);
}

/// The chip's pins, both ends of each, which its author gives a board's.
struct PinsOut;
struct PinIn<const P: usize>;

impl Producer<Mcu> for PinsOut {
    type Outputs = Outputs<PadOutput, 2>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(PORTS[0]));
    const OUTPUTS: fn(&mut Mcu) -> &mut Self::Outputs = |m| &mut m.gpio.outs;
}

impl<const P: usize> Consumer<Mcu> for PinIn<P> {
    type Value = PadInput;
    const MODEL: Option<ModelId> = Some(ModelId::Target(PORTS[P]));
    const INPUT: fn(&mut Mcu) -> &mut Input<PadInput> = |m| m.gpio.pins[P].input();
    const REACTION: fn(&mut Mcu, &mut View<'_>, Change<PadInput>) = |m, view, _| {
        m.gpio.changes[P] += u32::from(m.gpio.pins[P].edge().is_some());
        let _ = view.store(CHANGES, Width::W32, m.gpio.changes[P]);
    };
}

// ---- the board ----

/// The external model: it answers an edge of its line by the same level, `DELAY` later, and releases its answer's net
/// before the first.
#[derive(Clone, Debug, PartialEq)]
struct Echo {
    line: Pad,
    answer: Outputs<PadOutput, 1>,
    /// The instants of its last four edges, the latest first.
    heard: [Instant; 4],
}

const DELAY: SimDuration = SimDuration::from_ps(1_000_001);

/// The board, its connections in the order of the drawing, or the reverse where `REVERSED`.
#[derive(Clone, Debug, PartialEq)]
struct Toy<const REVERSED: bool> {
    mcu: Mcu,
    nets: [Net<2>; 2],
    echo: Echo,
    /// Its line to the interrupt, and its pad, released until host code presses it.
    button: PinOutputs<1, 1>,
}

impl<const R: bool> Toy<R> {
    /// Host code presses the button: its line and its net go high.
    fn press(&mut self) {
        self.button.set_signal(0, Digital::HIGH);
        self.button.set_pad(0, PAD.drive(Digital::HIGH));
    }
}

/// The names of the models outside the chip.
const NETS: [&str; 2] = ["out", "back"];
const ECHO: &str = "echo";

/// The net `N`.
struct Wire<const N: usize>;

/// The echo's line and its answer.
struct Heard;
struct Answer;

/// Host code's button.
struct Button;

impl<const R: bool, const N: usize> NetOf<Toy<R>> for Wire<N> {
    type Net = Net<2>;
    const NAME: &'static str = NETS[N];
    const NET: fn(&mut Toy<R>) -> &mut Net<2> = |b| &mut b.nets[N];
}

impl<const R: bool> Consumer<Toy<R>> for Heard {
    type Value = PadInput;
    const MODEL: Option<ModelId> = Some(ModelId::Name(ECHO));
    const INPUT: fn(&mut Toy<R>) -> &mut Input<PadInput> = |b| b.echo.line.input();
    const REACTION: fn(&mut Toy<R>, &mut View<'_>, Change<PadInput>) = |b, view, change| {
        if b.echo.line.edge().is_some() {
            b.echo.heard.rotate_right(1);
            b.echo.heard[0] = change.at;
            view.wake_at(Some(change.at + DELAY));
        }
    };
}

impl<const R: bool> Producer<Toy<R>> for Answer {
    type Outputs = Outputs<PadOutput, 1>;
    const MODEL: Option<ModelId> = Some(ModelId::Name(ECHO));
    const OUTPUTS: fn(&mut Toy<R>) -> &mut Self::Outputs = |b| &mut b.echo.answer;
}

impl<const R: bool> Producer<Toy<R>> for Button {
    type Outputs = PinOutputs<1, 1>;
    const MODEL: Option<ModelId> = None;
    const OUTPUTS: fn(&mut Toy<R>) -> &mut Self::Outputs = |b| &mut b.button;
}

impl<const R: bool> Board for Toy<R> {
    type Chip = Mcu;
    type State = Self;
    const MODELS: &'static [Model<Self>] = &[
        Model::named(ECHO, |b, _, at| {
            let level = b.echo.line.signal().level_from(at);
            b.echo.answer.set(0, PAD.drive(level.into()));
        }),
        <Wire<0> as NetOf<Self>>::MODEL,
        <Wire<1> as NetOf<Self>>::MODEL,
    ];
    const CONNECTIONS: &'static [Connection<Self>] = if R {
        &[
            Connection::of::<LineOf<Wire<1>>, 0, OnChip<PinIn<1>>>(),
            Connection::of::<Button, 0, Line<3>>(),
            Connection::of::<Button, 0, PadOf<Wire<1>, 1>>(),
            Connection::of::<Answer, 0, PadOf<Wire<1>, 0>>(),
            Connection::of::<LineOf<Wire<0>>, 0, Heard>(),
            Connection::of::<LineOf<Wire<0>>, 0, OnChip<PinIn<0>>>(),
            Connection::of::<OnChip<PinsOut>, 0, PadOf<Wire<0>, 0>>(),
        ]
    } else {
        &[
            Connection::of::<OnChip<PinsOut>, 0, PadOf<Wire<0>, 0>>(),
            Connection::of::<LineOf<Wire<0>>, 0, OnChip<PinIn<0>>>(),
            Connection::of::<LineOf<Wire<0>>, 0, Heard>(),
            Connection::of::<Answer, 0, PadOf<Wire<1>, 0>>(),
            Connection::of::<Button, 0, PadOf<Wire<1>, 1>>(),
            Connection::of::<Button, 0, Line<3>>(),
            Connection::of::<LineOf<Wire<1>>, 0, OnChip<PinIn<1>>>(),
        ]
    };

    fn chip(state: &Self) -> &Mcu {
        &state.mcu
    }

    fn chip_mut(state: &mut Self) -> &mut Mcu {
        &mut state.mcu
    }
}

// ---- the programs ----

/// Port A's pin up; until port B counts a change; port B's pin read; port A's down; until port B counts 2; port B's
/// word 4 arms the model, which turns port A's pin over 100 000 ps later; until port B counts 3; a halt.
const EXCHANGE: [u16; 26] = [
    0x4909, 0x4A0A, 0x2001, 0x6008, // ldr r1, =A; ldr r2, =B; movs r0, #1; str r0, [r1]
    0x6893, 0x2B00, 0xD0FC, // 0: ldr r3, [r2, #8]; cmp r3, #0; beq 0b
    0x6854, 0x2000, 0x6008, // ldr r4, [r2, #4]; movs r0, #0; str r0, [r1]
    0x6893, 0x2B02, 0xD1FC, // 1: ldr r3, [r2, #8]; cmp r3, #2; bne 1b
    0x4805, 0x6050, // ldr r0, =100000; str r0, [r2, #4]
    0x6893, 0x2B03, 0xD1FC, // 2: ldr r3, [r2, #8]; cmp r3, #3; bne 2b
    BKPT, 0xBF00, 0x0000, 0x4200, 0x0400, 0x4200, 0x86A0, 0x0001,
];

/// Port A's pin turned over at each change of port B's, for ever.
const TOGGLE: [u16; 16] = [
    0x4905, 0x4A06, 0x2000, 0x2500, // ldr r1, =A; ldr r2, =B; movs r0, #0; movs r5, #0
    0x43C0, 0x6008, // 0: mvns r0, r0; str r0, [r1]
    0x6893, 0x42AB, 0xD0FC, // 1: ldr r3, [r2, #8]; cmp r3, r5; beq 1b
    0x461D, 0xE7F8, 0xBF00, // mov r5, r3; b 0b
    0x0000, 0x4200, 0x0400, 0x4200,
];

/// Interrupt 3 enabled in `NVIC_ISER0`, then a loop: ldr r1, =ISER0; movs r0, #8; str r0, [r1]; b .
const LISTEN: [u16; 6] = [0x4901, 0x2008, 0x6008, 0xE7FE, 0xE100, 0xE000];

/// CP10 and CP11 on in CPACR [DDI0553 rB.z §D1.2.14 p.1483], then 1.0 + 2.0 into r0.
const ADD: [u16; 16] = [
    0x4906, 0x20F0, // ldr r1, =CPACR; movs r0, #0xF0
    0x0400, 0x6008, // lsls r0, r0, #16; str r0, [r1]
    0xEEB7, 0x0A00, 0xEEF0, 0x0A00, // vmov.f32 s0, #1.0; vmov.f32 s1, #2.0
    0xEE30, 0x1A20, 0xEE11, 0x0A10, // vadd.f32 s2, s0, s1; vmov r0, s2
    BKPT, 0xBF00, 0xED88, 0xE000,
];

/// `b .`
const LOOP: [u16; 1] = [0xE7FE];

/// The handler of interrupt 3, exception 19, a BKPT.
const ISR: u32 = FLASH + 0x200;

/// The chip at reset.
fn mcu() -> Mcu {
    let (low, mut pin) = (PAD.drive(Digital::LOW), PAD);
    pin.reads_own(&low, Instant::from_ps(0));
    Mcu {
        flash: sim_model_bench::memory::Flash,
        ram: Ram,
        gpio: Gpio {
            outs: Outputs::new([low; 2]),
            pins: [pin; 2],
            driven: [Level::Low; 2],
            changes: [0; 2],
        },
        clock: clock(),
        lines: Lines::new(),
    }
}

/// The board at reset.
fn toy<const R: bool>() -> Bus<Toy<R>> {
    Bus::new(Toy {
        mcu: mcu(),
        nets: [Net::new(), Net::new()],
        echo: Echo {
            line: PAD,
            answer: Outputs::new([PAD.release(Pull::None)]),
            heard: [Instant::from_ps(0); 4],
        },
        button: PinOutputs::new([Digital::LOW], [PAD.release(Pull::None)]),
    })
}

/// The core on `bus` with `code` at `ENTRY`.
fn core<C: CortexMChip>(mut bus: Bus<C>, code: &[u16]) -> CortexM<C> {
    let flash = Flash::table()
        .word(FLASH + 4 * 19, ISR | 1)
        .code(ISR, &[BKPT])
        .code(ENTRY, code);
    bus.view_mut(FLASH)
        .expect("the flash has a view")
        .copy_from_slice(&flash.0);
    let translator = Translator::new().expect("the translator builds");
    CortexM::new(config(FLASH, true), bus, translator)
}

/// The instant of the last change of a pad, given as a copy.
fn last_at(mut pad: Pad) -> Instant {
    pad.input().last().at
}

/// Past the end of the exchange.
const END: Instant = Instant::from_ps(10_000_000);

// ---- the tests ----

/// By `costs::m4`, a load and a store are 2 cycles, a taken branch 3, every other instruction here 1.
///
/// The two loads and the move put the first store at cycle 2 + 2 + 1 = 5, 31 250 ps, which raises the pin. The answer
/// reaches port B `DELAY` later, at 1 031 251 ps, 1 ps past cycle 165. The polls start at cycle 7, 2 + 1 + 3 = 6 cycles
/// apart: the one at 7 + 27 * 6 = 169 is the first that sees it. The load, the compare, the branch not taken, the load,
/// and the move, 2 + 1 + 1 + 2 + 1 = 7 cycles, put the store that lowers the pin at 176.
///
/// Its answer comes 1 ps past cycle 176 + 160 = 336. Of the polls from 178 on, the one at 178 + 27 * 6 = 340 is the
/// first that sees it. The load, the compare, the branch not taken, and the literal's load, 6 cycles, put the store
/// that arms the model at 346, and the wake-up 100 000 ps, 16 cycles, later at 362 raises the pin.
#[test]
fn the_exchange_s_instants_are_exact() {
    let mut core = core(toy::<false>(), &EXCHANGE);
    core.run_until(END);
    let state = core.bus().state();
    let heard = [362, 176, 5].map(at);
    assert_eq!(state.echo.heard[..3], heard);
    assert_eq!(last_at(state.mcu.gpio.pins[1]), heard[0] + DELAY);
    assert_eq!((state.mcu.gpio.changes, core.state().r[4]), ([3, 3], 1));
    assert_eq!(core.stop().map(|stop| stop.pc), Some(ENTRY + 0x24));
}

/// The exchange ends the same by one call and by calls of any length.
#[test]
fn the_cuts_of_a_run_change_no_result() {
    let mut whole = core(toy::<false>(), &EXCHANGE);
    whole.run_until(END);
    for step in [1, 6_250, 9_999, 250_001] {
        let mut cut = core(toy::<false>(), &EXCHANGE);
        let mut now = 0;
        while cut.stop().is_none() {
            now = cut.run_until(Instant::from_ps(now + step)).as_ps();
        }
        assert!(cut.bus() == whole.bus() && cut.cycles() == whole.cycles());
    }
}

/// The exchange ends the same with the board's connections listed in either order.
#[test]
fn the_order_of_the_connections_changes_no_result() {
    let mut listed = core(toy::<false>(), &EXCHANGE);
    listed.run_until(END);
    let mut reversed = core(toy::<true>(), &EXCHANGE);
    reversed.run_until(END);
    let (one, other) = (listed.bus().state(), reversed.bus().state());
    assert!(one.mcu == other.mcu && one.nets == other.nets && one.echo == other.echo);
    assert_eq!(listed.cycles(), reversed.cycles());
}

/// Host code presses the button at the core's now, and reads both nets between runs.
#[test]
fn host_code_drives_a_net_and_reads_it() {
    let mut core = core(toy::<false>(), &LOOP);
    let now = core.run_until(at(100));
    core.drive(Toy::press);
    let state = core.bus().state();
    let carried = [Digital::LOW, Digital::HIGH].map(Waveform::Digital);
    assert_eq!([0, 1].map(|net: usize| state.nets[net].signal()), carried);
    assert_eq!(last_at(state.mcu.gpio.pins[1]), now);
    core.run_until(at(200));
    assert_eq!(core.bus().state().mcu.gpio.changes, [0, 1]);
}

/// A board connects to the core's interrupt line, which it names without `OnChip`: the press of the button is taken in
/// the next run.
#[test]
fn a_board_drives_an_interrupt_line_of_the_core() {
    let mut core = core(toy::<false>(), &LISTEN);
    core.run_until(at(100));
    assert_eq!(core.stop(), None);
    core.drive(Toy::press);
    core.run_until(at(200));
    assert_eq!(core.stop().map(|stop| stop.pc), Some(ISR));
}

/// Deliveries through the nets and the echo's wake-ups allocate nothing once warm (coding-guidelines.md, "Runtime
/// hygiene"): an exchange takes `DELAY`, 160 cycles, and a poll or two, so that 38 000 cycles have over 200.
#[test]
fn deliveries_through_nets_allocate_nothing() {
    let mut core = core(toy::<false>(), &TOGGLE);
    core.run_until(at(2_000));
    let before = core.bus().state().mcu.gpio.changes[0];
    let count = allocations(|| {
        core.run_until(at(40_000));
    });
    assert_eq!(count, 0);
    assert!(core.bus().state().mcu.gpio.changes[0] > before + 200);
}

/// The same chip runs with no board: its pin rises at cycle 5, and port B, which nothing drives, counts no change.
#[test]
fn the_chip_runs_alone() {
    let mut core = core(Bus::<Mcu>::new(mcu()), &EXCHANGE);
    core.run_until(at(1_000));
    let gpio = &core.bus().state().gpio;
    let levels = [Digital::HIGH, Digital::LOW];
    assert_eq!(gpio.outs.values(), &levels.map(|level| PAD.drive(level)));
    assert_eq!((gpio.changes, core.stop()), ([0; 2], None));
}

/// A chip keeps its FPU on a board: the sum is 3.0, `0x4040_0000` in single precision, as on the chip alone. A core
/// without an FPU takes a fault at the first FP instruction instead [DDI0553 rB.z §E2.1.242 p.2025].
#[test]
fn a_chip_on_a_board_keeps_its_fpu() {
    fn sum<C: CortexMChip>(bus: Bus<C>) -> (u32, Option<u32>) {
        let mut core = core(bus, &ADD);
        core.run_until(at(1_000));
        (core.state().r[0], core.stop().map(|stop| stop.pc))
    }
    let expected = (0x4040_0000, Some(ENTRY + 0x18));
    assert_eq!(sum(Bus::<Mcu>::new(mcu())), expected, "alone");
    assert_eq!(sum(toy::<false>()), expected, "on a board");
}

/// A change that reaches only models ends no run, an external model's among them, where the core's own input would.
#[test]
fn a_change_of_an_external_model_s_input_ends_no_run() {
    let mut bus = toy::<false>();
    bus.end_run_at(at(2));
    let word = sim::memory::Transfer::new(PORTS[0], Width::W32).expect("an aligned word");
    let answer = bus.write(word, 1, || at(1)).expect("the port takes it");
    assert_eq!(answer.map(sim::memory::Change::ends_run), Some(false));
    assert_eq!((bus.take_end(), bus.head()), (false, Some(at(1) + DELAY)));
}
