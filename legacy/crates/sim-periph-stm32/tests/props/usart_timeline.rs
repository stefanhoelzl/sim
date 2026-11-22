//! The USART's timelines against the timeline contract (`check_timeline`):
//! - the interrupt line (the model's `irq` output): over random receiver configurations, characters, clears, and
//!   kernel-clock changes, the line keeps the contract from every state the model reaches, and its value now is the
//!   value the harness delivered;
//! - the count behind (`usart::check::behind`, the one timeline the USART implements itself): over random clock
//!   forms, re-anchors, restarts, and shifts, it keeps the contract and is the clock's count the shift earlier.

use proptest::prelude::*;
use sim_iface::{BitTime, Format, Parity, StopBits, Symbol, UartRx};
use sim_machine::Harness;
use sim_periph::access::Request;
use sim_periph::model::Description;
use sim_periph::time::check::{self, check_timeline};
use sim_periph::time::{Anchored, Clock, ClockEnable, Timeline};
use sim_periph::{Freq, InputHandle, Instant, Level, OutputHandle, SimDuration, Stream};
use sim_periph_stm32::usart::Usart;
use sim_periph_stm32::usart::check::behind;

/// The USART's model, which the harness hands to `Harness::inspect`.
type Model = <Usart as Description>::Model;

/// One kc at 16 MHz, PRESC = 0.
const KC_PS: u64 = 62_500;
const CR1: u32 = 0x00;
const CR2: u32 = 0x04;
const BRR: u32 = 0x0C;
const RTOR: u32 = 0x14;
const ICR: u32 = 0x20;
const UE: u32 = 1;
const RE: u32 = 1 << 2;
const IDLEIE: u32 = 1 << 4;
const RXNEIE: u32 = 1 << 5;
const RTOIE: u32 = 1 << 26;
const RTOEN: u32 = 1 << 23;

/// One step of a scenario, `gap` periods of 62.5 ns after the step before.
#[derive(Clone, Debug)]
enum Stimulus {
    /// A character of the partner at its start-bit middle.
    Char(u16),
    /// `ICR` with IDLECF and RTOCF as given.
    Clear(u32),
    /// The kernel clock at this many MHz.
    Clock(u64),
    /// A read of `RDR`.
    Read,
}

fn stimulus() -> impl Strategy<Value = Stimulus> {
    prop_oneof![
        (0_u16..256).prop_map(Stimulus::Char),
        prop_oneof![Just(1 << 4), Just(1 << 11), Just(1 << 4 | 1 << 11)].prop_map(Stimulus::Clear),
        prop_oneof![Just(8), Just(16), Just(48)].prop_map(Stimulus::Clock),
        Just(Stimulus::Read),
    ]
}

fn at(kc: u64) -> Instant {
    Instant::from_ps(kc * KC_PS)
}

/// A USART1 in a harness, its `kernel_clock` at 16 MHz from t = 0, with the handles the scenario drives
/// and reads.
struct Rig {
    h: Harness,
    kernel_clock: InputHandle<Usart, Clock>,
    rx: InputHandle<Usart, Stream<UartRx>>,
    irq: OutputHandle<Usart, Level>,
}

impl Rig {
    fn new() -> Self {
        let usart = Usart::usart().build();
        let kernel_clock = usart.kernel_clock();
        let (rx, irq) = (usart.rx(), usart.irq());
        let mut h = Harness::of(usart).unwrap_or_else(|e| panic!("{e:?}"));
        h.clock(&kernel_clock, mhz(16));
        Self {
            h,
            kernel_clock,
            rx,
            irq,
        }
    }

    fn write(&mut self, offset: u32, value: u32) {
        self.h
            .access(Request::write(offset, value))
            .into_result()
            .unwrap_or_else(|e| panic!("{e:?}"));
    }
}

fn mhz(mhz: u64) -> Freq {
    Freq::hz(mhz * 1_000_000).unwrap_or_else(|e| panic!("{e:?}"))
}

