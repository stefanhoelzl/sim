//! Unit tests of the USART internals that the L3 requirement tests (`tests/usart/`) cannot reach through the
//! public ports: stopped-generator and clock-off paths, rejected deliveries, the register write methods, the kernel
//! clock's reaction, the errata parameters, and paths the requirement tests leave to the model (MSB-first
//! reception, the DMA drop of a bad character).
//!
//! The tests run on a [`Harness`]. A reaction runs 1 ps after its source (root-sampled inputs, k = 1): a received
//! item's, the kernel clock's and the reset's. The harness orders a test's access after the hardware actions of its
//! instant: [`Harness::advance_to`] runs every entry due at its end, and the access follows. A machine orders the
//! other way, the bus accesses of an instant first (docs/reference/model/model.md "The order of actions in one
//! instant"), so a test of that order runs on a machine. A read 1 ps after the source thus sees the reaction's effect
//! ([`Rig::settle`]).

mod break_rto;
mod clock;
mod lazy;
mod params;
mod rules;
mod writes;

use super::{Complete, Model, Tx, Usart, UsartBuilder, UsartWarning, cfg, isr};
use sim_iface::{
    BitTime, BusDrive, DmaRequest, Format, Level as LineLevel, Parity, StopBits, Symbol, Truncated,
    UartDrive, UartRx,
};
use sim_machine::Harness;
use sim_periph::access::Request;
use sim_periph::model::{Reply, Requester};
use sim_periph::time::Timeline;
use sim_periph::{
    Clock, ConnectorHandle, Freq, InputHandle, Instant, Level, OutputHandle, Reset, SimDuration,
    Stream, Warning,
};

const CR1: u32 = 0x00;
const CR2: u32 = 0x04;
const CR3: u32 = 0x08;
const BRR: u32 = 0x0C;
const RQR: u32 = 0x18;
const ISR: u32 = 0x1C;
const RDR: u32 = 0x24;
const TDR: u32 = 0x28;
const UE: u32 = 1;
const RE: u32 = 1 << 2;
const TE: u32 = 1 << 3;
const TXEIE: u32 = 1 << 7;
const PCE: u32 = 1 << 10;
const SBKRQ: u32 = 1 << 1;
const DMAR: u32 = 1 << 6;
const MSBFIRST: u32 = 1 << 19;
const SBKF: u32 = 1 << 18;

/// One kc at 16 MHz, PRESC = 0.
const KC_PS: u64 = 62_500;

/// The reset value of `ISR` on a USART1..3 (TCBGT set, USART-007-isr-reset-usart).
const RESET_ISR: u32 = 0x0280_00C0;

fn t(kc: u64) -> Instant {
    Instant::from_ps(kc * KC_PS)
}

fn mhz16() -> Freq {
    Freq::hz(16_000_000).unwrap()
}

/// A USART on a harness, with the handles of its ports.
struct Rig {
    h: Harness,
    kernel: InputHandle<Usart, Clock>,
    reset: InputHandle<Usart, Reset>,
    rx: InputHandle<Usart, Stream<UartRx>>,
    tx: OutputHandle<Usart, Stream<UartDrive>>,
    irq: OutputHandle<Usart, Level>,
    dma_tx: ConnectorHandle<Usart, Requester<DmaRequest>>,
    dma_rx: ConnectorHandle<Usart, Requester<DmaRequest>>,
}

impl Rig {
    /// A USART built from `builder`, its kernel clock not driven.
    fn new(builder: UsartBuilder<Complete>) -> Self {
        let usart = builder.build();
        let (kernel, reset) = (usart.kernel_clock(), usart.reset());
        let (rx, tx, irq) = (usart.rx(), usart.tx(), usart.irq());
        let (dma_tx, dma_rx) = (usart.dma_tx(), usart.dma_rx());
        let h = Harness::of(usart).unwrap();
        Self {
            h,
            kernel,
            reset,
            rx,
            tx,
            irq,
            dma_tx,
            dma_rx,
        }
    }

