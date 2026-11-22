//! USART-054-txfifo-queue..USART-059-txfrq-no-fifo: the transmit FIFO (crates/sim-periph-stm32/spec/usart/tests.md "Transmit FIFO").

use crate::fixture::{Fx, READY, ch};
use crate::regs::*;

#[test]
fn usart_054_fifo_order() {
    let mut fx = Fx::new("USART-054-txfifo-queue");
    let t0 = fx.setup(TE | FIFOEN);
    fx.at(t0 + 100);
    for data in 1..=8 {
        fx.w(TDR, data);
    }
    fx.at(t0 + 1601 + 7 * 1600);
    for k in 1_u16..=8 {
        let t_sk = t0 + 1601 + u64::from(k - 1) * 1600;
        fx.start_is(usize::from(k), t_sk, ch(k));
    }
}

#[test]
fn usart_055_txfnf_full() {
    let mut fx = Fx::new("USART-055-txfnf-flag");
    let t0 = fx.setup(TE | FIFOEN);
    fx.at(t0 + READY);
    fx.w(TDR, 0x00);
    fx.adv(1);
    let t_s1 = fx.t_s(1);
    fx.at(t_s1 + 1);
    for k in 1..=8 {
        let isr = fx.w_then(TDR, k, ISR);
        fx.bit_is(&format!("TXFNF after write {k}"), isr, B_TXE, k < 8);
    }
    fx.flag_at("TXFNF", B_TXE, t_s1 + 1600, true);
}

#[test]
fn usart_056_txfe() {
    let mut fx = Fx::new("USART-056-txfe-flag");
    let t0 = fx.setup(TE | FIFOEN);
    fx.at(t0 + READY);
    fx.flag("TXFE before the writes", B_TXFE, true);
    fx.w(TDR, 0x01);
    fx.adv(1);
    let t_s1 = fx.t_s(1);
    fx.at(t_s1 + 100);
    let isr = fx.w_then(TDR, 0x02, ISR);
    fx.bit_is("TXFE after a write while busy", isr, B_TXFE, false);
    let t_s2 = t_s1 + 1600;
    fx.flag_at("TXFE", B_TXFE, t_s2 - 1, false);
    fx.flag_at("TXFE", B_TXFE, t_s2, true);
    fx.flag_at("TC", B_TC, t_s2 + 1599, false);
    fx.flag_at("TC", B_TC, t_s2 + 1600, true);
}

#[test]
fn usart_056_txfecf_event() {
    let mut fx = Fx::new("USART-056-txfe-flag (P13)");
    let t0 = fx.setup(TE | FIFOEN);
    fx.at(t0 + READY);
    fx.flag("TXFE", B_TXFE, true);
    let isr = fx.w_then(ICR, TXFECF, ISR);
    fx.bit_is("TXFE after TXFECF", isr, B_TXFE, false);
    fx.adv(3200);
    fx.flag("TXFE 3200 kc after TXFECF", B_TXFE, false);
    let t_w = fx.now();
    let isr = fx.w_then(TDR, 0x00, ISR);
    fx.bit_is("TXFE in the TDR write instant", isr, B_TXFE, false);
    fx.flag_at("TXFE after the move", B_TXFE, t_w + 1, true);
}

/// TXFTCFG codes and their thresholds (USART-057-txft-flag).
const TXFT: [(u32, u32); 6] = [(0, 1), (1, 2), (2, 4), (3, 6), (4, 7), (5, 8)];

#[test]
fn usart_057_txft_thresholds() {
    for (code, thr) in TXFT {
        let mut fx = Fx::new("USART-057-txft-flag");
        let t0 = fx.setup_with(0, txftcfg(code), TE | FIFOEN);
        fx.at(t0 + READY);
        fx.w(TDR, 0xFF);
        fx.at(t0 + READY + 10);
        fx.flag(
            &format!("TXFT (TXFTCFG={code}, 0 entries)"),
            B_TXFT,
            8 >= thr,
        );
        for k in 1..=8 {
            let isr = fx.w_then(TDR, k, ISR);
            let name = format!("TXFT (TXFTCFG={code}, {k} entries)");
            fx.bit_is(&name, isr, B_TXFT, 8 - k >= thr);
        }
    }
}

#[test]
fn usart_058_txfrq_flush() {
    let mut fx = Fx::new("USART-058-txfrq-fifo");
    let t0 = fx.setup(TE | FIFOEN);
    fx.at(t0 + READY);
    fx.w(TDR, 0xA0);
    fx.at(t0 + READY + 10);
    for data in 1..=5 {
        fx.w(TDR, data);
    }
    let isr = fx.w_then(RQR, TXFRQ, ISR);
    fx.bit_is("TXFE", isr, B_TXFE, true);
    fx.bit_is("TXFNF", isr, B_TXE, true);
    fx.adv(6 * 1600);
    assert_eq!(
        fx.data_sent(),
        [0xA0],
        "USART-058-txfrq-fifo: symbols after the flush"
    );
}

#[test]
fn usart_059_txfrq_nofifo() {
    let mut fx = Fx::new("USART-059-txfrq-no-fifo");
    let t0 = fx.setup(TE);
    fx.at(t0 + READY);
    fx.w(TDR, 0x55);
    fx.at(t0 + READY + 10);
    fx.w(TDR, 0xAA);
    let isr = fx.w_then(RQR, TXFRQ, ISR);
    fx.bit_is("TXE", isr, B_TXE, true);
    fx.adv(3200);
    assert_eq!(
        fx.data_sent(),
        [0x55],
        "USART-059-txfrq-no-fifo: symbols after TXFRQ"
    );
}
