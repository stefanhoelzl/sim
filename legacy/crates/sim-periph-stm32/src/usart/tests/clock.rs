//! Unit tests of the kernel clock's reaction (`kernel_clock_changed`: a stop, a resume, a rate change, from the
//! change's two sides) and of a kernel clock change or stop with a character in flight
//! (USART-127-clock-change-tx-char..USART-142-clock-unchanged, `Model::tx_clock_changed`,
//! `Model::rx_clock_changed`). The reaction runs 1 ps after the change (`Sampled<Clock>`, root-sampled), so an
//! `Abort` it pushes and a flag it sets stand 1 ps after the change. Units: `t(kc)` counts kc of the 16 MHz clock
//! the harness starts with (BRR = 160: Tbit = 160 kc, an 8N1 frame 1600 kc).

use super::*;
use sim_periph::access::Request;

const ICR: u32 = 0x20;
const FECF: u32 = 1 << 1;
const TCCF: u32 = 1 << 6;
const BUSY: u32 = 1 << 16;
const FIFOEN: u32 = 1 << 29;

/// One kc at 32 MHz, in picoseconds.
const KC32_PS: u64 = 31_250;

/// The kc the character of [`sending`] starts at: the idle frame after `TE` ends at kc 1601 and `TDR` is written
/// at kc 1700, the start follows one kc later (timing convention item 1b).
const T_S: u64 = 1701;

/// The start edge of the character of [`receiving`]: delivered at its start-bit middle, kc 1880.
const T_R: u64 = 1800;

fn hz(n: u64) -> Freq {
    Freq::hz(n).unwrap()
}

/// The transmitter's 8N1 format at kernel clock `clock` (160 periods per bit).
fn format_at(clock: Freq) -> Format {
    Format {
        bit_time: BitTime::of_clock(clock, std::num::NonZeroU32::new(160).unwrap()).unwrap(),
        ..format(Parity::None)
    }
}

/// The time `kc` kc of the 16 MHz clock plus `ps` picoseconds.
fn t_ps(kc: u64, ps: u64) -> Instant {
    Instant::from_ps(kc * KC_PS + ps)
}

/// The instant of the kernel clock's reaction to a change at `kc`: 1 ps later.
fn reacted(kc: u64) -> Instant {
    t_ps(kc, 1)
}

/// A transmitter whose character 0x55 starts at `T_S`; `extra` is written to `TDR` 100 kc later when given.
fn sending(extra: Option<u32>) -> Rig {
    let mut h = running();
    h.w(CR1, TE | UE);
    h.advance_to(t(1700));
    h.w(TDR, 0x55);
    if let Some(value) = extra {
        h.advance_to(t(T_S + 100));
        h.w(TDR, value);
    }
    h
}

/// A receiver that got 0x55 with its start edge at `T_R`.
fn receiving() -> Rig {
    let mut h = running();
    h.w(CR1, RE | UE);
    deliver(&mut h, T_R + 80, ch(0x55));
    h
}

/// The kernel-clock stamps of the model: the last stop, the last resume (or first start), the last rate change,
/// and the frequency it ran at last.
fn stamps(h: &Rig) -> [Option<Instant>; 3] {
    h.inspect(|m| [*m.kernel_stopped, *m.kernel_resumed, *m.kernel_changed])
}

fn freq_last(h: &Rig) -> Option<Freq> {
    h.inspect(|m| *m.kernel_freq_last)
}