    fn w(&mut self, offset: u32, value: u32) {
        assert_eq!(
            self.h.access(Request::write(offset, value)),
            Reply::ok(0),
            "write {offset:#x}"
        );
    }

    fn r(&mut self, offset: u32) -> u32 {
        self.h.access(Request::read(offset)).into_result().unwrap()
    }

    fn advance_to(&mut self, at: Instant) {
        self.h.advance_to(at);
    }

    /// Runs 1 ps, so the reactions of a change made now have run and a read sees them.
    fn settle(&mut self) {
        self.h.advance(SimDuration::from_ps(1));
    }

    /// The kernel clock runs at `freq` from now on (`None`: stopped).
    fn clock(&mut self, freq: Option<Freq>) {
        self.h.clock(&self.kernel, freq);
    }

    /// Pushes `item` on the line input now.
    fn push(&mut self, item: UartRx) {
        self.h.push(&self.rx, item);
    }

    /// Asserts the reset line now and releases it 1 ps later, after its reaction.
    fn pulse_reset(&mut self) {
        self.h.drive(&self.reset, Reset::Asserted);
        self.settle();
        self.h.drive(&self.reset, Reset::Released);
    }

    /// Everything the USART put on `tx` so far.
    fn sent(&self) -> Vec<(Instant, UartDrive)> {
        self.h.history(&self.tx)
    }

    /// Every change of the interrupt line so far.
    fn irq_history(&self) -> Vec<(Instant, Level)> {
        self.h.history(&self.irq)
    }

    /// The receive DMA request now.
    fn dma_rx(&self) -> DmaRequest {
        let partner = self.h.partner(&self.dma_rx);
        self.h.output(partner.input())
    }

    /// `f` of the model, read-only.
    fn inspect<R>(&self, f: impl FnOnce(&Model) -> R) -> R {
        self.h.inspect::<Model, R>(f)
    }

    /// Whether the receiver has a character in flight.
    fn receiving(&self) -> bool {
        self.inspect(|m| m.reception.is_some())
    }

    /// The warnings so far.
    fn warnings(&self) -> &[Warning] {
        self.h.warnings()
    }

    /// Whether the USART reported `warning`.
    fn warned(&self, warning: UsartWarning) -> bool {
        self.count(warning) > 0
    }

    /// How often the USART reported `warning`.
    fn count(&self, warning: UsartWarning) -> usize {
        let warned = self.warnings().iter();
        warned.filter(|w| **w == Warning::from(warning)).count()
    }
}

/// A USART1 with both clocks at 16 MHz from t = 0 and BRR = 160 (10 µs bit time).
fn running() -> Rig {
    running_from(Usart::usart())
}

/// A USART built from `builder` with both clocks at 16 MHz from t = 0 and BRR = 160.
fn running_from(builder: UsartBuilder<Complete>) -> Rig {
    let mut h = Rig::new(builder);
    h.clock(Some(mhz16()));
    h.w(BRR, 0xA0);
    h
}

fn format(parity: Parity) -> Format {
    Format {
        bit_time: BitTime::of_clock(mhz16(), std::num::NonZeroU32::new(160).unwrap()).unwrap(),
        data_bits: if parity == Parity::None { 8 } else { 7 },
        parity,
        stop: StopBits::One,
    }
}

fn ch(data: u16) -> Symbol {
    Symbol::char(data, format(Parity::None))
}

/// Pushes `symbol` at `kc` (its start-bit middle); the receiver takes it 1 ps later.
fn deliver(h: &mut Rig, kc: u64, symbol: Symbol) {
    h.advance_to(t(kc));
    h.push(UartRx::Symbol(symbol));
}

/// The number of things the USART put on `tx`.
fn sent(h: &Rig) -> usize {
    h.sent().len()
}

