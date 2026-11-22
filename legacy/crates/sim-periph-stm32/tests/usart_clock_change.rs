//! USART-127-clock-change-tx-char..USART-143-partner-truncated: a character in flight when the kernel clock changes or stops (item A-usart-clock-change,
//! crates/sim-periph-stm32/spec/usart/spec.md "Kernel clock change or stop mid-character", crates/sim-periph-stm32/spec/usart/tests.md "Kernel clock change").
//! A test binary of its own because the files of tests/usart/ are frozen; it reuses their fixture.
//!
//! Units: `u` = one cycle of the fixture's 16 MHz kernel clock (62.5 ns, `KC_PS`), the unit of `Fx::at`. Frames are
//! 8N1 at BRR = 0x00A0 (Tbit = 160 kc, frame 1600 kc). The new clocks are 32 MHz (kc = 31 250 ps, Tbit = 5 us)
//! and 8 MHz (kc = 125 ns, Tbit = 20 us). "`t_c` + 1 ps" is the instant the USART takes the change (its reaction to
//! the root-sampled `kernel_clock`, spec.md "Input sampling"): a cut's `Abort` carries it, and a read after the run to
//! it sees the effects of the change.

#[path = "usart/fixture.rs"]
#[expect(
    dead_code,
    reason = "shared fixture of the usart test binary; this binary uses a part of it"
)]
mod fixture;
#[path = "usart/regs.rs"]
#[expect(
    dead_code,
    reason = "shared register constants of the usart test binary; this binary uses a part of them"
)]
mod regs;

use fixture::{Fx, KC_PS, READY, brk, ch, chr, fmt, hz, mhz16};
use regs::{B_BUSY, B_FE, B_RXNE, B_TC, FECF, ICR, ISR, RDR, RE, RQR, SBKRQ, TDR, TE};
use sim_iface::{
    BitTime, BusDrive, Format, Level as LineLevel, Received, Symbol, Truncated, decode,
};
use sim_periph::{Freq, Instant, Reset};
use sim_periph_stm32::regs::usart_v4::UsartInstance;

/// `u` units plus `ps` picoseconds.
const fn at(u: u64, ps: u64) -> Instant {
    Instant::from_ps(u * KC_PS + ps)
}

/// One kc of the 32 MHz clock, in picoseconds.
const KC32_PS: u64 = 31_250;

/// The ISR value after reset on USART1 (USART-007-isr-reset-usart).
const ISR_RESET: u32 = 0x0280_00C0;

fn clock32() -> Freq {
    hz(32_000_000)
}

fn clock8() -> Freq {
    hz(8_000_000)
}

fn clock16() -> Freq {
    mhz16()
}

/// `fmt` (8N1) with the bit time of 160 kc of `freq` Hz.
fn fmt_of(freq: u64) -> Format {
    let Ok(bit_time) = BitTime::of_clock(hz(freq), std::num::NonZeroU32::MIN.saturating_add(159))
    else {
        panic!("160 kc of {freq} Hz is not a bit time")
    };
    Format { bit_time, ..fmt() }
}

/// A transmitter (TE) that sends `data` from the first TDR write at ready. Returns the fixture and `t_S` (u).
fn sending(id: &'static str, data: u32) -> (Fx, u64) {
    let mut fx = Fx::new(id);
    let t0 = fx.setup(TE);
    fx.at(t0 + READY);
    fx.w(TDR, data);
    fx.adv(1);
    let t_s = fx.t_s(1);
    (fx, t_s)
}

