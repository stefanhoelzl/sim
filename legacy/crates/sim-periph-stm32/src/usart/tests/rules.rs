//! Unit tests of the register-level rules the L3 requirement tests (`tests/usart/`) do not cover: the reserved
//! FIFO thresholds, the flags of a disabled USART, the prescaler phase, TCBGT, MSBFIRST with parity and the TE
//! pulse (USART-018-ue-clear-isr-reset, USART-021-kernel-prescaler, USART-029-bit-order,
//! USART-041-te-toggle-idle-frame, USART-104-smartcard-mode and the unclear-source rule of
//! .claude/agents/reconciler.md "Corrections"). Units: `t(kc)` counts kc of the 16 MHz clock; BRR = 160 gives an
//! 8N1 frame of 1600 kc.

use super::*;

const ICR: u32 = 0x20;
const PRESC: u32 = 0x2C;
const AUTOCR: u32 = 0x30;
const TECLREN: u32 = 1 << 31;
const FIFOEN: u32 = 1 << 29;
const SCEN: u32 = 1 << 5;
const IDLEDIS: u32 = 1 << 18;
const TXFTCFG_110: u32 = 6 << 29;
const RXFTCFG_111: u32 = 7 << 25;
const TCCF: u32 = 1 << 6;
const BUSY: u32 = 1 << 16;
const TXFT: u32 = 1 << 27;

/// A symbol at the bit time of PRESC = 2 (divisor 4, BRR = 160: 640 kernel cycles per bit).
fn slow(data: u16) -> Symbol {
    let format = Format {
        bit_time: BitTime::of_clock(mhz16(), std::num::NonZeroU32::new(640).unwrap()).unwrap(),
        ..format(Parity::None)
    };
    Symbol::char(data, format)
}

/// TXFTCFG/RXFTCFG 110 and 111 are reserved and "must not be used" [RM0456 r7 §66.8.4 bits 31:29 and 27:25
/// p.2818]; the manual gives no behavior, so the model takes them as 101 (empty / full, the conservative
/// reading) and warns when the USART is enabled with the FIFO (unclear-source rule).
#[test]
fn reserved_fifo_thresholds_act_as_101_and_warn() {
    let mut h = running();
    h.w(CR1, FIFOEN);
    h.w(CR3, TXFTCFG_110 | RXFTCFG_111);
    h.w(CR1, FIFOEN | UE);
    assert!(h.warned(UsartWarning::TxftcfgReserved));
    assert!(h.warned(UsartWarning::RxftcfgReserved));
    assert_eq!(h.r(ISR) & TXFT, TXFT, "empty TXFIFO");
    h.w(TDR, 0x41);
    assert_eq!(h.r(ISR) & TXFT, 0, "one entry: not empty");
}

/// The defined codes, and any code while the FIFO is off, raise no threshold warning.
#[test]
fn defined_fifo_thresholds_do_not_warn() {
    let mut h = running();
    h.w(CR3, TXFTCFG_110 | RXFTCFG_111);
    h.w(CR1, UE);
    assert_eq!(
        h.warnings().len(),
        0,
        "FIFOEN = 0: the thresholds are unused"
    );
    let mut h = running();
    h.w(CR1, FIFOEN);
    h.w(CR3, 5 << 29 | 5 << 25);
    h.w(CR1, FIFOEN | UE);
    assert_eq!(h.warnings().len(), 0);
}

/// While UE = 0 every ISR flag reads its reset value, also after a write to TDR, which waits for the enable
/// [RM0456 r7 §66.8.1 bit 0 p.2809 ("all the `USART_ISR` status flags are reset")]; the enable makes the write
/// take effect (TXE or TXFNF, TXFE and TC).
#[test]
fn a_disabled_usart_reads_the_reset_flags_after_a_tdr_write() {
    for fifo in [0, FIFOEN] {
        let mut h = running();
        h.w(CR1, fifo);
        h.w(TDR, 0x42);
        assert_eq!(h.r(ISR), RESET_ISR, "FIFOEN {fifo:#x}, UE = 0");
        h.w(CR1, fifo | UE);
        assert_eq!(
            h.r(ISR) & (isr::TXE | isr::TXFE | isr::TC | isr::TCBGT),
            if fifo == 0 { 0 } else { isr::TXE },
            "FIFOEN {fifo:#x}: the held value is queued"
        );
    }
}

