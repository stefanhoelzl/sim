//! USART-012-ue-protected-fields..USART-020-registers-clock-stopped: register access rules, ICR/RQR, UE clearing (crates/sim-periph-stm32/spec/usart/tests.md "Register access rules").

use crate::fixture::{Fx, READY, bt, ch, chr, format};
use crate::regs::*;
use sim_iface::{BusDrive, Format, Parity, StopBits};
use sim_periph_stm32::regs::usart_v4::UsartInstance;

#[test]
fn usart_012_protected_ue0() {
    let mut fx = Fx::new("USART-012-ue-protected-fields");
    let values = [
        (CR1, 0x2000_9600),
        (CR2, 0x0008_3000),
        (CR3, 0xA000_1800),
        (BRR, 0x0681),
        (PRESC, 1),
        (GTPR, 0x0201),
        (AUTOCR, 0x0004_0003),
    ];
    for (offset, value) in values {
        fx.w(offset, value);
    }
    for (offset, value) in values {
        fx.is(offset, value);
    }
}

#[test]
fn usart_012_protected_ue1() {
    let mut fx = Fx::new("USART-012-ue-protected-fields (P1)");
    let t0 = fx.setup(TE);
    fx.is(CR1, 0x0000_0009);
    let before = fx.nwarn();
    fx.w(CR1, 0x0000_104D);
    fx.is(CR1, 0x0000_004D);
    fx.new_warnings(before, 1, "CR1 write with M0 while UE=1");
    let before = fx.nwarn();
    fx.w(BRR, 0x0140);
    fx.is(BRR, 0x00A0);
    fx.new_warnings(before, 1, "BRR write while UE=1");
    fx.at(t0 + READY);
    fx.w(TDR, 0x00);
    fx.adv(1600);
    fx.symbol_is(1, ch(0x00));
}

#[test]
fn usart_013_same_write_ue() {
    let mut fx = Fx::new("USART-013-ue-set-applies-fields");
    fx.w(BRR, 0x00A0);
    let t0 = fx.now();
    fx.w(CR1, 0x2000_9609);
    fx.is(CR1, 0x2000_9609);
    fx.w(TDR, 0x00);
    fx.at(t0 + 1 + 11 * 80 + 10);
    let format = Format {
        bit_time: bt(80),
        ..format(8, Parity::Odd, StopBits::One)
    };
    fx.start_is(1, t0 + 1 + 11 * 80, chr(0x00, Some(true), true, format));
    let t_s = fx.t_s(1);
    fx.at(t_s + 100);
    let isr = fx.w_then(TDR, 0x01, ISR);
    fx.bit_is("TXFNF", isr, B_TXE, true);
}

/// Asserts flag `name` (`bit`) is set, survives ICR = 0, and is cleared alone by its clear bit `cf` in the
/// write instant.
fn clear_one(fx: &mut Fx, name: &str, bit: u32, cf: u32) {
    fx.flag(name, bit, true);
    fx.w(ICR, 0);
    fx.flag(name, bit, true);
    let before = fx.r(ISR);
    let after = fx.w_then(ICR, cf, ISR);
    fx.bit_is(name, after, bit, false);
    let others = !(1 << bit);
    fx.value_is("the other ISR bits", after & others, before & others);
}

/// A receiver (setup(RE) with `cr2`, `bits`) that got `symbol` at ready; at its RXNE instant.
fn received(id: &'static str, cr2: u32, bits: u32, symbol: sim_iface::Symbol) -> Fx {
    let mut fx = Fx::new(id);
    let t0 = fx.setup_with(cr2, 0, RE | bits);
    fx.rx(t0 + READY, symbol);
    fx.at(t0 + READY + 1540);
    fx
}