/// uart.md rule 7 on what the USART put on `line_drive`: no `Start` inside the duration of the character in
/// flight (a start exactly at its end is accepted) and none in the instant of an own `Abort` that came before it.
#[track_caller]
fn line_is_legal(fx: &Fx) {
    let mut in_flight: Option<Instant> = None;
    let mut aborted_at: Option<Instant> = None;
    for (time, drive) in fx.tx() {
        match drive {
            BusDrive::Start(symbol) => {
                assert!(
                    in_flight.is_none_or(|end| time >= end),
                    "{}: uart.md rule 7: Start at {time:?} inside the character in flight until {in_flight:?}\n  tx() = {:?}",
                    fx.id(),
                    fx.tx()
                );
                assert!(
                    aborted_at != Some(time),
                    "{}: uart.md rule 7: Start at {time:?} in the instant of an own Abort\n  tx() = {:?}",
                    fx.id(),
                    fx.tx()
                );
                in_flight = symbol.duration().and_then(|d| time.checked_add(d));
            }
            BusDrive::Abort => {
                in_flight = None;
                aborted_at = Some(time);
            }
            BusDrive::Reply(_) => {}
        }
    }
}

/// Asserts that the `Abort`s on `line_drive` are exactly at `want` and the line is legal.
#[track_caller]
fn aborts_are(fx: &Fx, want: &[Instant]) {
    assert_eq!(
        fx.aborts(),
        want,
        "{}: Aborts on line_drive\n  tx() = {:?}",
        fx.id(),
        fx.tx()
    );
    line_is_legal(fx);
}

/// Asserts the number of `Start`s so far.
#[track_caller]
fn starts_are(fx: &Fx, n: usize) {
    assert_eq!(
        fx.starts().len(),
        n,
        "{}: number of Starts\n  tx() = {:?}",
        fx.id(),
        fx.tx()
    );
}

/// Asserts that `Start` #`n` is `want` at `time`.
#[track_caller]
fn start_is(fx: &Fx, n: usize, time: Instant, want: Symbol) {
    assert_eq!(
        fx.start(n),
        (time, want),
        "{}: Start #{n}\n  tx() = {:?}",
        fx.id(),
        fx.tx()
    );
}

#[test]
fn usart_127_tx_cut_on_change() {
    let (mut fx, t_s) = sending("USART-127-clock-change-tx-char", 0x55);
    let t_c = t_s + 480;
    fx.at(t_c);
    fx.kernel_clock(clock32());
    fx.at_time(at(t_c, 1));
    aborts_are(&fx, &[at(t_c, 1)]);
    fx.at(t_s + 5000);
    aborts_are(&fx, &[at(t_c, 1)]);
    starts_are(&fx, 1);
}

#[test]
fn usart_127_tx_cut_on_change_slower() {
    let (mut fx, t_s) = sending("USART-127-clock-change-tx-char (slower clock)", 0x55);
    let t_c = t_s + 1200;
    fx.at(t_c);
    fx.kernel_clock(clock8());
    fx.at_time(at(t_c, 1));
    aborts_are(&fx, &[at(t_c, 1)]);
}

#[test]
fn usart_128_tx_break_cut_on_change() {
    let mut fx = Fx::new("USART-128-clock-change-tx-break");
    let t0 = fx.setup(TE);
    fx.at(t0 + READY);
    fx.w(RQR, SBKRQ);
    fx.adv(1);
    let t_b = fx.t_s(1);
    fx.symbol_is(1, brk(10));
    let t_c = t_b + 480;
    fx.at(t_c);
    fx.kernel_clock(clock32());
    fx.at_time(at(t_c, 1));
    aborts_are(&fx, &[at(t_c, 1)]);
}