/// `usart_ker_ck_pres` cycles start at multiples of the divisor after the enabling write (the prescaler runs
/// only while UE = 1) [RM0456 r7 §66.8.1 bit 0 p.2809, Fig.814 p.2771]: with PRESC = 2 (divisor 4) enabled in
/// kernel cycle 6, a start edge in cycle 21 is seen in cycle 22 and its start bit is validated 100 kc = 400
/// kernel cycles later.
#[test]
fn the_receiver_samples_on_the_prescaler_phase() {
    let mut h = running();
    h.w(PRESC, 2);
    h.advance_to(t(6));
    h.w(CR1, RE | UE);
    deliver(&mut h, 21 + 320, slow(0x55));
    h.advance_to(t(21 + 400));
    assert_eq!(h.r(ISR) & BUSY, 0, "an unaligned start would validate here");
    h.advance_to(t(22 + 400));
    assert_eq!(h.r(ISR) & BUSY, BUSY);
}

/// The transmitter starts at the first prescaler cycle after the trigger (timing convention item 1b): a `TDR`
/// write in kernel cycle 15 starts the character in cycle 18 (cycles 6, 10, 14, 18 for an enable in cycle 6).
#[test]
fn the_transmitter_starts_on_the_prescaler_phase() {
    let mut h = running();
    h.w(PRESC, 2);
    h.w(AUTOCR, IDLEDIS | TECLREN);
    h.advance_to(t(6));
    h.w(CR1, TE | UE);
    h.advance_to(t(15));
    h.w(TDR, 0x55);
    h.advance_to(t(40));
    assert_eq!(h.sent(), [(t(18), BusDrive::Start(slow(0x55)))]);
}

/// TCBGT is set just after the end of a frame in smartcard mode and cleared by a `TDR` write; outside smartcard
/// mode a frame leaves it alone [RM0456 r7 §66.5.18 p.2791, §66.8.10 bit 25 p.2829]. The guard time before TC
/// is not modeled.
#[test]
fn tcbgt_is_set_at_the_frame_end_in_smartcard_mode_only() {
    let note = UsartWarning::ScenPartlyModeled;
    for (cr3, expected) in [(SCEN, isr::TCBGT), (0, 0)] {
        let mut h = running();
        h.w(CR3, cr3);
        h.w(AUTOCR, IDLEDIS | TECLREN);
        h.w(CR1, TE | UE);
        h.w(TDR, 0x55);
        assert_eq!(h.r(ISR) & isr::TCBGT, 0, "cleared by the TDR write");
        h.advance_to(t(1600));
        assert_eq!(h.r(ISR) & (isr::TC | isr::TCBGT), 0, "frame on the line");
        h.advance_to(t(1601));
        assert_eq!(h.r(ISR) & isr::TCBGT, expected, "SCEN {cr3:#x}");
        assert_eq!(h.warned(note), cr3 != 0);
    }
}

/// MSBFIRST sends the most significant frame bit first; with PCE the hardware sends the parity bit (the most
/// significant frame bit) first, which `Symbol` cannot express before v2, so the parity bit follows the data
/// bits and the configuration is reported (RM0456 r7 §66.8.3 bit 19 p.2814; docs/reference/interfaces/uart.md,
/// "Planned for v2").
#[test]
fn msbfirst_with_parity_sends_the_parity_after_the_data_and_warns() {
    let mut h = running();
    h.w(CR2, MSBFIRST);
    h.w(CR1, PCE | TE | UE);
    assert!(h.warned(UsartWarning::MsbfirstParityAfterData));
    h.w(TDR, 0x01);
    h.advance_to(t(3400));
    let frame = Symbol::Char {
        data: 0x40,
        parity_bit: Some(true),
        stop_ok: true,
        format: format(Parity::Even),
    };
    assert_eq!(h.sent(), [(t(1601), BusDrive::Start(frame))]);
}