#[test]
fn a_tdr_value_written_while_ue_is_0_waits_for_the_enable() {
    let mut h = running();
    h.w(TDR, 0x42);
    h.w(RQR, SBKRQ);
    assert_eq!(h.r(ISR) & SBKF, 0, "no break is pending");
    h.w(CR1, TE | UE);
    h.advance_to(t(1700));
    assert_eq!(
        h.sent(),
        [(t(1601), BusDrive::Start(ch(0x42)))],
        "after the idle frame, no break"
    );
}

/// An end that an earlier action of its instant took back: a kernel clock change 1 ps before a frame's end and
/// before a reception's RXNE has its reaction in the instant of that end. The reaction comes first: it cuts the
/// frame (`Abort`, TC) and the reception (corrupted, FE) as changes before their ends
/// (USART-127-clock-change-tx-char, USART-138-clock-change-rx), so the ends find nothing to end.
#[test]
fn a_stage_end_that_no_longer_holds_does_nothing() {
    const FRAME_END: u64 = 1701 + 1600;
    let mut h = running();
    h.w(CR1, TE | UE);
    h.advance_to(t(1700));
    h.w(TDR, 0x55);
    h.advance_to(Instant::from_ps(t(FRAME_END).as_ps() - 1));
    h.clock(Freq::hz(32_000_000).ok());
    h.advance_to(t(5000));
    assert_eq!(
        h.sent(),
        [
            (t(1701), BusDrive::Start(ch(0x55))),
            (t(FRAME_END), BusDrive::Abort)
        ],
        "cut in the instant of the frame's end"
    );
    assert_eq!(h.r(ISR) & isr::TC, isr::TC, "one frame end, by the cut");
    let mut h = running();
    h.w(CR1, RE | UE);
    deliver(&mut h, 1880, ch(0x11));
    h.settle();
    let now = h.h.now();
    let done = h.inspect(|m| m.rx_done().next_change(now)).unwrap();
    h.advance_to(Instant::from_ps(done.as_ps() - 1));
    h.clock(Freq::hz(32_000_000).ok());
    h.advance_to(t(5000));
    assert_eq!(h.r(ISR) & (isr::RXNE | isr::FE), isr::RXNE | isr::FE);
    h.r(RDR);
    assert_eq!(h.r(ISR) & isr::RXNE, 0, "one character");
}

#[test]
fn a_disabled_transmitter_starts_nothing_at_the_next_kc() {
    let mut h = running();
    h.w(CR1, TE | UE);
    h.advance_to(t(1700));
    h.w(TDR, 0x55);
    h.w(CR1, UE);
    h.advance_to(t(1800));
    assert_eq!(sent(&h), 0);
    assert_eq!(h.r(ISR) & isr::TXE, 0, "the character is held");
}

#[test]
fn without_a_baud_rate_nothing_is_sent_or_detected() {
    let mut h = Rig::new(Usart::usart());
    h.clock(Some(mhz16()));
    h.w(CR1, TE | RE | UE);
    h.w(TDR, 0x55);
    deliver(&mut h, 100, ch(0x11));
    h.advance_to(t(20_000));
    assert_eq!(sent(&h), 0);
    assert_eq!(h.r(ISR) & (isr::RXNE | isr::IDLE), 0);
}

#[test]
fn a_character_is_not_received_while_the_kernel_clock_is_off() {
    let mut h = Rig::new(Usart::usart());
    h.w(BRR, 0xA0);
    h.w(CR1, RE | UE);
    deliver(&mut h, 100, ch(0x11));
    h.advance_to(t(3000));
    assert_eq!(h.r(ISR) & isr::RXNE, 0);
    assert!(!h.receiving());
}

#[test]
fn a_character_during_a_reception_is_dropped() {
    let mut h = running();
    h.w(CR1, RE | UE);
    // The start edge 1 kc after the clock came on at 0: a start edge at the clock's first start is not received
    // (USART-141-clock-off-rx).
    deliver(&mut h, 81, ch(0x11));
    deliver(&mut h, 800, ch(0x22));
    h.advance_to(t(1700));
    assert_eq!(h.warnings().len(), 1, "the lost symbol is reported");
    assert!(h.warned(UsartWarning::StartWhileReceiving));
    assert_eq!(h.r(RDR), 0x11);
    assert_eq!(h.r(ISR) & isr::ORE, 0);
}

