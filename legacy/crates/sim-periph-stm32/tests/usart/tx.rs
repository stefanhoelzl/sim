//! USART-037-tx-idle-high..USART-053-break-before-fifo, USART-119-tdr-write-te-off, USART-120-tdr-overwrite: the transmitter (crates/sim-periph-stm32/spec/usart/tests.md "Transmitter").
//! `usart_038_tx_released` waits for the v2 pin view (tests/usart/DEFERRED.md).

use crate::fixture::{Fx, READY, brk, ch};
use crate::regs::*;
use sim_iface::BusDrive;

/// setup(TE | `bits`) with CR2 = `cr2`, then the time runs to ready. Returns ready.
fn at_ready(fx: &mut Fx, cr2: u32, bits: u32) -> u64 {
    let t0 = fx.setup_with(cr2, 0, TE | bits);
    fx.at(t0 + READY);
    t0 + READY
}

/// TDR = `data` now; the time runs 1 kc; returns `t_S` of Start #`n`.
fn send_now(fx: &mut Fx, data: u32, n: usize) -> u64 {
    fx.w(TDR, data);
    fx.adv(1);
    fx.t_s(n)
}

#[test]
fn usart_037_tx_idle() {
    let mut fx = Fx::new("USART-037-tx-idle-high");
    let ready = at_ready(&mut fx, 0, 0);
    fx.at(ready + 8000);
    fx.tx_is(&[]);
    let t_w = fx.now();
    fx.w(TDR, 0x00);
    fx.adv(1);
    fx.start_is(1, t_w + 1, ch(0x00));
}

#[test]
fn usart_038_v1_idle() {
    let mut fx = Fx::new("USART-038-tx-pin-released (v1 deviation)");
    let t0 = fx.setup(0);
    fx.w(TDR, 0x42);
    fx.at(t0 + 3200);
    fx.tx_is(&[]);
    let t1 = fx.now();
    fx.w(CR1, UE | TE);
    fx.at(t1 + 1601);
    fx.start_is(1, t1 + 1601, ch(0x42));
}

#[test]
fn usart_039_idle_preamble() {
    let mut fx = Fx::new("USART-039-te-idle-frame");
    let t0 = fx.setup(TE);
    fx.w(TDR, 0x00);
    fx.at(t0 + 3300);
    fx.tx_is(&[(t0 + 1601, BusDrive::Start(ch(0x00)))]);
}

#[test]
fn usart_040_idledis() {
    let mut fx = Fx::new("USART-040-idledis-no-idle");
    fx.w(AUTOCR, TECLREN | IDLEDIS);
    let t0 = fx.setup(TE);
    fx.w(TDR, 0x00);
    fx.at(t0 + 1);
    fx.start_is(1, t0 + 1, ch(0x00));
}

#[test]
fn usart_041_te_pulse() {
    let mut fx = Fx::new("USART-041-te-toggle-idle-frame");
    at_ready(&mut fx, 0, 0);
    let t_s1 = send_now(&mut fx, 0x00, 1);
    fx.at(t_s1 + 160);
    let isr = fx.w_then(CR1, UE, ISR);
    fx.bit_is("TEACK", isr, B_TEACK, false);
    fx.at(t_s1 + 320);
    fx.w(CR1, UE | TE);
    fx.w(TDR, 0x00);
    fx.at(t_s1 + 3200);
    fx.start_is(2, t_s1 + 3200, ch(0x00));
    assert!(
        fx.aborts().is_empty(),
        "USART-041-te-toggle-idle-frame: Abort after TE 1 -> 0 -> 1"
    );
}

/// `w(CR1, bits)` at the current time; returns ISR bit `bit` read in that write instant.
fn ack_after(fx: &mut Fx, bits: u32, bit: u32) -> bool {
    fx.w_then(CR1, bits, ISR) >> bit & 1 == 1
}

