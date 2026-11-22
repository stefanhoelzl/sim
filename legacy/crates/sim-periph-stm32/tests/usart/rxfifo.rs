//! USART-081-rxfifo-status..USART-085-rxft-flag: the receive FIFO (crates/sim-periph-stm32/spec/usart/tests.md "Receive FIFO").

use crate::fixture::{Fx, READY, ch, chr, fmt};
use crate::regs::*;

/// A receiver with FIFOEN = 1 and CR3 = `cr3`. Returns the fixture and `t_r` = ready.
fn fifo_receiver(id: &'static str, cr3: u32) -> (Fx, u64) {
    let mut fx = Fx::new(id);
    let t0 = fx.setup_with(0, cr3, RE | FIFOEN);
    (fx, t0 + READY)
}

/// Reads RDR; asserts it returns `want`. Returns the ISR read in the same instant.
fn pop(fx: &mut Fx, want: u32) -> u32 {
    let (rdr, isr) = fx.r_then(RDR, ISR);
    fx.value_is("RDR", rdr, want);
    isr
}

#[test]
fn usart_081_rxfifo_order() {
    let (mut fx, t_r) = fifo_receiver("USART-081-rxfifo-status", 0);
    fx.rx_frames(t_r, &[0x01, 0x02, 0x03, 0x04, 0x05]);
    fx.flag("RXFNE", B_RXNE, true);
    for data in 1..=4 {
        let isr = pop(&mut fx, data);
        fx.bit_is("RXFNE", isr, B_RXNE, true);
    }
    let isr = pop(&mut fx, 5);
    fx.bit_is("RXFNE after the last read", isr, B_RXNE, false);
}

#[test]
fn usart_082_head_errors() {
    let (mut fx, t_r) = fifo_receiver("USART-082-rxfifo-error-flags", 0);
    fx.rx(t_r, ch(0x10));
    fx.rx(t_r + 1600, chr(0x20, None, false, fmt()));
    fx.rx(t_r + 3200, ch(0x30));
    fx.at(t_r + 3200 + 1540);
    fx.flag("FE with 0x10 at the head", B_FE, false);
    let isr = pop(&mut fx, 0x10);
    fx.bit_is("FE with 0x20 at the head", isr, B_FE, true);
    fx.w(ICR, FECF);
    let isr = pop(&mut fx, 0x20);
    fx.bit_is("FE with 0x30 at the head", isr, B_FE, false);
}

#[test]
fn usart_083_rxff() {
    let (mut fx, t_r) = fifo_receiver("USART-083-rxfifo-depth", 0);
    let data: Vec<u16> = (1..=8).collect();
    let next = fx.rx_frames(t_r, &data);
    fx.flag("RXFF with 8 held", B_RXFF, false);
    let next = fx.rx_frames(next, &[9]);
    fx.flag("RXFF with 9 held", B_RXFF, true);
    fx.flag("ORE with 9 held", B_ORE, false);
    let isr = pop(&mut fx, 1);
    fx.bit_is("RXFF after one read", isr, B_RXFF, false);
    fx.rx_frames(next, &[10]);
    fx.flag("ORE after the 10th", B_ORE, false);
    fx.flag("RXFF after the 10th", B_RXFF, true);
}

#[test]
fn usart_084_ore_fifo() {
    let (mut fx, t_r) = fifo_receiver("USART-084-rxfifo-overrun", 0);
    let data: Vec<u16> = (1..=10).collect();
    for (k, &d) in (0..).zip(&data) {
        fx.rx(t_r + k * 1600, ch(d));
    }
    let tenth = t_r + 9 * 1600 + 1540;
    fx.flag_at("ORE", B_ORE, tenth - 1, false);
    fx.flag_at("ORE", B_ORE, tenth, true);
    for d in 1..=9 {
        pop(&mut fx, d);
    }
}

/// RXFTCFG codes and their thresholds (USART-085-rxft-flag).
const RXFT: [(u32, u64); 6] = [(0, 1), (1, 2), (2, 4), (3, 6), (4, 7), (5, 8)];

#[test]
fn usart_085_rxft_thresholds() {
    for (code, thr) in RXFT {
        let (mut fx, t_r) = fifo_receiver("USART-085-rxft-flag", rxftcfg(code));
        fx.at(t_r);
        fx.flag(&format!("RXFT (RXFTCFG={code}, 0 chars)"), B_RXFT, false);
        for k in 1..=thr {
            fx.rx_frames(t_r + (k - 1) * 1600, &[0x40]);
            fx.flag(
                &format!("RXFT (RXFTCFG={code}, {k} chars)"),
                B_RXFT,
                k == thr,
            );
        }
    }
}