#[test]
fn an_abort_without_a_reception_is_ignored() {
    let mut h = running();
    h.w(CR1, RE | UE);
    h.advance_to(t(400));
    h.push(UartRx::Truncated(Truncated {
        bits_sent: 2,
        line: LineLevel::High,
    }));
    h.settle();
    assert!(!h.receiving());
    assert_eq!(h.warnings().len(), 0);
}

/// Two items in one instant, a symbol and then its partner's abort, are taken in their order: the abort cuts
/// the symbol it follows (uart.md rule 6), so the character is received with its cut bits sampled low.
#[test]
fn a_symbol_and_an_abort_in_one_instant_are_taken_in_their_order() {
    let mut h = running();
    h.w(CR1, RE | UE);
    h.advance_to(t(1880));
    let rx = h.rx.clone();
    h.h.same_instant(|s| {
        s.push(&rx, UartRx::Symbol(ch(0xFF)));
        s.push(
            &rx,
            UartRx::Truncated(Truncated {
                bits_sent: 1,
                line: LineLevel::Low,
            }),
        );
    });
    h.advance_to(t(1800 + 1540));
    let isr = h.r(ISR);
    assert_eq!(isr & isr::RXNE, isr::RXNE);
    assert_eq!(isr & isr::FE, isr::FE, "the stop bit sampled low");
    assert_eq!(h.r(RDR), 0x00, "the data bits sampled low");
}

#[test]
fn msb_first_reception_reads_the_bits_in_reverse() {
    let mut h = running();
    h.w(CR2, MSBFIRST);
    h.w(CR1, RE | UE);
    deliver(&mut h, 1800 + 80, ch(0x01));
    h.advance_to(t(1800 + 1540));
    assert_eq!(h.r(RDR), 0x80);
}

#[test]
fn a_bad_character_is_dropped_for_dma_without_ddre() {
    let mut h = running();
    h.w(CR3, DMAR);
    h.w(CR1, RE | PCE | UE);
    let bad = Symbol::Char {
        data: 0x01,
        parity_bit: Some(false),
        stop_ok: true,
        format: format(Parity::Even),
    };
    deliver(&mut h, 1800 + 80, bad);
    h.advance_to(t(1800 + 1540));
    let isr = h.r(ISR);
    assert_eq!(isr & (isr::PE | isr::RXNE | isr::ORE), isr::PE);
    assert_eq!(h.dma_rx(), DmaRequest::from(Level::Low));
}

#[test]
fn the_interrupt_line_rises_with_the_access_that_enables_a_set_flag() {
    let mut h = running();
    h.w(CR1, TE | UE);
    assert_ne!(h.h.output(&h.irq), Level::High);
    h.w(CR1, TE | UE | TXEIE);
    assert_eq!(
        h.h.output(&h.irq),
        Level::High,
        "the line change ends the block (core-machine.md \"Block end\")"
    );
}

/// `isr_flags(mask)` is the `ISR` value (before BUSY, IDLE and RTOF are set) `& mask` for every mask (derived
/// flags only, stored flags only, both) in the states of the register file and the queues the lines react to.
#[test]
fn isr_flags_are_the_masked_isr_value() {
    const FIFOEN: u32 = 1 << 29;
    const MASKS: [u32; 6] = [
        0,
        isr::TC,
        isr::RXNE,
        isr::TXE | isr::TXFE,
        isr::PE | isr::RXNE,
        u32::MAX,
    ];
    let mut h = running();
    let check = |h: &Rig| {
        for mask in MASKS {
            let (flags, isr) =
                h.inspect(|m| (m.isr_flags(mask), m.isr_timeline().value_at(Instant::ZERO)));
            assert_eq!(flags, isr & mask, "mask {mask:#x}");
        }
    };
    check(&h);
    h.w(CR1, UE | TE | RE);
    check(&h);
    h.w(TDR, 0x41);
    check(&h);
    h.w(CR1, UE | TE | RE | FIFOEN);
    check(&h);
    h.advance_to(t(1800));
    check(&h);
}