#[test]
fn usart_129_tx_complete_at_end_instant() {
    // The change instant is the end instant of the character (t_S + 1600 u): complete, no Abort, TC at that instant.
    let (mut fx, t_s) = sending(
        "USART-129-clock-change-at-end (change at the end instant)",
        0x55,
    );
    let end = t_s + 1600;
    fx.at(end - 1);
    fx.flag("TC", B_TC, false);
    fx.at(end);
    fx.flag("TC", B_TC, true);
    fx.kernel_clock(clock32());
    aborts_are(&fx, &[]);
    fx.at(end + 100);
    fx.w(TDR, 0x66);
    fx.at_time(at(end + 100, KC32_PS));
    start_is(
        &fx,
        2,
        at(end + 100, KC32_PS),
        chr(0x66, None, true, fmt_of(32_000_000)),
    );
    aborts_are(&fx, &[]);
    // Control: one kc earlier the character is still in flight.
    let (mut fx, t_s) = sending(
        "USART-129-clock-change-at-end (change one kc before the end instant)",
        0x55,
    );
    let t_c = t_s + 1599;
    fx.at(t_c);
    fx.kernel_clock(clock32());
    fx.at_time(at(t_c, 1));
    aborts_are(&fx, &[at(t_c, 1)]);
}

#[test]
fn usart_130_tx_start_in_change_instant() {
    // Character 2 starts back to back in the change instant on the old clock: it is in flight when the USART takes
    // the change 1 ps later and is cut there (Start at the change, Abort 1 ps later, before its start-bit middle, so
    // a partner on a High line sees nothing, specs/planned/interfaces/uart.md "Rules" 3); TC after the cut.
    let (mut fx, t_s) = sending("USART-130-back-to-back-clock", 0x55);
    fx.at(t_s + 100);
    fx.w(TDR, 0x66);
    let end = t_s + 1600;
    fx.at(end);
    fx.start_is(2, end, ch(0x66));
    fx.kernel_clock(clock32());
    fx.at_time(at(end, 1));
    assert_eq!(
        fx.tx(),
        [
            (at(t_s, 0), BusDrive::Start(ch(0x55))),
            (at(end, 0), BusDrive::Start(ch(0x66))),
            (at(end, 1), BusDrive::Abort),
        ],
        "{}: tx()",
        fx.id()
    );
    fx.flag("TC", B_TC, true);
    fx.at(end + 5000);
    starts_are(&fx, 2);
}

#[test]
fn usart_131_tx_tc_after_cut() {
    let (mut fx, t_s) = sending("USART-131-cut-frame-no-data", 0x55);
    let t_c = t_s + 480;
    fx.at(t_c - 1);
    fx.flag("TC", B_TC, false);
    fx.at(t_c);
    fx.kernel_clock(clock32());
    fx.at_time(at(t_c, 1));
    fx.flag("TC", B_TC, true);
}

#[test]
fn usart_132_tx_next_character_after_cut() {
    // 16 -> 32 MHz: without the cut the next character would start inside the old character (rule 7).
    let (mut fx, t_s) = sending("USART-132-cut-frame-data-waits", 0x11);
    fx.at(t_s + 100);
    fx.w(TDR, 0x22);
    let t_c = t_s + 480;
    fx.at(t_c);
    fx.kernel_clock(clock32());
    let t_n = at(t_c, KC32_PS);
    // Whatever the next Start is, it must not fall inside character 1 (which lasts until t_S + 1600 u).
    fx.at(t_c + 700);
    line_is_legal(&fx);
    aborts_are(&fx, &[at(t_c, 1)]);
    start_is(&fx, 2, t_n, chr(0x22, None, true, fmt_of(32_000_000)));
    let frame = 1600 * KC32_PS;
    fx.at_time(Instant::from_ps(t_n.as_ps() + frame - KC32_PS));
    // (frame ends at t_c + 800.5 u; the check above was made at t_c + 700 u)
    fx.flag("TC", B_TC, false);
    fx.at_time(Instant::from_ps(t_n.as_ps() + frame));
    fx.flag("TC", B_TC, true);
    starts_are(&fx, 2);
    line_is_legal(&fx);
}

#[test]
fn usart_133_tx_free_after_cut() {
    let (mut fx, t_s) = sending("USART-133-transmitter-free-after-cut", 0x55);
    let t_c = t_s + 480;
    fx.at(t_c);
    fx.kernel_clock(clock32());
    let t_w = t_c + 100;
    fx.at(t_w);
    fx.w(TDR, 0x66);
    let t_n = at(t_w, KC32_PS);
    fx.at_time(t_n);
    start_is(&fx, 2, t_n, chr(0x66, None, true, fmt_of(32_000_000)));
    aborts_are(&fx, &[at(t_c, 1)]);
}