fn icr_rx_cases() {
    let fmt7e = format(7, Parity::Even, StopBits::One);
    let mut fx = received(
        "USART-014-icr-clears-flags (PE)",
        0,
        PCE,
        chr(0x35, Some(true), true, fmt7e),
    );
    clear_one(&mut fx, "PE", B_PE, PECF);
    let mut fx = received(
        "USART-014-icr-clears-flags (FE)",
        0,
        0,
        chr(0x55, None, false, crate::fixture::fmt()),
    );
    clear_one(&mut fx, "FE", B_FE, FECF);
    let mut fx = received("USART-014-icr-clears-flags (CMF)", add(0x0A), 0, ch(0x0A));
    clear_one(&mut fx, "CMF", B_CMF, CMCF);
    let mut fx = received("USART-014-icr-clears-flags (ORE)", 0, 0, ch(0x11));
    let t_r2 = fx.now() + 60;
    fx.rx(t_r2, ch(0x22));
    fx.at(t_r2 + 1540);
    clear_one(&mut fx, "ORE", B_ORE, ORECF);
}

fn icr_line_cases() {
    let mut fx = Fx::new("USART-014-icr-clears-flags (IDLE)");
    let t0 = fx.setup(RE);
    fx.at(t0 + 1601);
    clear_one(&mut fx, "IDLE", B_IDLE, IDLECF);
    let mut fx = Fx::new("USART-014-icr-clears-flags (RTOF)");
    fx.w(RTOR, 20);
    let t0 = fx.setup_with(RTOEN, 0, RE);
    fx.rx(t0 + READY, ch(0x11));
    fx.at(t0 + READY + 1600 + 20 * 160 + 1);
    clear_one(&mut fx, "RTOF", B_RTOF, RTOCF);
}

fn icr_tx_cases() {
    let mut fx = Fx::new("USART-014-icr-clears-flags (TC)");
    let t0 = fx.setup(TE);
    fx.at(t0 + READY);
    let isr = fx.w_then(TDR, 0x00, ISR);
    fx.bit_is("TC after the TDR write", isr, B_TC, false);
    fx.adv(1);
    let t_s = fx.t_s(1);
    fx.at(t_s + 1600);
    clear_one(&mut fx, "TC", B_TC, TCCF);
    let mut fx = Fx::new("USART-014-icr-clears-flags (TXFE)");
    let t0 = fx.setup(TE | FIFOEN);
    fx.at(t0 + READY);
    let isr = fx.w_then(TDR, 0x00, ISR);
    fx.bit_is("TXFE after the TDR write", isr, B_TXFE, false);
    fx.at(t0 + READY + 2);
    clear_one(&mut fx, "TXFE", B_TXFE, TXFECF);
}

#[test]
fn usart_014_icr_clear_each() {
    // The NE sub-case needs the v2 pin view (tests/usart/DEFERRED.md).
    icr_rx_cases();
    icr_line_cases();
    icr_tx_cases();
}

#[test]
fn usart_014_icr_reserved_ignored() {
    let mut fx = Fx::new("USART-014-icr-clears-flags");
    let t0 = fx.setup(TE | RE);
    fx.at(t0 + 1700);
    let before = fx.r(ISR);
    fx.bit_is("TC", before, B_TC, true);
    fx.bit_is("IDLE", before, B_IDLE, true);
    let after = fx.w_then(ICR, 0xFFFC_0400, ISR);
    fx.value_is("ISR after reserved ICR bits", after, before);
}

#[test]
fn usart_015_errors_sticky() {
    let fmt7e = format(7, Parity::Even, StopBits::One);
    let mut fx = received(
        "USART-015-error-flags-sticky",
        0,
        PCE,
        chr(0x35, Some(true), false, fmt7e),
    );
    fx.flag("RXNE", B_RXNE, true);
    fx.r(RDR);
    fx.flag("PE after the RDR read", B_PE, true);
    fx.flag("FE after the RDR read", B_FE, true);
    let isr = fx.w_then(ICR, PECF | FECF, ISR);
    fx.bit_is("PE", isr, B_PE, false);
    fx.bit_is("FE", isr, B_FE, false);
}

#[test]
fn usart_016_rqr_zero_bits() {
    let mut fx = Fx::new("USART-016-rqr-requests");
    let t0 = fx.setup(TE | RE | FIFOEN);
    fx.rx(t0 + READY, ch(0x11));
    fx.at(t0 + READY + 1540);
    fx.flag("RXFNE", B_RXNE, true);
    let isr = fx.w_then(RQR, 0, ISR);
    fx.bit_is("RXFNE after RQR = 0", isr, B_RXNE, true);
    fx.bit_is("SBKF after RQR = 0", isr, B_SBKF, false);
    fx.tx_is(&[]);
    let isr = fx.w_then(RQR, RXFRQ, ISR);
    fx.bit_is("RXFNE after RXFRQ", isr, B_RXNE, false);
}