/// The decoded registers of an 8N1 frame at BRR = 160, PRESC = 0, LSB first.
fn cfg_8n1(odd: bool) -> cfg::Cfg {
    cfg::Cfg {
        div: 1,
        origin: 0,
        tbit: 160,
        over8: false,
        n: 8,
        pce: false,
        odd,
        stop: StopBits::One,
        order: cfg::Order {
            msb_first: false,
            inverted: false,
        },
    }
}

#[test]
fn a_format_needs_a_baud_rate_and_a_bit_time_in_64_bit_fractions() {
    let cfg = cfg_8n1(false);
    let format = cfg.format(mhz16()).unwrap();
    assert_eq!(
        format.bit_time,
        BitTime::from_rate(Freq::new(16_000_000, 160).unwrap())
    );
    assert_eq!((format.data_bits, format.parity), (8, Parity::None));
    assert!(
        cfg::Cfg { tbit: 0, ..cfg }.format(mhz16()).is_none(),
        "no baud rate"
    );
    let tiny = Freq::new(1, u64::MAX - 1).unwrap();
    assert!(
        cfg::Cfg { tbit: 3, ..cfg }.format(tiny).is_none(),
        "past 64-bit fractions"
    );
}

#[test]
fn the_format_parity_is_none_without_pce_and_even_or_odd_by_ps_with_it() {
    let cfg = cfg_8n1(true);
    let parity = |pce, odd| {
        cfg::Cfg { pce, odd, ..cfg }
            .format(mhz16())
            .map(|f| (f.data_bits, f.parity))
    };
    assert_eq!(parity(false, true), Some((8, Parity::None)));
    assert_eq!(parity(true, false), Some((7, Parity::Even)));
    assert_eq!(parity(true, true), Some((7, Parity::Odd)));
}

/// The fields of an 8N1 frame at BRR = 160, PRESC = 0, LSB first.
fn fields_8n1() -> cfg::Fields {
    cfg::Fields {
        over8: false,
        m: (false, false),
        parity: (false, false),
        stop: 0,
        order: cfg::Order {
            msb_first: false,
            inverted: false,
        },
        brr: 160,
        prescaler: 0,
        origin: 0,
    }
}

/// `M` gives 9, 7 or 8 frame bits (M = 11 taken as 8, P9), `STOP` the stop bits, `OVER8` a bit time of
/// 8 · BRR\[15:4\] + BRR\[2:0\] kc, `PRESC` the divisor (the reserved codes 256) [RM0456 r7 §66.8.1 p.2806,
/// §66.8.3 p.2815, §66.5.8 p.2774, §66.8.15 p.2842].
#[test]
fn the_decode_follows_the_fields() {
    let decode = |f: cfg::Fields| cfg::Cfg::decode(f);
    let n = |m| decode(cfg::Fields { m, ..fields_8n1() }).n;
    assert_eq!(
        [
            n((false, false)),
            n((false, true)),
            n((true, false)),
            n((true, true))
        ],
        [8, 9, 7, 8]
    );
    let stop = |stop| {
        decode(cfg::Fields {
            stop,
            ..fields_8n1()
        })
        .stop
    };
    assert_eq!(
        [stop(0), stop(1), stop(2), stop(3)],
        [
            StopBits::One,
            StopBits::Half,
            StopBits::Two,
            StopBits::OneAndHalf
        ]
    );
    let over8 = decode(cfg::Fields {
        over8: true,
        brr: 0x1AF,
        ..fields_8n1()
    });
    assert_eq!((over8.tbit, over8.over8), (8 * 0x1A + 7, true));
    let div = |prescaler| {
        decode(cfg::Fields {
            prescaler,
            ..fields_8n1()
        })
        .div
    };
    assert_eq!([div(0), div(2), div(11), div(13)], [1, 4, 256, 256]);
}