#[test]
fn usart_134_tx_cut_on_stop() {
    let (mut fx, t_s) = sending("USART-134-clock-stop-tx", 0x55);
    let t_o = t_s + 480;
    fx.at(t_o);
    fx.kernel_clock(None);
    fx.at_time(at(t_o, 1));
    aborts_are(&fx, &[at(t_o, 1)]);
    fx.at(t_o + 50_000);
    aborts_are(&fx, &[at(t_o, 1)]);
}

#[test]
fn usart_135_tx_resume_ends_character() {
    let (mut fx, t_s) = sending("USART-135-cut-frame-incomplete", 0x55);
    let t_o = t_s + 480;
    fx.at(t_o);
    fx.kernel_clock(None);
    // Stopped (USART-126-kc-time-base): the character stays incomplete, far beyond the time it would have ended.
    fx.at(t_o + 20_000 - 1);
    fx.flag("TC", B_TC, false);
    starts_are(&fx, 1);
    let t_u = t_o + 20_000;
    fx.at(t_u);
    fx.kernel_clock(clock16());
    fx.at_time(at(t_u, 1));
    fx.flag("TC", B_TC, true);
    fx.at(t_u + 5000);
    starts_are(&fx, 1);
    aborts_are(&fx, &[at(t_o, 1)]);
}

#[test]
fn usart_136_tx_next_character_after_resume() {
    let (mut fx, t_s) = sending("USART-136-clock-resume-tx", 0x11);
    fx.at(t_s + 100);
    fx.w(TDR, 0x22);
    let t_o = t_s + 480;
    fx.at(t_o);
    fx.kernel_clock(None);
    fx.at(t_o + 20_000 - 1);
    starts_are(&fx, 1);
    let t_u = t_o + 20_000;
    fx.at(t_u);
    fx.kernel_clock(clock32());
    let t_n = at(t_u, KC32_PS);
    fx.at_time(t_n);
    start_is(&fx, 2, t_n, chr(0x22, None, true, fmt_of(32_000_000)));
    aborts_are(&fx, &[at(t_o, 1)]);
}

#[test]
fn usart_137_tx_stop_then_reset() {
    let (mut fx, t_s) = sending("USART-137-reset-while-cut", 0x55);
    let t_o = t_s + 480;
    fx.at(t_o);
    fx.kernel_clock(None);
    let t_x = t_o + 1000;
    fx.at(t_x);
    fx.reset(Reset::Asserted);
    fx.adv(1);
    fx.reset(Reset::Released);
    aborts_are(&fx, &[at(t_o, 1)]);
    let t_u = t_x + 2000;
    fx.at(t_u);
    fx.kernel_clock(clock16());
    fx.at(t_u + 5000);
    fx.is(ISR, ISR_RESET);
    starts_are(&fx, 1);
    aborts_are(&fx, &[at(t_o, 1)]);
    // The transmitter works from the reset state.
    let t0 = fx.setup(TE);
    fx.at(t0 + READY);
    fx.w(TDR, 0x77);
    fx.adv(1);
    starts_are(&fx, 2);
    fx.symbol_is(2, ch(0x77));
    aborts_are(&fx, &[at(t_o, 1)]);
}

/// A receiver (RE) that gets `symbol` from ready. Returns the fixture and `t_r` (u).
fn receiving(id: &'static str, symbol: Symbol) -> (Fx, u64) {
    let mut fx = Fx::new(id);
    let t0 = fx.setup(RE);
    let t_r = t0 + READY;
    fx.rx(t_r, symbol);
    (fx, t_r)
}