#[test]
fn usart_042_teack() {
    let mut fx = Fx::new("USART-042-teack-mirror");
    fx.w(BRR, 0x00A0);
    assert!(
        ack_after(&mut fx, UE | TE, B_TEACK),
        "USART-042-teack-mirror: TEACK after TE=1"
    );
    fx.at(2000);
    assert!(
        !ack_after(&mut fx, UE, B_TEACK),
        "USART-042-teack-mirror: TEACK after TE=0"
    );
}

#[test]
fn usart_043_reack() {
    let mut fx = Fx::new("USART-043-reack-mirror");
    fx.w(BRR, 0x00A0);
    assert!(
        ack_after(&mut fx, UE | RE, B_REACK),
        "USART-043-reack-mirror: REACK after RE=1"
    );
    fx.at(2000);
    assert!(
        !ack_after(&mut fx, UE, B_REACK),
        "USART-043-reack-mirror: REACK after RE=0"
    );
}

#[test]
fn usart_044_tdr_clears_txe() {
    let mut fx = Fx::new("USART-044-tdr-write-clears-txe");
    at_ready(&mut fx, 0, 0);
    let t_s1 = send_now(&mut fx, 0x00, 1);
    fx.at(t_s1 + 100);
    let isr = fx.w_then(TDR, 0x11, ISR);
    fx.bit_is("TXE", isr, B_TXE, false);
    fx.flag_at("TXE", B_TXE, t_s1 + 1599, false);
    fx.flag_at("TXE", B_TXE, t_s1 + 1600, true);
}

#[test]
fn usart_045_txe_set_on_move() {
    let mut fx = Fx::new("USART-045-tdr-to-shifter");
    let t_w = at_ready(&mut fx, 0, 0);
    let isr = fx.w_then(TDR, 0x55, ISR);
    fx.bit_is("TXE", isr, B_TXE, false);
    fx.at(t_w + 1);
    fx.start_is(1, t_w + 1, ch(0x55));
    fx.flag("TXE", B_TXE, true);
    fx.flag("TC", B_TC, false);
}

#[test]
fn usart_046_back_to_back() {
    let mut fx = Fx::new("USART-046-tdr-held-during-frame");
    at_ready(&mut fx, 0, 0);
    let t_s1 = send_now(&mut fx, 0x01, 1);
    fx.at(t_s1 + 1);
    let isr = fx.w_then(TDR, 0x02, ISR);
    fx.bit_is("TXE", isr, B_TXE, false);
    let t_s2 = t_s1 + 1600;
    fx.flag_at("TXE", B_TXE, t_s2 - 1, false);
    fx.flag_at("TXE", B_TXE, t_s2, true);
    fx.start_is(2, t_s2, ch(0x02));
}

#[test]
fn usart_046_held_during_idle() {
    let mut fx = Fx::new("USART-046-tdr-held-during-frame");
    let t0 = fx.setup(TE);
    fx.w(TDR, 0x00);
    let t_s1 = t0 + 1601;
    fx.at(t_s1);
    fx.w(TDR, 0x11);
    fx.at(t_s1 + 1600);
    fx.start_is(1, t_s1, ch(0x00));
    fx.start_is(2, t_s1 + 1600, ch(0x11));
}

#[test]
fn usart_047_tc_after_frame() {
    let mut fx = Fx::new("USART-047-tc-set");
    at_ready(&mut fx, 0, 0);
    fx.w(ICR, TCCF);
    let t_s = send_now(&mut fx, 0x55, 1);
    fx.flag_at("TC", B_TC, t_s + 1599, false);
    fx.flag_at("TC", B_TC, t_s + 1600, true);
}

#[test]
fn usart_047_tc_stop2() {
    let mut fx = Fx::new("USART-047-tc-set");
    at_ready(&mut fx, STOP_TWO, 0);
    let t_s = send_now(&mut fx, 0x55, 1);
    fx.flag_at("TC", B_TC, t_s + 1759, false);
    fx.flag_at("TC", B_TC, t_s + 1760, true);
}