/// The frame length and the marks of a received 8-bit character in 1/16 bit times, per stop-bit setting: RXNE at
/// the center samples of 1 stop bit (10/16 with 16 samples, 12/16 with 8), at the end of the first of 2, at the
/// end of 0.5 and 1.5; the timeout count from the end of the stop bits, from the last data bit for 0.5
/// [RM0456 r7 §66.5.7 pp.2769-2774, §66.5.17 p.2789].
#[test]
fn the_receive_marks_follow_the_stop_bits_and_the_sampling() {
    let marks = |stop, over8| {
        let cfg = cfg::Cfg {
            over8,
            stop,
            ..cfg_8n1(false)
        };
        let m = cfg.rx_marks();
        (cfg.frame16(), m.busy, m.done, m.end, m.timeout)
    };
    assert_eq!(marks(StopBits::One, false), (160, 10, 154, 160, 160));
    assert_eq!(marks(StopBits::One, true), (160, 10, 156, 160, 160));
    assert_eq!(marks(StopBits::Two, false), (176, 10, 160, 176, 176));
    assert_eq!(marks(StopBits::Half, false), (152, 10, 152, 152, 144));
    assert_eq!(marks(StopBits::OneAndHalf, false), (168, 10, 168, 168, 168));
}

#[test]
fn a_kernel_clock_whose_period_does_not_fit_64_bit_fractions_never_ticks_and_moves_nothing() {
    let mut h = Rig::new(Usart::usart());
    // About 1 Hz, (2^64 - 1) / (2^64 - 2) Hz: its period does not fit 64-bit fractions, so the clock has no
    // edge: no bit time is made, so no limit is reported either.
    h.clock(Freq::new(u64::MAX, u64::MAX - 1).ok());
    h.w(BRR, 0xA0);
    h.w(CR1, UE | TE | RE);
    h.w(TDR, 0x55);
    deliver(&mut h, 100, ch(0x11));
    h.advance_to(Instant::from_ps(3_000_000_000_000));
    assert_eq!(h.count(UsartWarning::BitTimeLimit), 0, "no bit time");
    assert_eq!(sent(&h), 0, "nothing on tx");
    assert!(!h.receiving());
    assert_eq!(h.r(ISR) & isr::RXNE, 0);
}

/// A kernel clock that ticks, but whose bit time has no 64-bit fraction: 10^12 · 2^24 / (2^58 + 3) Hz (one edge
/// per (2^58 + 3) / 2^24 ps, about 17 ms) with BRR = 161 (7 · 23, prime to the rate) gives a bit rate whose
/// denominator needs 66 bits. The receiver loses the symbol and the transmitter keeps its character, each with the
/// limit reported. The symbol (a 10 µs bit time) arrives 10 µs after the clock's first start, so its start edge
/// lies after it.
#[test]
fn a_bit_time_past_64_bit_fractions_is_reported_and_moves_nothing() {
    let mut h = past_64_bit_fractions();
    h.advance_to(Instant::from_ps(10_000_000));
    h.push(UartRx::Symbol(ch(0x11)));
    h.settle();
    assert_eq!(h.count(UsartWarning::BitTimeLimit), 1, "the receiver");
    assert!(!h.receiving(), "the symbol is lost");
    h.w(TDR, 0x55);
    h.advance_to(Instant::from_ps(100_000_000_000));
    assert_eq!(
        h.count(UsartWarning::BitTimeLimit),
        2,
        "the transmitter, at the end of its first stage"
    );
    assert_eq!(sent(&h), 0, "nothing on tx");
    assert_eq!(h.r(ISR) & isr::TXE, 0, "the character waits");
}