/// Asserts RXNE, FE and BUSY in the ISR read now.
#[track_caller]
fn rx_flags_are(fx: &mut Fx, rxne: bool, fe: bool, busy: bool) {
    let isr = fx.r(ISR);
    fx.bit_is("RXNE", isr, B_RXNE, rxne);
    fx.bit_is("FE", isr, B_FE, fe);
    fx.bit_is("BUSY", isr, B_BUSY, busy);
}

#[test]
fn usart_138_rx_corrupted_on_change() {
    for (id, symbol) in [
        ("USART-138-clock-change-rx (character)", ch(0x55)),
        ("USART-138-clock-change-rx (break)", brk(10)),
    ] {
        let (mut fx, t_r) = receiving(id, symbol);
        let t_c = t_r + 480;
        fx.at(t_c - 1);
        rx_flags_are(&mut fx, false, false, true);
        fx.at(t_c);
        fx.kernel_clock(clock8());
        fx.at_time(at(t_c, 1));
        rx_flags_are(&mut fx, true, true, false);
    }
}

#[test]
fn usart_138_rx_change_in_start_bit() {
    // `ch(0x55)` from t_r is delivered at its start-bit middle, t_r + 80 u. A change at or after the start edge and
    // before the delivery corrupts it, and the receiver ends it in the delivery instant.
    for (id, after_edge) in [
        (
            "USART-138-clock-change-rx (change in the first half bit)",
            40,
        ),
        ("USART-138-clock-change-rx (change at the start edge)", 0),
    ] {
        let mut fx = Fx::new(id);
        let t_r = fx.setup(RE) + READY;
        fx.at(t_r + after_edge);
        fx.kernel_clock(clock8());
        fx.at(t_r + 79);
        rx_flags_are(&mut fx, false, false, false);
        fx.rx(t_r, ch(0x55));
        fx.at_time(at(t_r + 80, 1));
        rx_flags_are(&mut fx, true, true, false);
    }
    // Control: the change one new kc (2 u) before the start edge; the partner sends at the new bit time (20 us),
    // and its start edge falls on a new kc edge: RXNE at t_r + 1540 kc of 8 MHz (3080 u), the character intact.
    let mut fx = Fx::new("USART-138-clock-change-rx (change before the start edge)");
    let t_r = fx.setup(RE) + READY;
    fx.at(t_r - 2);
    fx.kernel_clock(clock8());
    fx.rx(t_r, chr(0x3C, None, true, fmt_of(8_000_000)));
    fx.at(t_r + 3078);
    rx_flags_are(&mut fx, false, false, true);
    fx.at(t_r + 3080);
    rx_flags_are(&mut fx, true, false, false);
    fx.is(RDR, 0x3C);
}

#[test]
fn usart_139_rx_complete_at_end_instant() {
    // The change instant is the RXNE instant (t_r + 1540 u): the character is complete and intact.
    let (mut fx, t_r) = receiving(
        "USART-139-clock-change-after-rxne (change at the RXNE instant)",
        ch(0x55),
    );
    let d = t_r + 1540;
    fx.at(d - 1);
    rx_flags_are(&mut fx, false, false, true);
    fx.at(d);
    fx.kernel_clock(clock8());
    fx.at_time(at(d, 1));
    rx_flags_are(&mut fx, true, false, false);
    fx.is(RDR, 0x55);
    // Control: one kc earlier the reception is still in flight.
    let (mut fx, t_r) = receiving(
        "USART-139-clock-change-after-rxne (change one kc before the RXNE instant)",
        ch(0x55),
    );
    let t_c = t_r + 1539;
    fx.at(t_c);
    fx.kernel_clock(clock8());
    fx.at_time(at(t_c, 1));
    rx_flags_are(&mut fx, true, true, false);
}