/// The reaction tells a stop, a resume (or first start) and a rate change apart by the change's two sides, each
/// stamped at the reaction, 1 ps after the change; the last frequency is the new one, or over a stop the one before.
#[test]
fn the_reaction_records_a_start_a_rate_change_a_stop_and_a_resume() {
    let mut h = Rig::new(Usart::usart());
    h.advance_to(t(10));
    h.clock(Some(mhz16()));
    h.settle();
    assert_eq!(stamps(&h), [None, Some(reacted(10)), None], "a first start");
    assert_eq!(freq_last(&h), Some(mhz16()));
    h.advance_to(t(20));
    h.clock(Some(hz(32_000_000)));
    h.settle();
    assert_eq!(
        stamps(&h),
        [None, Some(reacted(10)), Some(reacted(20))],
        "a rate change"
    );
    assert_eq!(freq_last(&h), Some(hz(32_000_000)));
    h.advance_to(t(30));
    h.clock(None);
    h.settle();
    assert_eq!(
        stamps(&h),
        [Some(reacted(30)), Some(reacted(10)), Some(reacted(20))],
        "a stop"
    );
    assert_eq!(freq_last(&h), Some(hz(32_000_000)), "kept over the stop");
    h.advance_to(t(40));
    h.clock(Some(hz(8_000_000)));
    h.settle();
    assert_eq!(
        stamps(&h),
        [Some(reacted(30)), Some(reacted(40)), Some(reacted(20))],
        "a resume"
    );
    assert_eq!(freq_last(&h), Some(hz(8_000_000)));
}

/// A delivery of the clock the input holds is no change of its form: no reaction, no stamp (USART-142-clock-unchanged).
#[test]
fn a_delivery_with_an_unchanged_form_runs_no_reaction() {
    let mut h = running();
    h.settle();
    let before = stamps(&h);
    h.advance_to(t(100));
    h.clock(Some(mhz16()));
    h.advance_to(t(200));
    assert_eq!(stamps(&h), before);
    assert_eq!(before, [None, Some(Instant::from_ps(1)), None]);
}

/// A crystal without registers: a 16 MHz clock output from the start.
#[sim_regs_macro::model]
mod crystal {
    use sim_periph::{Clock, State};

    /// The crystal's description.
    pub struct Crystal {}

    struct Model {
        /// Root edges per edge: 16 MHz.
        #[default(62_500)]
        period: State<u32>,
    }

    impl Model {
        /// One edge every `period` ps of the root clock.
        #[continuous]
        pub fn out(&self) -> Clock {
            Clock::root().divide(*self.period)
        }
    }
}

/// A clock that runs from the build joins without a reaction: the transmitter and the receiver run on it as on
/// a clock started by a reaction, with no stamp and no last frequency (the clock's own).
#[test]
fn a_clock_running_from_the_build_needs_no_reaction_to_start_the_transmitter() {
    let (crystal, usart) = (crystal::Crystal::default(), Usart::usart().build());
    crystal.out().to(usart.kernel_clock());
    let (rx, tx) = (usart.rx(), usart.tx());
    let mut h = Harness::default()
        .join(crystal)
        .at(0, usart)
        .build()
        .unwrap();
    assert_eq!(h.access(Request::write(BRR, 0xA0)), Reply::ok(0));
    assert_eq!(h.access(Request::write(CR1, TE | RE | UE)), Reply::ok(0));
    assert_eq!(h.access(Request::write(TDR, 0x42)), Reply::ok(0));
    h.advance_to(t(T_R + 80));
    h.push(&rx, UartRx::Symbol(ch(0x55)));
    h.advance_to(t(T_R + 1540));
    assert_eq!(h.history(&tx), [(t(1601), BusDrive::Start(ch(0x42)))]);
    assert_eq!(h.access(Request::read(RDR)), Reply::ok(0x55));
    let reacted = h.inspect::<Model, _>(|m| {
        (
            *m.kernel_stopped,
            *m.kernel_resumed,
            *m.kernel_changed,
            *m.kernel_freq_last,
        )
    });
    assert_eq!(reacted, (None, None, None, None), "no reaction");
}

