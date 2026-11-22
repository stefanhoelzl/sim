//! USART-086-interrupt-level: the interrupt line (crates/sim-periph-stm32/spec/usart/tests.md "Interrupt line"; T7: same instant as the flag or enable
//! change). `usart_086_stub_sources` is `[stub]` (plan only, P5).

use crate::fixture::{Fx, READY, ch, chr, fmt, format};
use crate::regs::*;
use sim_iface::{Parity, StopBits, Symbol};

/// A character with a parity error for the 7E1 receiver (M = 00, PCE = 1, PS = 0).
fn bad_parity() -> Symbol {
    chr(
        0x35,
        Some(true),
        true,
        format(7, Parity::Even, StopBits::One),
    )
}

/// A character with a broken stop bit.
fn bad_stop() -> Symbol {
    chr(0x55, None, false, fmt())
}

#[test]
fn usart_086_txe() {
    let mut fx = Fx::new("USART-086-interrupt-level (TXE)");
    let t0 = fx.setup(TE);
    fx.at(t0 + READY);
    fx.w(CR1, UE | TE | TXEIE);
    fx.irq_is(true);
    fx.w(CR1, UE | TE);
    fx.irq_is(false);
}

#[test]
fn usart_086_tc_level() {
    let mut fx = Fx::new("USART-086-interrupt-level (TC)");
    let t0 = fx.setup(TE | TCIE);
    fx.at(t0 + READY);
    fx.w(TDR, 0x00);
    fx.adv(1);
    let t_s = fx.t_s(1);
    fx.at(t_s + 1599);
    fx.irq_is(false);
    fx.at(t_s + 1600);
    fx.irq_is(true);
    fx.w(CR1, UE | TE);
    fx.irq_is(false);
    fx.w(CR1, UE | TE | TCIE);
    fx.irq_is(true);
    fx.w(ICR, TCCF);
    fx.irq_is(false);
}

#[test]
fn usart_086_rxne() {
    let mut fx = Fx::new("USART-086-interrupt-level (RXNE)");
    let t0 = fx.setup(RE | RXNEIE);
    let t_r = t0 + READY;
    fx.rx(t_r, ch(0x11));
    fx.at(t_r + 1539);
    fx.irq_is(false);
    fx.at(t_r + 1540);
    fx.irq_is(true);
    fx.r(RDR);
    fx.irq_is(false);
}

/// Two characters unread from ready with CR3 = `cr3` and CR1 = RE | `bits`; the time is at the overrun.
fn overrun(id: &'static str, cr3: u32, bits: u32) -> Fx {
    let mut fx = Fx::new(id);
    let t0 = fx.setup_with(0, cr3, RE | bits);
    fx.rx_frames(t0 + READY, &[0x11, 0x22]);
    fx.flag("ORE", B_ORE, true);
    fx
}

#[test]
fn usart_086_ore() {
    let mut fx = overrun("USART-086-interrupt-level (ORE, RXNEIE)", 0, RXNEIE);
    fx.r(RDR);
    fx.irq_is(true);
    fx.w(ICR, ORECF);
    fx.irq_is(false);
    let fx = overrun("USART-086-interrupt-level (ORE, EIE)", EIE, 0);
    fx.irq_is(true);
}

/// `symbol` received at ready with CR3 = `cr3` and CR1 = RE | `bits`; the time is at its RXNE instant.
fn received(id: &'static str, cr3: u32, bits: u32, symbol: Symbol) -> Fx {
    let mut fx = Fx::new(id);
    let t0 = fx.setup_with(0, cr3, RE | bits);
    fx.rx(t0 + READY, symbol);
    fx.at(t0 + READY + 1540);
    fx
}

#[test]
fn usart_086_eie() {
    // The NE part needs the v2 pin view (tests/usart/DEFERRED.md).
    let mut fx = received("USART-086-interrupt-level (EIE)", EIE, 0, bad_stop());
    fx.flag("FE", B_FE, true);
    fx.irq_is(true);
    fx.r(RDR);
    fx.irq_is(true);
    fx.w(ICR, FECF);
    fx.irq_is(false);
}

#[test]
fn usart_086_fe_ne_masked() {
    let mut fx = received("USART-086-interrupt-level (FE masked)", 0, 0, bad_stop());
    fx.flag("FE", B_FE, true);
    fx.irq_is(false);
    fx.w(CR3, EIE);
    fx.irq_is(true);
}