#[test]
fn usart_140_rx_free_after_change() {
    // 16 -> 8 MHz: without the end of the reception in the change instant the receiver would stay busy until
    // t_r + 2600 u and miss the next character, which starts at the partner's end instant t_r + 1600 u and has the
    // bit time of the new clock (20 us).
    let (mut fx, t_r) = receiving("USART-140-receiver-free-after-cut", ch(0x55));
    let t_c = t_r + 480;
    fx.at(t_c);
    fx.kernel_clock(clock8());
    fx.at_time(at(t_c, 1));
    fx.flag("BUSY (the receiver is free)", B_BUSY, false);
    fx.r(RDR);
    fx.w(ICR, FECF);
    let t_r2 = t_r + 1600;
    fx.rx(t_r2, chr(0x3C, None, true, fmt_of(8_000_000)));
    // RXNE at t_r2 + 1540 kc of 8 MHz (= 3080 u).
    fx.at(t_r2 + 3080 - 2);
    rx_flags_are(&mut fx, false, false, true);
    fx.at(t_r2 + 3080);
    rx_flags_are(&mut fx, true, false, false);
    fx.is(RDR, 0x3C);
}

#[test]
fn usart_141_rx_resume_ends_character() {
    let (mut fx, t_r) = receiving("USART-141-clock-off-rx", ch(0x55));
    let t_o = t_r + 480;
    fx.at(t_o);
    fx.kernel_clock(None);
    // Stopped (USART-126-kc-time-base): the reception stays unfinished, far beyond its end.
    fx.at(t_o + 20_000 - 1);
    rx_flags_are(&mut fx, false, false, true);
    let t_u = t_o + 20_000;
    fx.at(t_u);
    fx.kernel_clock(clock16());
    fx.at_time(at(t_u, 1));
    rx_flags_are(&mut fx, true, true, false);
}

#[test]
fn usart_141_rx_stop_in_start_bit() {
    // `ch(0x55)` from t_r is delivered at its start-bit middle, t_r + 80 u. The clock runs at the start edge, so the
    // symbol is in flight; a stop before the delivery leaves it unfinished, BUSY unset (no start bit validated,
    // USART-076-busy-flag at t_r + 100 u), until the resume corrupts it.
    for (id, after_edge) in [
        ("USART-141-clock-off-rx (stop in the first half bit)", 40),
        ("USART-141-clock-off-rx (stop at the start edge)", 0),
    ] {
        let mut fx = Fx::new(id);
        let t_r = fx.setup(RE) + READY;
        fx.at(t_r + after_edge);
        fx.kernel_clock(None);
        fx.rx(t_r, ch(0x55));
        fx.at(t_r + 20_000 - 1);
        rx_flags_are(&mut fx, false, false, false);
        let t_u = t_r + 20_000;
        fx.at(t_u);
        fx.kernel_clock(clock16());
        fx.at_time(at(t_u, 1));
        rx_flags_are(&mut fx, true, true, false);
    }
    // Stopped and resumed before the delivery: the symbol ends as corrupted in the delivery instant.
    let mut fx = Fx::new("USART-141-clock-off-rx (stop and resume in the first half bit)");
    let t_r = fx.setup(RE) + READY;
    fx.at(t_r + 20);
    fx.kernel_clock(None);
    fx.at(t_r + 40);
    fx.kernel_clock(clock16());
    fx.at(t_r + 79);
    rx_flags_are(&mut fx, false, false, false);
    fx.rx(t_r, ch(0x55));
    fx.at_time(at(t_r + 80, 1));
    rx_flags_are(&mut fx, true, true, false);
}

/// Asserts that the `ch(0x55)` from `t_r` left no flag, then that `ch(0x3C)` from `t_r + 1600` u (the end of the
/// first frame) is received intact: RXNE at its start edge + 1540 u (USART-065-rdr-load).
#[track_caller]
fn unseen_then_free(fx: &mut Fx, t_r: u64) {
    fx.at(t_r + 1599);
    rx_flags_are(fx, false, false, false);
    let t_r2 = t_r + 1600;
    fx.rx(t_r2, ch(0x3C));
    fx.at(t_r2 + 1539);
    rx_flags_are(fx, false, false, true);
    fx.at(t_r2 + 1540);
    rx_flags_are(fx, true, false, false);
    fx.is(RDR, 0x3C);
}