/// A `TE` pulse during a frame: the character completes (no `Abort`), nothing starts while TE = 0 and the held
/// character follows an idle frame once TE is set again [RM0456 r7 §66.8.1 bit 3 note p.2809;
/// USART-041-te-toggle-idle-frame].
#[test]
fn a_te_pulse_during_a_frame_sends_an_idle_frame_before_the_held_character() {
    let mut h = running();
    h.w(CR1, TE | UE);
    h.advance_to(t(1700));
    h.w(TDR, 0x01);
    h.advance_to(t(1800));
    h.w(TDR, 0x02);
    h.advance_to(t(1701 + 480));
    h.w(CR1, UE);
    h.advance_to(t(3400));
    assert_eq!(h.sent(), [(t(1701), BusDrive::Start(ch(0x01)))]);
    assert_eq!(h.r(ISR) & isr::TXE, 0, "0x02 is held");
    h.w(CR1, TE | UE);
    h.advance_to(t(5100));
    assert_eq!(
        h.sent(),
        [
            (t(1701), BusDrive::Start(ch(0x01))),
            (t(5001), BusDrive::Start(ch(0x02)))
        ],
        "frame 1701..3301, idle frame 3401..5001, no Abort"
    );
}

/// A `TE` pulse while no frame is on the line: the idle frame precedes the next character as well.
#[test]
fn a_te_pulse_without_a_frame_sends_an_idle_frame_before_the_next_character() {
    let mut h = running();
    h.w(CR1, TE | UE);
    h.advance_to(t(1700));
    h.w(ICR, TCCF);
    h.w(CR1, UE);
    h.advance_to(t(1800));
    h.w(CR1, TE | UE);
    h.w(TDR, 0x03);
    h.advance_to(t(3500));
    assert_eq!(h.sent(), [(t(3401), BusDrive::Start(ch(0x03)))]);
}

/// The prescaler phase survives a kernel clock stop and resume (the cycle count freezes while the clock is
/// off, timelines.md "One source per clock": a clock turned off holds its count): with PRESC = 2 enabled in
/// kernel cycle 6, the clock off from cycle 20 to 33 (the count stays 20) and a `TDR` write in cycle 36
/// (count 23), the character starts at count 26 = 6 + 5 * 4.
#[test]
fn the_prescaler_phase_survives_a_kernel_clock_stop() {
    let mut h = running();
    h.w(PRESC, 2);
    h.w(AUTOCR, IDLEDIS | TECLREN);
    h.advance_to(t(6));
    h.w(CR1, TE | UE);
    h.advance_to(t(20));
    h.clock(None);
    h.advance_to(t(33));
    h.clock(Some(mhz16()));
    h.advance_to(t(36));
    h.w(TDR, 0x55);
    h.advance_to(t(60));
    assert_eq!(h.sent(), [(t(39), BusDrive::Start(slow(0x55)))]);
}

/// A reception cut by a frequency change ends on the prescaler phase: its idle count (one frame) and its
/// receiver timeout count (RTOR = 5 bit times, one kc more) start at the first cycle at or after the change,
/// count 402 = 6 + 99 * 4 for a change in cycle 400, then run at the new frequency (32 MHz: 2 counts per kc).
#[test]
fn a_cut_reception_starts_its_counts_on_the_prescaler_phase() {
    const RTOEN: u32 = 1 << 23;
    const RTOR: u32 = 0x14;
    let count = |n: u64| Instant::from_ps(400 * KC_PS + (n - 400) * 31_250);
    let mut h = running();
    h.w(PRESC, 2);
    h.w(CR2, RTOEN);
    h.w(RTOR, 5);
    h.advance_to(t(6));
    h.w(CR1, RE | UE);
    deliver(&mut h, 21 + 320, slow(0x55));
    h.advance_to(t(400));
    h.clock(Freq::hz(32_000_000).ok());
    for (n, rtof, idle) in [
        (3605, 0, 0),
        (3606, isr::RTOF, 0),
        (6801, isr::RTOF, 0),
        (6802, isr::RTOF, isr::IDLE),
    ] {
        h.advance_to(count(n));
        let flags = h.r(ISR);
        assert_eq!(flags & isr::RTOF, rtof, "RTOF at count {n}");
        assert_eq!(flags & isr::IDLE, idle, "IDLE at count {n}");
    }
}