#[test]
fn usart_047_tc_fifo() {
    let mut fx = Fx::new("USART-047-tc-set");
    let ready = at_ready(&mut fx, 0, FIFOEN);
    for data in 1..=3 {
        fx.w(TDR, data);
    }
    fx.at(ready + 1);
    let t_s1 = fx.t_s(1);
    fx.flag_at("TC", B_TC, t_s1 + 1600, false);
    let t_s2 = fx.t_s(2);
    fx.flag_at("TC", B_TC, t_s2 + 1600, false);
    let t_s3 = fx.t_s(3);
    fx.flag_at("TC", B_TC, t_s3 + 1600, true);
}

#[test]
fn usart_048_tc_not_between() {
    let mut fx = Fx::new("USART-048-tc-held-back");
    at_ready(&mut fx, 0, 0);
    let t_s1 = send_now(&mut fx, 0x01, 1);
    fx.w(TDR, 0x02);
    fx.flag_at("TC", B_TC, t_s1 + 1600, false);
    let t_s2 = fx.t_s(2);
    fx.flag_at("TC", B_TC, t_s2 + 1600, true);
}

#[test]
fn usart_048_tc_not_after_idle() {
    let mut fx = Fx::new("USART-048-tc-held-back");
    fx.w(ICR, TCCF);
    let t0 = fx.setup(TE);
    for kc in [1, 1601, 1602, 3200] {
        fx.flag_at("TC", B_TC, t0 + kc, false);
    }
    let t_s = send_now(&mut fx, 0x00, 1);
    fx.flag_at("TC", B_TC, t_s + 1600, true);
}

/// setup(TE), one frame sent; the time is at its end (TC = 1).
fn after_frame(id: &'static str) -> Fx {
    let mut fx = Fx::new(id);
    at_ready(&mut fx, 0, 0);
    let t_s = send_now(&mut fx, 0x00, 1);
    fx.flag_at("TC", B_TC, t_s + 1600, true);
    fx
}

#[test]
fn usart_049_tc_clear_tdr() {
    let mut fx = after_frame("USART-049-tc-clear");
    let isr = fx.w_then(TDR, 0x00, ISR);
    fx.bit_is("TC", isr, B_TC, false);
}

#[test]
fn usart_049_tc_clear_icr() {
    let mut fx = after_frame("USART-049-tc-clear");
    let isr = fx.w_then(ICR, 0x40, ISR);
    fx.bit_is("TC", isr, B_TC, false);
    fx.adv(3200);
    assert_eq!(fx.tx().len(), 1, "USART-049-tc-clear: tx() after ICR.TCCF");
}

#[test]
fn usart_050_sbkf_set() {
    let mut fx = Fx::new("USART-050-sbkrq-sets-sbkf");
    at_ready(&mut fx, 0, 0);
    let isr = fx.w_then(RQR, SBKRQ, ISR);
    fx.bit_is("SBKF", isr, B_SBKF, true);
}

/// SBKRQ at ready with CR2 = `cr2`, CR1 = TE | `bits`; returns `t_B` (asserted = ready + 1) and the fixture.
fn break_at_ready(id: &'static str, cr2: u32, bits: u32, len: u32) -> (Fx, u64) {
    let mut fx = Fx::new(id);
    let ready = at_ready(&mut fx, cr2, bits);
    fx.w(RQR, SBKRQ);
    fx.adv(1);
    fx.start_is(1, ready + 1, brk(len));
    (fx, ready + 1)
}

#[test]
fn usart_051_break_m8() {
    let (mut fx, t_b) = break_at_ready("USART-051-break-transmit", 0, 0, 10);
    fx.at(t_b + 100);
    fx.w(TDR, 0x55);
    fx.at(t_b + 12 * 160);
    fx.start_is(2, t_b + 12 * 160, ch(0x55));
}