#[test]
fn usart_141_rx_resume_in_start_bit() {
    // The clock is off at the start edge of `ch(0x55)` from t_r (delivered at t_r + 80 u) and comes on at or after
    // it, before the delivery: the receiver sampled no falling edge and does not receive the symbol.
    for after_edge in [40, 0] {
        let mut fx = Fx::unclocked(
            "USART-141-clock-off-rx (first start in the start bit)",
            UsartInstance::Usart1,
        );
        let t_r = fx.setup(RE) + READY;
        fx.at(t_r + after_edge);
        fx.kernel_clock(clock16());
        fx.rx(t_r, ch(0x55));
        unseen_then_free(&mut fx, t_r);

        let mut fx = Fx::new("USART-141-clock-off-rx (resume in the start bit)");
        let t_r = fx.setup(RE) + READY;
        fx.at(t_r - 100);
        fx.kernel_clock(None);
        fx.at(t_r + after_edge);
        fx.kernel_clock(clock16());
        fx.rx(t_r, ch(0x55));
        unseen_then_free(&mut fx, t_r);
    }
    // Control: the clock comes on one kc before the start edge: the character is received intact.
    let mut fx = Fx::unclocked(
        "USART-141-clock-off-rx (first start before the start edge)",
        UsartInstance::Usart1,
    );
    let t_r = fx.setup(RE) + READY;
    fx.at(t_r - 1);
    fx.kernel_clock(clock16());
    fx.rx(t_r, ch(0x55));
    fx.at(t_r + 1539);
    rx_flags_are(&mut fx, false, false, true);
    fx.at(t_r + 1540);
    rx_flags_are(&mut fx, true, false, false);
    fx.is(RDR, 0x55);
}

#[test]
fn usart_141_rx_toggles_in_start_bit() {
    // The limit of USART-141: with both the last stop and the last resume between the start edge t_r and the
    // delivery (t_r + 80 u), the earlier of the two decides the clock's state at t_r, with one warning.
    // Off at t_r - 100, on at t_r + 20, off at t_r + 40, on at t_r + 60: the last stop (t_r + 40) is the earlier,
    // so the clock counts as running at t_r; it runs at the delivery, so the symbol ends corrupted there.
    let mut fx =
        Fx::new("USART-141-clock-off-rx (off at the edge, three toggles in the first half bit)");
    let t_r = fx.setup(RE) + READY;
    fx.at(t_r - 100);
    fx.kernel_clock(None);
    for (after_edge, clock) in [(20, Some(clock16())), (40, None), (60, Some(clock16()))] {
        fx.at(t_r + after_edge);
        fx.kernel_clock(clock);
    }
    fx.at(t_r + 79);
    rx_flags_are(&mut fx, false, false, false);
    let before = fx.nwarn();
    fx.rx(t_r, ch(0x55));
    fx.at_time(at(t_r + 80, 2));
    fx.new_warnings(before, 1, "the delivery");
    rx_flags_are(&mut fx, true, true, false);

    // On before t_r, off at t_r + 20, on at t_r + 40, off at t_r + 60: the last resume (t_r + 40) is the earlier, so
    // the clock counts as off at t_r: the symbol is not received, and the resume does not end it.
    let mut fx =
        Fx::new("USART-141-clock-off-rx (on at the edge, three toggles in the first half bit)");
    let t_r = fx.setup(RE) + READY;
    for (after_edge, clock) in [(20, None), (40, Some(clock16())), (60, None)] {
        fx.at(t_r + after_edge);
        fx.kernel_clock(clock);
    }
    let before = fx.nwarn();
    fx.rx(t_r, ch(0x55));
    fx.at_time(at(t_r + 80, 2));
    fx.new_warnings(before, 1, "the delivery");
    let t_u = t_r + 1000;
    fx.at(t_u);
    fx.kernel_clock(clock16());
    fx.at_time(at(t_u, 1));
    rx_flags_are(&mut fx, false, false, false);
    unseen_then_free(&mut fx, t_r);

    // Control: only a resume after the edge (off at t_r - 100, on at t_r + 20): the state at t_r is known, no
    // warning.
    let mut fx = Fx::new("USART-141-clock-off-rx (one resume in the first half bit, no warning)");
    let t_r = fx.setup(RE) + READY;
    fx.at(t_r - 100);
    fx.kernel_clock(None);
    fx.at(t_r + 20);
    fx.kernel_clock(clock16());
    let before = fx.nwarn();
    fx.rx(t_r, ch(0x55));
    fx.at_time(at(t_r + 80, 2));
    fx.new_warnings(before, 0, "the delivery");
    unseen_then_free(&mut fx, t_r);
}