#[test]
fn a_change_cuts_the_character_in_flight_and_ends_its_frame() {
    // USART-127-clock-change-tx-char, USART-131-cut-frame-no-data, USART-143-partner-truncated (the Abort
    // instant): Abort in the reaction 1 ps after the change, once; TC rises there, nothing follows.
    let mut h = sending(None);
    h.advance_to(t(T_S + 480));
    h.clock(Some(hz(32_000_000)));
    assert_eq!(h.r(ISR) & isr::TC, 0, "the reaction comes 1 ps later");
    h.settle();
    assert_eq!(h.r(ISR) & isr::TC, isr::TC);
    h.advance_to(t(T_S + 5000));
    assert_eq!(
        h.sent(),
        [
            (t(T_S), BusDrive::Start(ch(0x55))),
            (reacted(T_S + 480), BusDrive::Abort)
        ]
    );
}

/// A transmitter whose break starts at `T_S`, with TC cleared before it (TC is 1 after reset,
/// USART-007-isr-reset-usart).
fn breaking() -> Rig {
    let mut h = running();
    h.w(CR1, TE | UE);
    h.advance_to(t(1700));
    h.w(ICR, TCCF);
    h.w(RQR, SBKRQ);
    h
}

/// The break of [`breaking`] and the `Abort` of a change at `T_S` + 480.
fn break_cut() -> [(Instant, UartDrive); 2] {
    let brk = Symbol::Break {
        bits: 10,
        bit_time: format(Parity::None).bit_time,
    };
    [
        (t(T_S), BusDrive::Start(brk)),
        (reacted(T_S + 480), BusDrive::Abort),
    ]
}

#[test]
fn a_change_cuts_a_break_in_flight() {
    // USART-128-clock-change-tx-break, USART-131-cut-frame-no-data: the low part is cut, SBKF clears with it; TC
    // stays 0 (it is set only at the end of a frame containing data, USART-047-tc-set).
    let mut h = breaking();
    h.advance_to(t(T_S + 480));
    h.clock(Some(hz(32_000_000)));
    h.settle();
    assert_eq!(h.sent(), break_cut());
    assert_eq!(h.r(ISR) & (isr::TC | SBKF), 0);
}

#[test]
fn a_break_cut_by_a_stop_leaves_tc_unchanged_at_the_resume() {
    // USART-134-clock-stop-tx, USART-135-cut-frame-incomplete for a break: Abort at the stop, the frame ends at
    // the resume without TC, no second Abort.
    let mut h = breaking();
    h.advance_to(t(T_S + 480));
    h.clock(None);
    h.advance_to(t(T_S + 20_480));
    assert_eq!(h.inspect(|m| *m.transmitter), Tx::Cut { data: false });
    h.clock(Some(mhz16()));
    h.settle();
    assert_eq!(h.inspect(|m| *m.transmitter), Tx::Free);
    assert_eq!(h.r(ISR) & (isr::TC | SBKF), 0);
    h.advance_to(t(T_S + 30_000));
    assert_eq!(h.sent(), break_cut());
}

#[test]
fn a_change_at_the_end_instant_cuts_nothing() {
    // USART-129-clock-change-at-end: the stage due in the change instant ends with the old clock first.
    let mut h = sending(None);
    h.advance_to(t(T_S + 1600));
    h.clock(Some(hz(32_000_000)));
    h.settle();
    assert_eq!(h.sent(), [(t(T_S), BusDrive::Start(ch(0x55)))]);
    assert_eq!(h.r(ISR) & isr::TC, isr::TC);
}

#[test]
fn a_character_started_in_the_change_instant_is_cut() {
    // USART-130-back-to-back-clock: the back-to-back start of the change instant runs on the old clock and is cut
    // by the reaction 1 ps later; its data is consumed and TC rises.
    let mut h = sending(Some(0x66));
    h.advance_to(t(T_S + 1600));
    h.clock(Some(hz(32_000_000)));
    h.advance_to(t(T_S + 5000));
    assert_eq!(
        h.sent(),
        [
            (t(T_S), BusDrive::Start(ch(0x55))),
            (t(T_S + 1600), BusDrive::Start(ch(0x66))),
            (reacted(T_S + 1600), BusDrive::Abort),
        ]
    );
    assert_eq!(h.r(ISR) & isr::TC, isr::TC);
}

