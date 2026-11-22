//! USART-087-tx-dma-request..USART-091-ddre-0-errors, USART-116-dmat-clear-erratum: the DMA request lines (crates/sim-periph-stm32/spec/usart/tests.md "DMA"); `wd`/`rd` are accesses by
//! GPDMA1.

use crate::fixture::{Fx, READY, ch, chr, format};
use crate::regs::*;
use sim_iface::{Parity, StopBits, Symbol};
use sim_periph_stm32::usart::{Feature, Usart};

/// A 7E1 character (M = 00, PCE = 1, PS = 0) with parity bit `parity_bit`.
fn c7e(data: u16, parity_bit: bool) -> Symbol {
    chr(
        data,
        Some(parity_bit),
        true,
        format(7, Parity::Even, StopBits::One),
    )
}

#[test]
fn usart_087_tx_req() {
    let mut fx = Fx::new("USART-087-tx-dma-request");
    let t0 = fx.setup(TE);
    fx.at(t0 + READY);
    fx.w(CR3, DMAT);
    fx.tx_dma_is(true);
    fx.wd(TDR, 0x55);
    fx.adv(1);
    fx.tx_dma_is(true);
    let t_s1 = fx.t_s(1);
    fx.wd(TDR, 0xAA);
    fx.tx_dma_is(false);
    fx.at(t_s1 + 1599);
    fx.tx_dma_is(false);
    fx.at(t_s1 + 1600);
    fx.tx_dma_is(true);
    fx.start_is(2, t_s1 + 1600, ch(0xAA));
}

#[test]
fn usart_087_tx_req_te0() {
    let mut fx = Fx::new("USART-087-tx-dma-request (R4)");
    fx.setup_with(0, DMAT, 0);
    fx.flag("TXE", B_TXE, true);
    fx.tx_dma_is(true);
}

#[test]
fn usart_087_tx_req_fifo() {
    let mut fx = Fx::new("USART-087-tx-dma-request");
    let t0 = fx.setup_with(0, DMAT, TE | FIFOEN);
    fx.at(t0 + READY);
    fx.wd(TDR, 0xFF);
    fx.adv(10);
    for k in 1..=8 {
        fx.wd(TDR, k);
        fx.tx_dma_is(k < 8);
    }
}

#[test]
fn usart_088_rx_req() {
    let mut fx = Fx::new("USART-088-rx-dma-request");
    let t0 = fx.setup_with(0, DMAR, RE);
    let t_r = t0 + READY;
    fx.rx(t_r, ch(0x11));
    fx.at(t_r + 1539);
    fx.rx_dma_is(false);
    fx.at(t_r + 1540);
    fx.rx_dma_is(true);
    fx.rd(RDR);
    fx.rx_dma_is(false);
    let mut fx = Fx::new("USART-088-rx-dma-request (FIFOEN=1)");
    let t0 = fx.setup_with(0, DMAR, RE | FIFOEN);
    fx.rx_frames(t0 + READY, &[0x01, 0x02, 0x03]);
    fx.rx_dma_is(true);
    for want in [true, true, false] {
        fx.rd(RDR);
        fx.rx_dma_is(want);
    }
}

/// `wd(TDR, data)` now; asserts the request drops in that instant.
fn dma_write(fx: &mut Fx, data: u32) {
    fx.wd(TDR, data);
    fx.tx_dma_is(false);
}

#[test]
fn usart_089_dma_access() {
    let mut fx = Fx::new("USART-089-dma-access-flags");
    let t0 = fx.setup_with(0, DMAT, TE);
    fx.at(t0 + READY);
    fx.tx_dma_is(true);
    dma_write(&mut fx, 0x01);
    fx.adv(1);
    fx.tx_dma_is(true);
    let t_s1 = fx.t_s(1);
    dma_write(&mut fx, 0x02);
    fx.at(t_s1 + 1599);
    fx.tx_dma_is(false);
    fx.at(t_s1 + 1600);
    fx.tx_dma_is(true);
    dma_write(&mut fx, 0x03);
    fx.at(t_s1 + 3199);
    fx.tx_dma_is(false);
    fx.at(t_s1 + 3200);
    fx.tx_dma_is(true);
    let t_s3 = t_s1 + 3200;
    fx.flag_at("TC", B_TC, t_s3 + 1599, false);
    fx.flag_at("TC", B_TC, t_s3 + 1600, true);
    let isr = fx.wd_then(TDR, 0x04, ISR);
    fx.bit_is("TC after a DMA TDR write", isr, B_TC, false);
}

#[test]
fn usart_090_ddre1() {
    let mut fx = Fx::new("USART-090-ddre-1-errors");
    let t0 = fx.setup_with(0, DMAR | DDRE, RE | PCE);
    let t_r = t0 + READY;
    fx.rx(t_r, c7e(0x35, true));
    fx.at(t_r + 1540);
    fx.flag("PE", B_PE, true);
    fx.flag("RXNE", B_RXNE, true);
    fx.rx_dma_is(false);
    fx.w(ICR, PECF);
    fx.rx_dma_is(true);
}

#[test]
fn usart_091_ddre0() {
    let mut fx = Fx::new("USART-091-ddre-0-errors (C3)");
    let t0 = fx.setup_with(0, DMAR, RE | PCE);
    let t_r = t0 + READY;
    fx.rx(t_r, c7e(0x01, true));
    fx.at(t_r + 1540);
    fx.rx_dma_is(true);
    let rdr = fx.rd(RDR);
    fx.value_is("DMA read 1", rdr, 0x81);
    fx.rx(t_r + 1600, c7e(0x02, false));
    fx.at(t_r + 1600 + 1540);
    fx.flag("PE", B_PE, true);
    fx.flag("RXNE (bad character)", B_RXNE, false);
    fx.rx_dma_is(false);
    fx.rx(t_r + 3200, c7e(0x03, false));
    fx.at(t_r + 3200 + 1540);
    fx.rx_dma_is(true);
    let rdr = fx.rd(RDR);
    fx.value_is("DMA read 2", rdr, 0x03);
}

/// setup(TE) at ready; DMAT 1 -> 0 -> 1 while UE = 1 (erratum 2.21.2 trigger).
fn relock(fx: &mut Fx) {
    let t0 = fx.setup(TE);
    fx.at(t0 + READY);
    fx.w(CR3, DMAT);
    fx.tx_dma_is(true);
    let before = fx.nwarn();
    fx.w(CR3, 0);
    fx.w(CR3, DMAT);
    fx.tx_dma_is(false);
    fx.new_warnings(before, 1, "the DMAT lock-out (erratum 2.21.2)");
}

#[test]
fn usart_116_dmat_relock() {
    let mut fx = Fx::new("USART-116-dmat-clear-erratum (erratum 2.21.2)");
    relock(&mut fx);
    let usart = Usart::usart().erratum_2_21_2(Feature::Absent).build();
    let mut fx = Fx::described(
        "USART-116-dmat-clear-erratum (errata.usart_2_21_2 off)",
        usart,
    );
    let t0 = fx.setup(TE);
    fx.at(t0 + READY);
    fx.w(CR3, DMAT);
    fx.tx_dma_is(true);
    fx.w(CR3, 0);
    fx.w(CR3, DMAT);
    fx.tx_dma_is(true);
}

#[test]
fn usart_116_ue_rearm() {
    let mut fx = Fx::new("USART-116-dmat-clear-erratum");
    relock(&mut fx);
    fx.w(CR1, TE);
    fx.w(CR1, TE | UE);
    fx.w(CR3, DMAT);
    fx.tx_dma_is(true);
}