const CONFIG: [u32; 6] = [CR2, CR3, BRR, PRESC, RTOR, GTPR];

#[test]
fn usart_017_ue_off_stops_tx() {
    let mut fx = Fx::new("USART-017-ue-clear-stops, USART-123-line-drive-cut");
    let t0 = fx.setup(TE);
    fx.at(t0 + READY);
    fx.w(TDR, 0x00);
    fx.adv(1);
    let t_s = fx.t_s(1);
    let config: Vec<u32> = CONFIG.iter().map(|&o| fx.r(o)).collect();
    fx.at(t_s + 480);
    fx.w(CR1, TE);
    fx.adv(3200);
    fx.tx_is(&[
        (t_s, BusDrive::Start(ch(0x00))),
        (t_s + 480, BusDrive::Abort),
    ]);
    for (&offset, value) in CONFIG.iter().zip(config) {
        fx.is(offset, value);
    }
}

#[test]
fn usart_017_ue_off_keeps_config() {
    let mut fx = Fx::new("USART-017-ue-clear-stops");
    fx.cfg(0x200, 0x2000, 0x1000);
    fx.w(CR1, UE);
    fx.w(CR1, 0);
    fx.is(CR2, 0x2000);
    fx.is(CR3, 0x1000);
    fx.is(BRR, 0x200);
}

/// Two characters unread (RXNE = 1, ORE = 1), then IDLE; returns the ISR read in the instant of the UE = 0 write.
fn overrun_then_ue_off(fx: &mut Fx) -> u32 {
    let t0 = fx.setup(TE | RE);
    let t_r = t0 + READY;
    fx.rx(t_r, ch(0x11));
    fx.rx(t_r + 1600, ch(0x22));
    fx.at(t_r + 3 * 1600);
    fx.flag("ORE", B_ORE, true);
    fx.flag("IDLE", B_IDLE, true);
    fx.w_then(CR1, TE | RE, ISR)
}

#[test]
fn usart_018_ue_off_resets_isr() {
    let mut fx = Fx::new("USART-018-ue-clear-isr-reset (C2)");
    let isr = overrun_then_ue_off(&mut fx);
    fx.value_is("ISR after UE=0", isr, ISR_RESET_FULL);
    let mut fx = Fx::of(
        "USART-018-ue-clear-isr-reset (C2, UART4)",
        UsartInstance::Uart4,
    );
    let isr = overrun_then_ue_off(&mut fx);
    fx.value_is("ISR after UE=0", isr, ISR_RESET_BASIC);
    let mut fx = Fx::new("USART-018-ue-clear-isr-reset (C2, FIFOEN=1)");
    let t0 = fx.setup(TE | RE | FIFOEN);
    fx.at(t0 + 100);
    for data in 1..=3 {
        fx.w(TDR, data);
    }
    fx.flag("TXFE with 3 entries", B_TXFE, false);
    let isr = fx.w_then(CR1, TE | RE | FIFOEN, ISR);
    fx.value_is("ISR after UE=0", isr, ISR_RESET_FULL);
}

#[test]
fn usart_019_ue_off_drops_dma() {
    let mut fx = Fx::new("USART-019-ue-off-dma-low");
    let t0 = fx.setup_with(0, DMAT | DMAR, TE | RE);
    fx.rx(t0 + READY, ch(0x11));
    fx.at(t0 + READY + 1540);
    fx.tx_dma_is(true);
    fx.rx_dma_is(true);
    fx.w(CR1, TE | RE);
    fx.tx_dma_is(false);
    fx.rx_dma_is(false);
}

#[test]
fn usart_020_regs_without_kerck() {
    let mut fx = Fx::unclocked("USART-020-registers-clock-stopped", UsartInstance::Usart1);
    fx.w(BRR, 0x1234);
    fx.is(BRR, 0x1234);
    fx.w(CR2, 0x2000);
    fx.is(CR2, 0x2000);
}