#[test]
fn after_a_cut_the_waiting_character_starts_one_new_kc_later() {
    // USART-132-cut-frame-data-waits: Start at t_c + 1 kc of 32 MHz with its bit time, the frame lasts 1600 such
    // kc, then TC.
    let mut h = sending(Some(0x22));
    h.advance_to(t(T_S + 480));
    h.clock(Some(hz(32_000_000)));
    h.settle();
    assert_eq!(h.r(ISR) & isr::TC, 0, "data waits: no TC");
    let start = t_ps(T_S + 480, KC32_PS);
    let end = t_ps(T_S + 480, KC32_PS + 1600 * KC32_PS);
    h.advance_to(Instant::from_ps(end.as_ps() - KC32_PS));
    assert_eq!(h.r(ISR) & isr::TC, 0);
    h.advance_to(end);
    assert_eq!(h.r(ISR) & isr::TC, isr::TC);
    let next = Symbol::char(0x22, format_at(hz(32_000_000)));
    assert_eq!(
        h.sent(),
        [
            (t(T_S), BusDrive::Start(ch(0x55))),
            (reacted(T_S + 480), BusDrive::Abort),
            (start, BusDrive::Start(next)),
        ]
    );
}

#[test]
fn after_a_cut_a_tdr_write_starts_one_new_kc_later() {
    // USART-133-transmitter-free-after-cut.
    let mut h = sending(None);
    h.advance_to(t(T_S + 480));
    h.clock(Some(hz(32_000_000)));
    h.advance_to(t(T_S + 580));
    h.w(TDR, 0x66);
    h.advance_to(t(T_S + 600));
    let next = Symbol::char(0x66, format_at(hz(32_000_000)));
    assert_eq!(
        h.sent()[2..],
        [(t_ps(T_S + 580, KC32_PS), BusDrive::Start(next))]
    );
}

#[test]
fn a_stop_cuts_the_line_and_the_resume_ends_the_frame() {
    // USART-134-clock-stop-tx, USART-135-cut-frame-incomplete: Abort at the stop, the frame stays unfinished while
    // off, TC at the resume, no second Abort.
    let mut h = sending(None);
    h.advance_to(t(T_S + 480));
    h.clock(None);
    h.advance_to(t(T_S + 20_480));
    assert_eq!(h.r(ISR) & isr::TC, 0);
    assert_eq!(h.inspect(|m| *m.transmitter), Tx::Cut { data: true });
    h.clock(Some(mhz16()));
    h.settle();
    assert_eq!(h.r(ISR) & isr::TC, isr::TC);
    h.advance_to(t(T_S + 30_000));
    assert_eq!(
        h.sent(),
        [
            (t(T_S), BusDrive::Start(ch(0x55))),
            (reacted(T_S + 480), BusDrive::Abort)
        ]
    );
}

#[test]
fn a_resume_with_data_waiting_starts_the_next_character_one_kc_later() {
    // USART-136-clock-resume-tx: one kc of the resumed clock after the switch-on, with its bit time; no TC.
    let mut h = sending(Some(0x22));
    h.advance_to(t(T_S + 480));
    h.clock(None);
    h.advance_to(t(T_S + 20_480));
    assert_eq!(h.sent().len(), 2, "nothing starts while off");
    h.clock(Some(hz(32_000_000)));
    h.settle();
    assert_eq!(h.r(ISR) & isr::TC, 0);
    h.advance_to(t(T_S + 20_500));
    let next = Symbol::char(0x22, format_at(hz(32_000_000)));
    assert_eq!(
        h.sent()[2..],
        [(t_ps(T_S + 20_480, KC32_PS), BusDrive::Start(next))]
    );
}