/// A character at 100 000 baud: 160 cycles of the 16 MHz kernel clock per bit, as BRR = 160 receives it.
fn char_of(data: u16) -> Symbol {
    let rate = Freq::hz(100_000).unwrap_or_else(|e| panic!("{e:?}"));
    Symbol::char(
        data,
        Format {
            bit_time: BitTime::from_rate(rate),
            data_bits: 8,
            parity: Parity::None,
            stop: StopBits::One,
        },
    )
}

fn apply(rig: &mut Rig, stimulus: &Stimulus) {
    match *stimulus {
        Stimulus::Char(data) => rig.h.push(&rig.rx, UartRx::Symbol(char_of(data))),
        Stimulus::Clear(icr) => rig.write(ICR, icr),
        Stimulus::Clock(n) => rig.h.clock(&rig.kernel_clock, mhz(n)),
        Stimulus::Read => {
            rig.h
                .access(Request::read(0x24))
                .into_result()
                .unwrap_or_else(|e| panic!("{e:?}"));
        }
    }
}

/// A clock form: the root clock divided once or twice, open or gated off.
fn clock_form() -> impl Strategy<Value = Clock> {
    (1_000_u32..1_000_000, 1_u32..5, any::<bool>()).prop_map(|(period, prescaler, open)| {
        Clock::root()
            .divide(period)
            .divide(prescaler)
            .gate(ClockEnable::from(open))
    })
}

/// What happens to an anchored clock at a later instant: its form changes (a continuation) or it restarts.
#[derive(Clone, Debug)]
enum Reanchor {
    Continue(Box<Clock>),
    Restart,
}

fn reanchor() -> impl Strategy<Value = Reanchor> {
    prop_oneof![
        clock_form().prop_map(|form| Reanchor::Continue(Box::new(form))),
        Just(Reanchor::Restart)
    ]
}

/// `first` anchored at 0, then each change `gap` ps after the one before.
fn anchored(first: Clock, changes: &[(u64, Reanchor)]) -> Anchored<Clock> {
    let mut clock = check::anchor(first);
    let mut at = Instant::ZERO;
    for (gap, change) in changes {
        at = at + SimDuration::from_ps(*gap);
        clock = match change {
            Reanchor::Continue(form) => check::continued(&clock, **form, at),
            Reanchor::Restart => check::restart(&clock, at),
        };
    }
    clock
}

proptest! {
    #[test]
    fn the_count_behind_keeps_the_timeline_contract(
        first in clock_form(),
        changes in prop::collection::vec((1_u64..100_000_000, reanchor()), 0..4),
        by in prop_oneof![0_u64..200_000_000, Just(u64::MAX), any::<u64>()],
        probes in prop::collection::vec(any::<u64>(), 1..8),
    ) {
        let clock = anchored(first, &changes);
        let by = SimDuration::from_ps(by);
        let late = behind(clock, by);
        check_timeline(&late);
        for t in probes.into_iter().map(Instant::from_ps) {
            let earlier = t.checked_sub(by).unwrap_or(Instant::ZERO);
            prop_assert_eq!(late.value_at(t), clock.value_at(earlier));
        }
    }

    #[test]
    fn the_interrupt_line_keeps_the_timeline_contract(
        enables in prop_oneof![Just(IDLEIE), Just(RTOIE), Just(IDLEIE | RTOIE), Just(RXNEIE | IDLEIE)],
        rtor in 0_u32..40,
        steps in prop::collection::vec((1_u64..2_500, stimulus()), 1..8),
    ) {
        let mut rig = Rig::new();
        rig.write(BRR, 0xA0);
        rig.write(CR2, RTOEN);
        rig.write(RTOR, rtor);
        rig.write(CR1, UE | RE | enables);
        let mut kc = 0;
        for (gap, stimulus) in &steps {
            kc += gap;
            rig.h.advance_to(at(kc));
            apply(&mut rig, stimulus);
            let now = rig.h.now();
            let level = rig.h.inspect(|m: &Model| {
                let line = m.irq();
                check_timeline(&line);
                line.value_at(now)
            });
            prop_assert_eq!(level, rig.h.output(&rig.irq));
        }
    }
}