#[test]
fn usart_086_pe() {
    let mut fx = received(
        "USART-086-interrupt-level (PE)",
        0,
        PCE | PEIE,
        bad_parity(),
    );
    fx.flag("PE", B_PE, true);
    fx.irq_is(true);
    fx.w(ICR, PECF);
    fx.irq_is(false);
    fx.r(RDR);
    fx.w(CR1, UE | RE | PCE);
    let t_r = fx.now() + 60;
    fx.rx(t_r, bad_parity());
    fx.at(t_r + 1540);
    fx.flag("PE (PEIE=0)", B_PE, true);
    fx.irq_is(false);
}

/// Asserts flag `name` (`bit`) is set and the line follows its enable (`enable`).
fn gates(fx: &mut Fx, name: &str, bit: u32, enable: bool) {
    fx.flag(name, bit, true);
    fx.irq_is(enable);
}

/// `en` if `on`, else 0.
const fn when(on: bool, en: u32) -> u32 {
    if on { en } else { 0 }
}

#[test]
fn usart_086_idle_cmf_rtof() {
    for on in [true, false] {
        let mut fx = Fx::new("USART-086-interrupt-level (IDLE)");
        let t0 = fx.setup(RE | when(on, IDLEIE));
        fx.at(t0 + 1601);
        gates(&mut fx, "IDLE", B_IDLE, on);
        let mut fx = Fx::new("USART-086-interrupt-level (CMF)");
        let t0 = fx.setup_with(add(0x0A), 0, RE | when(on, CMIE));
        fx.rx(t0 + READY, ch(0x0A));
        fx.at(t0 + READY + 1540);
        gates(&mut fx, "CMF", B_CMF, on);
        let mut fx = Fx::new("USART-086-interrupt-level (RTOF)");
        fx.w(RTOR, 20);
        let t0 = fx.setup_with(RTOEN, 0, RE | when(on, RTOIE));
        fx.rx(t0 + READY, ch(0x11));
        fx.at(t0 + READY + 1600 + 20 * 160 + 1);
        gates(&mut fx, "RTOF", B_RTOF, on);
    }
}

/// TXFE with TXFEIE, TXFT (TXFTCFG = 101) with TXFTIE.
fn fifo_tx_sources(on: bool) {
    let mut fx = Fx::new("USART-086-interrupt-level (TXFE)");
    fx.setup(TE | FIFOEN | when(on, TXFEIE));
    gates(&mut fx, "TXFE", B_TXFE, on);
    let mut fx = Fx::new("USART-086-interrupt-level (TXFT)");
    fx.setup_with(0, txftcfg(0b101) | when(on, TXFTIE), TE | FIFOEN);
    gates(&mut fx, "TXFT", B_TXFT, on);
}

/// RXFF with RXFFIE at char 9, RXFT (RXFTCFG = 001) with RXFTIE at char 2, RXFNE with RXFNEIE at char 1.
fn fifo_rx_sources(on: bool) {
    let mut fx = Fx::new("USART-086-interrupt-level (RXFF)");
    let t0 = fx.setup(RE | FIFOEN | when(on, RXFFIE));
    let data: Vec<u16> = (1..=8).collect();
    let next = fx.rx_frames(t0 + READY, &data);
    fx.irq_is(false);
    fx.rx_frames(next, &[9]);
    gates(&mut fx, "RXFF", B_RXFF, on);
    let mut fx = Fx::new("USART-086-interrupt-level (RXFT)");
    let t0 = fx.setup_with(0, rxftcfg(0b001) | when(on, RXFTIE), RE | FIFOEN);
    let next = fx.rx_frames(t0 + READY, &[1]);
    fx.irq_is(false);
    fx.rx_frames(next, &[2]);
    gates(&mut fx, "RXFT", B_RXFT, on);
    let mut fx = Fx::new("USART-086-interrupt-level (RXFNE)");
    let t0 = fx.setup(RE | FIFOEN | when(on, RXNEIE));
    fx.rx_frames(t0 + READY, &[1]);
    gates(&mut fx, "RXFNE", B_RXNE, on);
}

#[test]
fn usart_086_fifo() {
    for on in [true, false] {
        fifo_tx_sources(on);
        fifo_rx_sources(on);
    }
}

#[test]
fn usart_086_none_masked() {
    let mut fx = Fx::new("USART-086-interrupt-level");
    let t0 = fx.setup(TE | RE | PCE);
    let t_r = t0 + READY;
    fx.rx(t_r, bad_parity());
    fx.at(t_r + 3200);
    let isr = fx.r(ISR);
    for (name, bit) in [("TC", B_TC), ("TXE", B_TXE), ("IDLE", B_IDLE), ("PE", B_PE)] {
        fx.bit_is(name, isr, bit, true);
    }
    fx.irq_is(false);
    fx.w(CR1, UE | TE | RE | PCE | TCIE);
    fx.irq_is(true);
}