#[test]
fn a_reset_while_stopped_drops_the_cut_frame() {
    // USART-137-reset-while-cut: no Abort at the reset, the reset state, nothing sent at the resume.
    let mut h = sending(Some(0x22));
    h.advance_to(t(T_S + 480));
    h.clock(None);
    h.advance_to(t(T_S + 1480));
    h.pulse_reset();
    h.clock(Some(mhz16()));
    h.advance_to(t(T_S + 10_000));
    assert_eq!(h.r(ISR), RESET_ISR);
    assert_eq!(h.sent().len(), 2, "the Start and the Abort of the stop");
}

/// A reset with a character on the line cuts it with `Abort` in its reaction, 1 ps after the reset
/// (USART-117-reset-input, USART-123-line-drive-cut); the release that follows changes nothing.
#[test]
fn a_reset_with_a_character_in_flight_aborts_it_1_ps_later() {
    let mut h = sending(None);
    h.advance_to(t(T_S + 480));
    h.pulse_reset();
    h.advance_to(t(T_S + 5000));
    assert_eq!(
        h.sent(),
        [
            (t(T_S), BusDrive::Start(ch(0x55))),
            (reacted(T_S + 480), BusDrive::Abort)
        ]
    );
    assert_eq!(h.r(CR1), 0, "the reset values");
    assert_eq!(h.r(BRR), 0);
    assert_eq!(h.r(ISR), RESET_ISR);
}

#[test]
fn an_idle_frame_continues_in_cycles_of_the_new_clock() {
    // decisions.md O4: nothing is on the line, no Abort; the idle frame ends at its cycle (1601), counted at 32 MHz
    // from the change at kc 800, and the waiting character starts there with the new bit time.
    let mut h = running();
    h.w(CR1, TE | UE);
    h.w(TDR, 0x42);
    h.advance_to(t(800));
    h.clock(Some(hz(32_000_000)));
    h.advance_to(t(2000));
    let next = Symbol::char(0x42, format_at(hz(32_000_000)));
    assert_eq!(
        h.sent(),
        [(t_ps(800, 801 * KC32_PS), BusDrive::Start(next))]
    );
}

#[test]
fn a_repeated_delivery_of_the_running_clock_cuts_nothing() {
    // USART-142-clock-unchanged on both directions: the frame and the reception complete at their instants.
    let mut h = sending(None);
    h.advance_to(t(T_S + 400));
    h.clock(Some(mhz16()));
    h.advance_to(t(T_S + 1600));
    assert_eq!(h.sent(), [(t(T_S), BusDrive::Start(ch(0x55)))]);
    assert_eq!(h.r(ISR) & isr::TC, isr::TC);
    let mut h = receiving();
    h.advance_to(t(T_R + 400));
    h.clock(Some(mhz16()));
    h.advance_to(t(T_R + 1540));
    assert_eq!(h.r(ISR) & (isr::RXNE | isr::FE), isr::RXNE);
    assert_eq!(h.r(RDR), 0x55);
}

#[test]
fn a_change_corrupts_the_reception_in_flight() {
    // USART-138-clock-change-rx: RXNE and FE in the reaction to the change, BUSY cleared; a break too.
    let brk = Symbol::Break {
        bits: 10,
        bit_time: format(Parity::None).bit_time,
    };
    for symbol in [ch(0x55), brk] {
        let mut h = running();
        h.w(CR1, RE | UE);
        deliver(&mut h, T_R + 80, symbol);
        h.advance_to(t(T_R + 480));
        assert_eq!(h.r(ISR) & (isr::RXNE | isr::FE | BUSY), BUSY);
        h.clock(Some(hz(8_000_000)));
        h.settle();
        assert_eq!(
            h.r(ISR) & (isr::RXNE | isr::FE | BUSY),
            isr::RXNE | isr::FE,
            "{symbol:?}"
        );
    }
}