#[test]
fn usart_142_unchanged_clock_is_no_change() {
    // The same frequency delivered again changes nothing: the character is neither cut nor corrupted ...
    let (mut fx, t_s) = sending("USART-142-clock-unchanged (TX)", 0x55);
    fx.at(t_s + 400);
    fx.kernel_clock(clock16());
    fx.at(t_s + 1599);
    fx.flag("TC", B_TC, false);
    fx.at(t_s + 1600);
    fx.flag("TC", B_TC, true);
    aborts_are(&fx, &[]);
    // ... while a real change in the next character still cuts it (control).
    fx.at(t_s + 1700);
    fx.w(TDR, 0x66);
    fx.adv(1);
    let t_s2 = fx.t_s(2);
    fx.at(t_s2 + 480);
    fx.kernel_clock(clock32());
    fx.at_time(at(t_s2 + 480, 1));
    aborts_are(&fx, &[at(t_s2 + 480, 1)]);

    let (mut fx, t_r) = receiving("USART-142-clock-unchanged (RX)", ch(0x55));
    fx.at(t_r + 400);
    fx.kernel_clock(clock16());
    fx.at(t_r + 1540);
    rx_flags_are(&mut fx, true, false, false);
    fx.is(RDR, 0x55);
    let t_next = t_r + 1700;
    fx.rx(t_next, ch(0x66));
    fx.at(t_next + 480);
    fx.kernel_clock(clock8());
    fx.at_time(at(t_next + 480, 1));
    rx_flags_are(&mut fx, true, true, false);
}

#[test]
fn usart_143_partner_view_of_cut_character() {
    // 0x55 is cut at t_S + 480 u: the start bit, d0 and d1 have their middle at or before the abort (3 bits). A
    // partner whose line reads Low from there on (uart.md rule 6) samples d0 = 1, d1 = 0, then Low: data 0x01 and a
    // framing error (stop bit Low).
    let (mut fx, t_s) = sending("USART-143-partner-truncated", 0x55);
    fx.at(t_s + 480);
    fx.kernel_clock(clock32());
    fx.at_time(at(t_s + 480, 1));
    aborts_are(&fx, &[at(t_s + 480, 1)]);
    let (t_start, sent) = fx.start(1);
    let abort = fx.aborts()[0];
    let bit_time = fmt().bit_time;
    let bits_sent = (0..10_u64)
        .take_while(|&k| {
            bit_time
                .at_fraction(t_start, k, 1, std::num::NonZeroU64::new(2).unwrap())
                .unwrap()
                <= abort
        })
        .count();
    assert_eq!(
        bits_sent, 3,
        "USART-143-partner-truncated: bits whose middle is at or before the Abort"
    );
    let cut = Truncated {
        bits_sent: 3,
        line: LineLevel::Low,
    };
    assert_eq!(
        decode(&sent, &fmt(), Some(&cut)),
        Received::Char {
            data: 0x01,
            parity_error: false,
            framing_error: true,
        },
        "USART-143-partner-truncated: partner decode of the cut character"
    );
}