/// A symbol whose kernel clock was off at its start edge is not received (USART-141-clock-off-rx), so the
/// receiver reports no limit for it, whatever the bit time of the clock it ran at last.
#[test]
fn a_symbol_whose_clock_was_off_at_its_start_edge_reports_no_bit_time_limit() {
    let mut h = past_64_bit_fractions();
    h.advance_to(Instant::from_ps(4_000_000));
    h.clock(None);
    // The start edge is 5 µs before the delivery, after the stop.
    h.advance_to(Instant::from_ps(10_000_000));
    h.push(UartRx::Symbol(ch(0x11)));
    h.settle();
    assert_eq!(h.count(UsartWarning::BitTimeLimit), 0);
    assert!(!h.receiving());
}

/// UE, TE and RE with BRR = 161 on a kernel clock of 10^12 · 2^24 / (2^58 + 3) Hz from t = 0: a bit time past
/// 64-bit fractions.
fn past_64_bit_fractions() -> Rig {
    let mut h = Rig::new(Usart::usart());
    h.clock(Freq::new(1_000_000_000_000 << 24, (1 << 58) + 3).ok());
    h.w(BRR, 161);
    h.w(CR1, UE | TE | RE);
    h
}

/// The count behind keeps the timeline contract for a running clock, a re-anchored one, and a stopped one, at
/// shifts from 0 to past the end of time; it is the clock's count `by` earlier, and the count at 0 for the first
/// `by`.
#[test]
fn the_count_behind_is_the_clock_moved_later() {
    use super::check::behind;
    use sim_periph::time::{ClockEnable, check};
    let hsi = check::anchor(Clock::root().divide(62_500));
    let slower = check::continued(
        &hsi,
        Clock::root().divide(125_000),
        Instant::from_ps(100_000),
    );
    let off = check::anchor(Clock::root().gate(ClockEnable::Disabled));
    for clock in [hsi, slower, off] {
        for by in [0, 1, 31_250, 62_500, 100_001, u64::MAX] {
            let by = SimDuration::from_ps(by);
            check::check_timeline(&behind(clock, by));
        }
    }
    let late = behind(hsi, SimDuration::from_ps(31_251));
    assert_eq!(late.value_at(Instant::from_ps(93_750)), 0);
    assert_eq!(late.value_at(Instant::from_ps(93_751)), 1);
    assert_eq!(
        late.next_change(Instant::ZERO),
        Some(Instant::from_ps(93_751))
    );
    let never = behind(hsi, SimDuration::from_ps(u64::MAX));
    assert_eq!(
        never.next_change(Instant::ZERO),
        None,
        "past the end of time"
    );
}

/// The changes of `log` after `at`.
fn after<V>(log: Vec<(Instant, V)>, at: Instant) -> Vec<(Instant, V)> {
    log.into_iter().filter(|(t, _)| *t > at).collect()
}

/// A restore with a frame in flight (the idle frame, then a character, with a second one queued) gives the same
/// frame ends as the run without it: the same characters on `tx` at the same instants, the same TC rise on the
/// interrupt line (`TCIE`), and the same `ISR`. The restore goes into a fresh harness of the same USART.
#[test]
fn a_restore_with_a_frame_in_flight_ends_the_frames_like_the_original() {
    const TCIE: u32 = 1 << 6;
    let mut original = running();
    original.w(CR1, TE | UE | TCIE);
    original.w(TDR, 0x41);
    original.advance_to(t(2000));
    original.w(TDR, 0x42);
    original.advance_to(t(2500));
    let snapshot = original.h.snapshot().unwrap();
    let mut restored = Rig::new(Usart::usart());
    restored.h.restore(&snapshot).unwrap();
    let finish = |h: &mut Rig| {
        h.advance_to(t(6000));
        (
            after(h.sent(), t(2500)),
            after(h.irq_history(), t(2500)),
            h.r(ISR),
        )
    };
    let want = finish(&mut original);
    assert_eq!(
        want.0.len(),
        1,
        "the queued character starts after the restore"
    );
    assert!(!want.1.is_empty(), "TC rises after the restore");
    assert_eq!(finish(&mut restored), want);
}