#[test]
fn a_change_in_the_first_half_bit_corrupts_the_character_at_its_delivery() {
    // USART-138-clock-change-rx: the change at T_R + 40 lies after the start edge T_R and before the delivery at
    // T_R + 80, so the character ends there as a corrupted one: RXNE and FE, BUSY never set.
    let mut h = running();
    h.w(CR1, RE | UE);
    h.advance_to(t(T_R + 40));
    h.clock(Some(hz(8_000_000)));
    deliver(&mut h, T_R + 80, ch(0x55));
    h.settle();
    assert_eq!(h.r(ISR) & (isr::RXNE | isr::FE | BUSY), isr::RXNE | isr::FE);
}

/// A clock change and a received item in one instant react in the source order of their reactions, the clock's
/// first: the change cuts the character in flight (stored, corrupted), and the item then finds the receiver free
/// and starts, corrupted by the change since its start edge. In the other order the item would find the receiver
/// busy and be lost with a warning.
#[test]
fn a_clock_change_and_a_received_item_in_one_instant_react_in_that_order() {
    let mut h = running();
    h.w(CR1, FIFOEN | RE | UE);
    deliver(&mut h, T_R + 80, ch(0x55));
    h.advance_to(t(T_R + 480));
    let (kernel, rx) = (h.kernel.clone(), h.rx.clone());
    h.h.same_instant(|s| {
        s.push(&rx, UartRx::Symbol(ch(0x66)));
        s.clock(&kernel, hz(8_000_000));
    });
    h.settle();
    assert!(!h.warned(UsartWarning::StartWhileReceiving));
    assert_eq!(h.r(ISR) & (isr::RXNE | isr::FE | BUSY), isr::RXNE | isr::FE);
    h.r(RDR);
    assert_eq!(h.r(ISR) & isr::RXNE, isr::RXNE, "a second character");
    h.r(RDR);
    assert_eq!(h.r(ISR) & isr::RXNE, 0, "two in all");
}

#[test]
fn a_corrupted_character_is_dropped_for_dma_without_ddre() {
    // USART-138-clock-change-rx with USART-091-ddre-0-errors: FE without RXNE, no DMA request.
    let mut h = running();
    h.w(CR3, DMAR);
    h.w(CR1, RE | UE);
    deliver(&mut h, T_R + 80, ch(0x55));
    h.advance_to(t(T_R + 480));
    h.clock(Some(hz(8_000_000)));
    h.settle();
    assert_eq!(h.r(ISR) & (isr::RXNE | isr::FE), isr::FE);
    assert_eq!(h.dma_rx(), DmaRequest::from(Level::Low));
}

#[test]
fn a_change_at_the_rxne_instant_keeps_the_character() {
    // USART-139-clock-change-after-rxne.
    let mut h = receiving();
    h.advance_to(t(T_R + 1540));
    h.clock(Some(hz(8_000_000)));
    h.settle();
    assert_eq!(h.r(ISR) & (isr::RXNE | isr::FE | BUSY), isr::RXNE);
    assert_eq!(h.r(RDR), 0x55);
}

#[test]
fn after_a_corruption_the_receiver_takes_the_next_character_on_the_new_clock() {
    // USART-140-receiver-free-after-cut: 8 MHz from kc 2280 (16 MHz units); the next start edge at kc 3400 is on
    // the 8 MHz grid (560 of its cycles later), its RXNE 1540 cycles of 8 MHz (3080 kc) after it.
    let mut h = receiving();
    h.advance_to(t(T_R + 480));
    h.clock(Some(hz(8_000_000)));
    h.settle();
    h.r(RDR);
    h.w(ICR, FECF);
    let next = Symbol::char(0x3C, format_at(hz(8_000_000)));
    deliver(&mut h, 3400 + 160, next);
    h.advance_to(t(3400 + 3078));
    assert_eq!(h.r(ISR) & (isr::RXNE | BUSY), BUSY);
    h.advance_to(t(3400 + 3080));
    assert_eq!(h.r(ISR) & (isr::RXNE | isr::FE | BUSY), isr::RXNE);
    assert_eq!(h.r(RDR), 0x3C);
}