/// A frame cut by a clock change was not "transmitted correctly": TC is set at its end, TCBGT is not
/// [RM0456 r7 §66.8.10 bit 25 p.2829]. HW-CHECK. The cut runs in the clock's reaction, 1 ps after the change.
#[test]
fn a_cut_frame_sets_tc_but_not_tcbgt_in_smartcard_mode() {
    let mut h = running();
    h.w(CR3, SCEN);
    h.w(AUTOCR, IDLEDIS | TECLREN);
    h.w(CR1, TE | UE);
    h.w(TDR, 0x55);
    h.advance_to(t(800));
    h.clock(Freq::hz(32_000_000).ok());
    h.settle();
    let flags = h.r(ISR);
    assert_eq!(flags & (isr::TC | isr::TCBGT), isr::TC);
}

/// `RQR.TXFRQ` drops the character waiting in `TDR` (TXE set, the frame on the line completes) and `RQR.RXFRQ`
/// the received one (RXNE cleared) (USART-059-txfrq-no-fifo, USART-067-rxfrq-discard).
#[test]
fn the_flush_requests_drop_the_waiting_and_the_received_character() {
    const RXFRQ: u32 = 1 << 3;
    const TXFRQ: u32 = 1 << 4;
    let mut h = running();
    h.w(CR1, TE | RE | UE);
    h.advance_to(t(1700));
    h.w(TDR, 0x01);
    h.advance_to(t(1800));
    h.w(TDR, 0x02);
    assert_eq!(h.r(ISR) & isr::TXE, 0, "0x02 waits");
    h.w(RQR, TXFRQ);
    assert_eq!(h.r(ISR) & isr::TXE, isr::TXE);
    deliver(&mut h, 1880, ch(0x11));
    h.advance_to(t(5000));
    assert_eq!(h.sent(), [(t(1701), BusDrive::Start(ch(0x01)))]);
    assert_eq!(h.r(ISR) & isr::RXNE, isr::RXNE);
    h.w(RQR, RXFRQ);
    assert_eq!(h.r(ISR) & isr::RXNE, 0);
}

/// A `TDR` write while the transmit queue is full replaces the waiting character, with a warning (P12); with the
/// FIFO it is dropped.
#[test]
fn a_tdr_write_into_a_full_queue_is_reported() {
    for fifo in [0, FIFOEN] {
        let mut h = running();
        h.w(CR1, fifo | TE | UE);
        h.advance_to(t(1700));
        h.w(TDR, 0x01);
        h.advance_to(t(1800));
        let depth = if fifo == 0 { 1 } else { 8 };
        for value in 0..depth {
            h.w(TDR, 0x10 + value);
        }
        h.w(TDR, 0x30);
        assert_eq!(h.count(UsartWarning::TdrWhileFull), 1, "FIFOEN {fifo:#x}");
        h.advance_to(t(1701 + 1600 + 10));
        let second = if fifo == 0 { 0x30 } else { 0x10 };
        assert_eq!(h.sent()[1], (t(1701 + 1600), BusDrive::Start(ch(second))));
    }
}

/// `UE` cleared during a character cuts it with `Abort` in the write's instant (USART-017-ue-clear-stops).
#[test]
fn ue_cleared_during_a_character_aborts_it() {
    let mut h = running();
    h.w(CR1, TE | UE);
    h.advance_to(t(1700));
    h.w(TDR, 0x55);
    h.advance_to(t(2000));
    h.w(CR1, 0);
    assert_eq!(
        h.sent(),
        [
            (t(1701), BusDrive::Start(ch(0x55))),
            (t(2000), BusDrive::Abort)
        ]
    );
}