#[test]
fn usart_051_break_m9_m7() {
    break_at_ready("USART-051-break-transmit", 0, M0, 11);
    break_at_ready("USART-051-break-transmit", 0, M1, 9);
}

#[test]
fn usart_051_break_lin() {
    let (mut fx, t_b) = break_at_ready("USART-051-break-transmit", LINEN, 0, 13);
    fx.at(t_b + 100);
    fx.w(TDR, 0x55);
    fx.at(t_b + 15 * 160);
    fx.start_is(2, t_b + 15 * 160, ch(0x55));
}

#[test]
fn usart_051_break_after_current() {
    let mut fx = Fx::new("USART-051-break-transmit");
    at_ready(&mut fx, 0, 0);
    let t_s = send_now(&mut fx, 0x55, 1);
    fx.at(t_s + 100);
    fx.w(RQR, SBKRQ);
    fx.at(t_s + 1600);
    fx.start_is(2, t_s + 1600, brk(10));
}

#[test]
fn usart_052_sbkf_clear() {
    let (mut fx, t_b) = break_at_ready("USART-052-sbkf-clear", 0, 0, 10);
    fx.flag_at("SBKF", B_SBKF, t_b + 10 * 160 - 1, true);
    fx.flag_at("SBKF", B_SBKF, t_b + 10 * 160, false);
}

#[test]
fn usart_053_break_priority_fifo() {
    let mut fx = Fx::new("USART-053-break-before-fifo");
    let t0 = fx.setup(TE | FIFOEN);
    fx.at(t0 + 100);
    for data in 1..=8 {
        fx.w(TDR, data);
    }
    fx.w(RQR, SBKRQ);
    fx.at(t0 + 1601 + 12 * 160);
    fx.start_is(1, t0 + 1601, brk(10));
    fx.start_is(2, t0 + 1601 + 12 * 160, ch(0x01));
}

#[test]
fn usart_119_tdr_before_te() {
    let mut fx = Fx::new("USART-119-tdr-write-te-off (P11)");
    let t0 = fx.setup(0);
    let isr = fx.w_then(TDR, 0x42, ISR);
    fx.bit_is("TXE", isr, B_TXE, false);
    fx.at(t0 + 3200);
    fx.tx_is(&[]);
    let t1 = fx.now();
    fx.w(CR1, UE | TE);
    fx.at(t1 + 1601);
    fx.start_is(1, t1 + 1601, ch(0x42));
    fx.flag("TXE", B_TXE, true);
}

#[test]
fn usart_120_tdr_full() {
    let mut fx = Fx::new("USART-120-tdr-overwrite (P12)");
    let ready = at_ready(&mut fx, 0, 0);
    fx.w(TDR, 0x01);
    let before = fx.nwarn();
    fx.at(ready + 100);
    fx.w(TDR, 0x02);
    fx.at(ready + 200);
    fx.w(TDR, 0x03);
    fx.adv(3 * 1600);
    assert_eq!(
        fx.data_sent(),
        [0x01, 0x03],
        "USART-120-tdr-overwrite: FIFOEN=0 symbols"
    );
    fx.new_warnings(before, 1, "TDR overwritten");
    let mut fx = Fx::new("USART-120-tdr-overwrite (P12)");
    let ready = at_ready(&mut fx, 0, FIFOEN);
    fx.w(TDR, 0x00);
    fx.at(ready + 100);
    let before = fx.nwarn();
    for data in 1..=8 {
        fx.w(TDR, data);
        fx.adv(1);
    }
    fx.w(TDR, 0xEE);
    fx.adv(10 * 1600);
    let want: Vec<u16> = (0..=8).collect();
    assert_eq!(
        fx.data_sent(),
        want,
        "USART-120-tdr-overwrite: FIFOEN=1 symbols"
    );
    fx.new_warnings(before, 1, "TDR written while TXFNF=0");
}