#[test]
fn a_stopped_clock_leaves_the_reception_unfinished_until_the_resume() {
    // USART-141-clock-off-rx.
    let mut h = receiving();
    h.advance_to(t(T_R + 480));
    h.clock(None);
    h.advance_to(t(T_R + 20_480));
    assert_eq!(h.r(ISR) & (isr::RXNE | isr::FE | BUSY), BUSY);
    h.clock(Some(mhz16()));
    h.settle();
    assert_eq!(h.r(ISR) & (isr::RXNE | isr::FE | BUSY), isr::RXNE | isr::FE);
}

/// A clock stopped before a symbol's start edge and resumed between the edge and the emission was off at the
/// edge: the symbol is not received (USART-141-clock-off-rx).
#[test]
fn a_clock_off_at_the_start_edge_and_resumed_before_the_emission_receives_nothing() {
    let mut h = running();
    h.w(CR1, RE | UE);
    h.advance_to(t(T_R - 100));
    h.clock(None);
    h.advance_to(t(T_R + 20));
    h.clock(Some(mhz16()));
    deliver(&mut h, T_R + 80, ch(0x55));
    h.advance_to(t(T_R + 3000));
    assert_eq!(h.r(ISR) & (isr::RXNE | BUSY), 0);
    assert_eq!(h.warnings().len(), 0);
}

/// A stop and a resume both between a symbol's start edge and its emission: the receiver judges the clock at
/// the edge from these two alone, the stated limit of USART-141-clock-off-rx, with a warning; the stop came
/// first, so the clock ran at the edge, and the change since the edge corrupts the character.
#[test]
fn a_clock_toggled_in_the_first_half_bit_is_reported() {
    let mut h = running();
    h.w(CR1, RE | UE);
    h.advance_to(t(T_R + 10));
    h.clock(None);
    h.advance_to(t(T_R + 20));
    h.clock(Some(mhz16()));
    deliver(&mut h, T_R + 80, ch(0x55));
    h.settle();
    assert_eq!(h.count(UsartWarning::ClockToggledInStartBit), 1);
    assert_eq!(h.r(ISR) & (isr::RXNE | isr::FE), isr::RXNE | isr::FE);
}

/// A kernel-clock change between characters cuts none (USART-127-clock-change-tx-char and
/// USART-130-back-to-back-clock cut only a character in flight or starting at the change): 1 000 characters each way,
/// the rate switching between 16 MHz and 32 MHz before every 100th, all start on the line and are received whole.
#[test]
fn clock_changes_between_characters_cut_none() {
    const N: u64 = 1000;
    const FRAME: u64 = 1700;
    let mut h = running();
    h.w(CR1, TE | RE | UE);
    let mut fast = false;
    for i in 0..N {
        let at = 2000 + i * FRAME * 2;
        if i % 100 == 0 {
            h.advance_to(t(at));
            fast = !fast;
            h.clock(Some(if fast { hz(32_000_000) } else { mhz16() }));
            h.settle();
        }
        h.advance_to(t(at + 10));
        h.w(TDR, 0x55);
        let clock = if fast { hz(32_000_000) } else { mhz16() };
        deliver(&mut h, at + 100, Symbol::char(0x3C, format_at(clock)));
        h.advance_to(t(at + FRAME + 100));
        assert_eq!(h.r(RDR), 0x3C, "character {i}");
    }
    let sent = h.sent();
    let starts = sent.iter().filter(|(_, d)| matches!(d, BusDrive::Start(_)));
    assert_eq!(u64::try_from(starts.count()).unwrap(), N);
    assert!(
        !sent.iter().any(|(_, d)| matches!(d, BusDrive::Abort)),
        "no character cut"
    );
}