/// A break is 13 bit times low with `LINEN` (USART-051-break-transmit).
#[test]
fn a_lin_break_is_13_bits() {
    const LINEN: u32 = 1 << 14;
    let mut h = running();
    h.w(CR2, LINEN);
    h.w(CR1, TE | UE);
    h.advance_to(t(1700));
    h.w(RQR, SBKRQ);
    h.advance_to(t(1800));
    let brk = Symbol::Break {
        bits: 13,
        bit_time: format(Parity::None).bit_time,
    };
    assert_eq!(h.sent(), [(t(1701), BusDrive::Start(brk))]);
}

/// `DATAINV` inverts the data bits and the parity bit on the line both ways: 0x0F is sent as 0xF0 and 0xF0
/// received as 0x0F; with even parity, 0x01 (parity bit 1) is sent as 0x7E with parity bit 0.
#[test]
fn datainv_inverts_the_data_both_ways() {
    const DATAINV: u32 = 1 << 18;
    let mut h = running();
    h.w(CR2, DATAINV);
    h.w(CR1, TE | RE | UE);
    h.advance_to(t(1700));
    h.w(TDR, 0x0F);
    deliver(&mut h, 1880, ch(0xF0));
    h.advance_to(t(3400));
    assert_eq!(h.sent(), [(t(1701), BusDrive::Start(ch(0xF0)))]);
    assert_eq!(h.r(RDR), 0x0F);
    let mut h = running();
    h.w(CR2, DATAINV);
    h.w(CR1, PCE | TE | UE);
    h.w(TDR, 0x01);
    h.advance_to(t(1700));
    let frame = Symbol::Char {
        data: 0x7E,
        parity_bit: Some(false),
        stop_ok: true,
        format: format(Parity::Even),
    };
    assert_eq!(h.sent(), [(t(1601), BusDrive::Start(frame))]);
}

/// With `OVRDIS` a character that finds `RDR` full replaces it without ORE (USART-073-ovrdis-no-overrun).
#[test]
fn ovrdis_overwrites_rdr_without_ore() {
    const OVRDIS: u32 = 1 << 12;
    let mut h = running();
    h.w(CR3, OVRDIS);
    h.w(CR1, RE | UE);
    deliver(&mut h, 1880, ch(0x11));
    deliver(&mut h, 3800, ch(0x22));
    h.advance_to(t(6000));
    assert_eq!(h.r(ISR) & (isr::RXNE | isr::ORE), isr::RXNE);
    assert_eq!(h.r(RDR), 0x22);
}

/// With `DDRE` the receive DMA request is masked while the character's error flag is set, and comes once it is
/// cleared (USART-090-ddre-1-errors).
#[test]
fn ddre_masks_the_receive_request_while_an_error_is_set() {
    const DDRE: u32 = 1 << 13;
    const PECF: u32 = 1;
    let mut h = running();
    h.w(CR3, DMAR | DDRE);
    h.w(CR1, RE | PCE | UE);
    let bad = Symbol::Char {
        data: 0x01,
        parity_bit: Some(false),
        stop_ok: true,
        format: format(Parity::Even),
    };
    deliver(&mut h, 1880, bad);
    h.advance_to(t(3400));
    assert_eq!(h.r(ISR) & (isr::PE | isr::RXNE), isr::PE | isr::RXNE);
    assert_eq!(h.dma_rx(), DmaRequest::from(Level::Low));
    h.w(0x20, PECF);
    assert_eq!(h.dma_rx(), DmaRequest::from(Level::High));
}

/// `OVER8` with a bit time under 8 kc is taken as given, with a warning at `UE` 0 → 1 (P10).
#[test]
fn over8_with_a_short_bit_time_is_reported() {
    const OVER8: u32 = 1 << 15;
    let mut h = running();
    h.w(BRR, 0x05);
    h.w(CR1, OVER8 | UE);
    assert!(h.warned(UsartWarning::Over8BrrAsGiven));
}
