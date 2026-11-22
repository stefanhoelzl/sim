//! USART-060-start-bit-search, USART-065-rdr-load..USART-080-character-match: the receiver (crates/sim-periph-stm32/spec/usart/tests.md "Receiver"). The sub-bit tests of USART-024-rx-oversampling and
//! USART-061-start-bit-reject..USART-064-onebit-sampling wait for the v2 pin view (tests/usart/DEFERRED.md).

use crate::fixture::{Fx, READY, brk, ch, chr, fmt, format};
use crate::regs::*;
use sim_iface::{Format, Parity, StopBits, Symbol};

/// A receiver: setup(RE | `bits`) with CR2 = `cr2`, CR3 = `cr3`. Returns the fixture and `t_r` = ready.
fn receiver(id: &'static str, cr2: u32, cr3: u32, bits: u32) -> (Fx, u64) {
    let mut fx = Fx::new(id);
    let t0 = fx.setup_with(cr2, cr3, RE | bits);
    (fx, t0 + READY)
}

/// A character in `format` with intact stop bits and no parity bit.
fn in_format(data: u16, format: Format) -> Symbol {
    chr(data, None, true, format)
}

#[test]
fn usart_060_re_gating() {
    let mut fx = Fx::new("USART-060-start-bit-search");
    let t0 = fx.setup(TE);
    let t_r = t0 + READY;
    fx.rx(t_r, ch(0x55));
    for kc in [100, 1540, 3200] {
        fx.at(t_r + kc);
        let isr = fx.r(ISR);
        for (name, bit) in [("RXNE", B_RXNE), ("BUSY", B_BUSY), ("FE", B_FE)] {
            fx.bit_is(name, isr, bit, false);
        }
    }
    fx.w(CR1, UE | TE | RE);
    let t_r2 = fx.now() + 1700;
    fx.rx(t_r2, ch(0x55));
    fx.flag_at("RXNE", B_RXNE, t_r2 + 1540, true);
    fx.is(RDR, 0x55);
}

/// Receives `symbol` at `t_r` and asserts RXNE = 0 at `t_r` + `rxne` - 1 and RXNE = 1 at `t_r` + `rxne`.
fn rxne_at(fx: &mut Fx, t_r: u64, symbol: Symbol, rxne: u64) {
    fx.rx(t_r, symbol);
    fx.flag_at("RXNE", B_RXNE, t_r + rxne - 1, false);
    fx.flag_at("RXNE", B_RXNE, t_r + rxne, true);
}

#[test]
fn usart_065_rxne_1stop() {
    let (mut fx, t_r) = receiver("USART-065-rdr-load", 0, 0, 0);
    rxne_at(&mut fx, t_r, ch(0xA5), 1540);
    fx.is(RDR, 0xA5);
}

#[test]
fn usart_065_rxne_2stop() {
    let (mut fx, t_r) = receiver("USART-065-rdr-load", STOP_TWO, 0, 0);
    let f = format(8, Parity::None, StopBits::Two);
    rxne_at(&mut fx, t_r, in_format(0x81, f), 1600);
}

#[test]
fn usart_065_rxne_1_5stop() {
    let (mut fx, t_r) = receiver("USART-065-rdr-load", STOP_ONE_HALF, 0, 0);
    let f = format(8, Parity::None, StopBits::OneAndHalf);
    rxne_at(&mut fx, t_r, in_format(0x81, f), 1680);
}

#[test]
fn usart_065_rxne_half_stop() {
    let (mut fx, t_r) = receiver("USART-065-rdr-load", STOP_HALF, 0, 0);
    let f = format(8, Parity::None, StopBits::Half);
    fx.rx(t_r, in_format(0x81, f));
    fx.flag_at(
        "RXNE (lower bound)",
        B_RXNE,
        t_r + 8 * 160 + 10 * 10 - 1,
        false,
    );
    fx.flag_at("RXNE (upper bound)", B_RXNE, t_r + 1520, true);
    fx.is(RDR, 0x81);
    let t_r2 = t_r + 1600;
    fx.rx(t_r2, chr(0x81, None, false, f));
    fx.flag_at("RXNE", B_RXNE, t_r2 + 1520, true);
    fx.flag("FE (no stop-bit sampling)", B_FE, false);
}

#[test]
fn usart_066_rdr_read() {
    let (mut fx, t_r) = receiver("USART-066-rdr-read", 0, 0, 0);
    rxne_at(&mut fx, t_r, ch(0xA5), 1540);
    let (rdr, isr) = fx.r_then(RDR, ISR);
    fx.value_is("RDR", rdr, 0xA5);
    fx.bit_is("RXNE in the read instant", isr, B_RXNE, false);
}

/// Reconfigures CR1 to RE | UE | `bits` through UE = 0; then receives `symbol` and returns the RDR read at its
/// RXNE instant `t_r` + `rxne` (asserting RXNE = 1 there).
fn reconfigure_and_receive(fx: &mut Fx, bits: u32, symbol: Symbol, rxne: u64) -> u32 {
    fx.w(CR1, RE);
    fx.w(CR1, RE | UE | bits);
    let t_r = fx.now() + 2000;
    fx.rx(t_r, symbol);
    fx.flag_at("RXNE", B_RXNE, t_r + rxne, true);
    fx.r(RDR)
}

#[test]
fn usart_066_rdr_unused_bits() {
    let (mut fx, t_r) = receiver("USART-066-rdr-read (P18)", 0, 0, M0);
    fx.rx(
        t_r,
        in_format(0x1FF, format(9, Parity::None, StopBits::One)),
    );
    fx.flag_at("RXNE", B_RXNE, t_r + 1700, true);
    fx.is(RDR, 0x1FF);
    let rdr = reconfigure_and_receive(&mut fx, 0, ch(0x00), 1540);
    fx.value_is("RDR (M=00, bit 8 not stale)", rdr, 0x000);
    let f7 = format(7, Parity::None, StopBits::One);
    let rdr = reconfigure_and_receive(&mut fx, M1, in_format(0x7F, f7), 1380);
    fx.value_is("RDR (M=10)", rdr, 0x07F);
}

#[test]
fn usart_067_rxfrq() {
    let (mut fx, t_r) = receiver("USART-067-rxfrq-discard", 0, 0, 0);
    rxne_at(&mut fx, t_r, ch(0x11), 1540);
    let isr = fx.w_then(RQR, RXFRQ, ISR);
    fx.bit_is("RXNE after RXFRQ", isr, B_RXNE, false);
    rxne_at(&mut fx, t_r + 1600, ch(0x42), 1540);
    fx.flag("ORE", B_ORE, false);
    fx.is(RDR, 0x42);
}

#[test]
fn usart_067_rxfrq_fifo() {
    let (mut fx, t_r) = receiver("USART-067-rxfrq-discard", 0, 0, FIFOEN);
    let next = fx.rx_frames(t_r, &[0x01, 0x02, 0x03, 0x04]);
    fx.flag("RXFNE", B_RXNE, true);
    let isr = fx.w_then(RQR, RXFRQ, ISR);
    fx.bit_is("RXFNE after RXFRQ", isr, B_RXNE, false);
    rxne_at(&mut fx, next, ch(0x05), 1540);
    fx.is(RDR, 0x05);
}

#[test]
fn usart_068_fe() {
    let (mut fx, t_r) = receiver("USART-068-framing-error", 0, 0, 0);
    fx.rx(t_r, chr(0x55, None, false, fmt()));
    fx.at(t_r + 1540);
    fx.flag("FE", B_FE, true);
    fx.flag("RXNE", B_RXNE, true);
    fx.is(RDR, 0x55);
}

#[test]
fn usart_069_second_stop_unchecked() {
    // The part "only the second stop bit broken" is met by construction on the line interface
    // (tests/usart/DEFERRED.md).
    let (mut fx, t_r) = receiver("USART-069-second-stop-unchecked", STOP_TWO, 0, 0);
    let f = format(8, Parity::None, StopBits::Two);
    rxne_at(&mut fx, t_r, in_format(0x55, f), 1600);
    fx.flag("FE (intact stop bits)", B_FE, false);
    fx.r(RDR);
    rxne_at(&mut fx, t_r + 1760, chr(0x55, None, false, f), 1600);
    fx.flag("FE (broken stop bits)", B_FE, true);
}

#[test]
fn usart_070_break_rx() {
    let (mut fx, t_r) = receiver("USART-070-break-receive", 0, 0, 0);
    fx.rx(t_r, brk(10));
    fx.at(t_r + 1540);
    fx.flag("FE", B_FE, true);
    fx.flag("RXNE", B_RXNE, true);
    fx.is(RDR, 0x00);
}

#[test]
fn usart_071_pe() {
    let (mut fx, t_r) = receiver("USART-071-parity-error", 0, 0, M0 | PCE | PS);
    let f = format(8, Parity::Odd, StopBits::One);
    rxne_at(&mut fx, t_r, chr(0x03, Some(false), true, f), 1700);
    fx.flag("PE (bad parity)", B_PE, true);
    fx.w(ICR, PECF);
    fx.r(RDR);
    rxne_at(&mut fx, t_r + 1760, chr(0x03, Some(true), true, f), 1700);
    fx.flag("PE (good parity)", B_PE, false);
}

#[test]
fn usart_072_ore() {
    let (mut fx, t_r1) = receiver("USART-072-overrun-error", 0, 0, 0);
    let t_r2 = t_r1 + 1600;
    fx.rx(t_r1, ch(0x11));
    fx.rx(t_r2, ch(0x22));
    fx.flag_at("ORE", B_ORE, t_r2 + 1539, false);
    fx.flag_at("ORE", B_ORE, t_r2 + 1540, true);
    fx.is(RDR, 0x11);
    fx.w(ICR, ORECF);
    rxne_at(&mut fx, t_r2 + 1600, ch(0x33), 1540);
    fx.is(RDR, 0x33);
}

#[test]
fn usart_072_no_ore_when_read() {
    let (mut fx, t_r1) = receiver("USART-072-overrun-error", 0, 0, 0);
    rxne_at(&mut fx, t_r1, ch(0x11), 1540);
    fx.is(RDR, 0x11);
    rxne_at(&mut fx, t_r1 + 1600, ch(0x22), 1540);
    fx.flag("ORE", B_ORE, false);
    fx.is(RDR, 0x22);
}

#[test]
fn usart_073_ovrdis() {
    let (mut fx, t_r) = receiver("USART-073-ovrdis-no-overrun", 0, OVRDIS, 0);
    fx.rx_frames(t_r, &[0x11, 0x22]);
    fx.flag("ORE", B_ORE, false);
    fx.flag("RXNE", B_RXNE, true);
    fx.is(RDR, 0x22);
    let (mut fx, t_r) = receiver("USART-073-ovrdis-no-overrun", 0, OVRDIS, FIFOEN);
    fx.rx_frames(t_r, &[0x11, 0x22]);
    fx.flag("RXFNE", B_RXNE, true);
    let (_, isr) = fx.r_then(RDR, ISR);
    fx.bit_is("RXFNE after one read (RXFIFO bypassed)", isr, B_RXNE, false);
}

#[test]
fn usart_074_idle() {
    let (mut fx, t_r) = receiver("USART-074-idle-detect", 0, 0, 0);
    fx.at(t_r);
    fx.w(ICR, IDLECF);
    fx.rx(t_r, ch(0x11));
    let t_e = t_r + 1600;
    fx.flag_at("IDLE", B_IDLE, t_e + 1599, false);
    fx.flag_at("IDLE", B_IDLE, t_e + 1600, true);
}

#[test]
fn usart_074_idle_after_enable() {
    let mut fx = Fx::new("USART-074-idle-detect (C4)");
    let t0 = fx.setup(RE);
    fx.flag_at("IDLE", B_IDLE, t0 + 1600, false);
    fx.flag_at("IDLE", B_IDLE, t0 + 1601, true);
}

#[test]
fn usart_075_idle_once() {
    let mut fx = Fx::new("USART-075-idle-once");
    let t0 = fx.setup(RE);
    fx.flag_at("IDLE", B_IDLE, t0 + 1601, true);
    fx.at(t0 + 1700);
    fx.w(ICR, IDLECF);
    fx.flag_at("IDLE (5 idle frames)", B_IDLE, t0 + 1700 + 5 * 1600, false);
    let t_r = fx.now();
    fx.rx(t_r, ch(0x11));
    fx.flag_at("IDLE after a character", B_IDLE, t_r + 3200, true);
}

#[test]
fn usart_076_busy() {
    let (mut fx, t_r) = receiver("USART-076-busy-flag", 0, 0, 0);
    fx.rx(t_r, ch(0x11));
    for (kc, want) in [(99, false), (100, true), (1539, true), (1540, false)] {
        fx.flag_at("BUSY", B_BUSY, t_r + kc, want);
    }
}

/// A receiver with RTOEN = 1 and RTOR = `rto`, CR2 = RTOEN | `cr2`, that got `symbol` at `t_r`. Returns `t_r`.
fn timeout_rx(fx: &mut Fx, cr2: u32, rto: u32, symbol: Symbol) -> u64 {
    fx.w(RTOR, rto);
    let t0 = fx.setup_with(RTOEN | cr2, 0, RE);
    fx.rx(t0 + READY, symbol);
    t0 + READY
}

/// Asserts RTOF = 0 at `t_e` + 20·160 and RTOF = 1 at `t_e` + 20·160 + 1 (RTO = 20).
fn rtof_after_20(fx: &mut Fx, t_e: u64) {
    fx.flag_at("RTOF", B_RTOF, t_e + 20 * 160, false);
    fx.flag_at("RTOF", B_RTOF, t_e + 20 * 160 + 1, true);
}

#[test]
fn usart_077_rto() {
    let mut fx = Fx::new("USART-077-receiver-timeout");
    let t_r = timeout_rx(&mut fx, 0, 20, ch(0x11));
    let t_e = t_r + 1600;
    rtof_after_20(&mut fx, t_e);
    fx.flag_at("RTOF (RM bound)", B_RTOF, t_e + 20 * 160 + 2 * 10 + 1, true);
}

#[test]
fn usart_077_rto_restart() {
    let mut fx = Fx::new("USART-077-receiver-timeout");
    let t_r = timeout_rx(&mut fx, 0, 20, ch(0x11));
    let t_e = t_r + 1600;
    fx.rx(t_e + 15 * 160, ch(0x22));
    fx.flag_at("RTOF", B_RTOF, t_e + 20 * 160 + 1, false);
    fx.flag_at("RTOF", B_RTOF, t_e + 25 * 160, false);
    rtof_after_20(&mut fx, t_e + 15 * 160 + 1600);
}

#[test]
fn usart_077_rto_stop_variants() {
    let cases = [
        (STOP_HALF, StopBits::Half, 9 * 160),
        (STOP_TWO, StopBits::Two, 11 * 160),
    ];
    for (stop, bits, end) in cases {
        let mut fx = Fx::new("USART-077-receiver-timeout");
        let f = format(8, Parity::None, bits);
        let t_r = timeout_rx(&mut fx, stop, 20, in_format(0x11, f));
        rtof_after_20(&mut fx, t_r + end);
    }
}

#[test]
fn usart_078_rtor_onfly() {
    let mut fx = Fx::new("USART-078-rtor-write-timeout");
    let t_r = timeout_rx(&mut fx, 0, 1000, ch(0x11));
    let t_w = t_r + 1600 + 50 * 160;
    fx.flag_at("RTOF before the RTOR write", B_RTOF, t_w, false);
    fx.w(RTOR, 10);
    fx.flag_at("RTOF", B_RTOF, t_w + 1, true);
}

#[test]
fn usart_079_rto_re0() {
    let mut fx = Fx::new("USART-079-timeout-re-off");
    let t_r = timeout_rx(&mut fx, 0, 5, ch(0x11));
    let t_e = t_r + 1600;
    fx.at(t_e);
    fx.w(CR1, UE);
    fx.flag_at("RTOF (RE=0)", B_RTOF, t_e + 10 * 160, false);
    let t1 = fx.now();
    fx.w(CR1, UE | RE);
    fx.flag_at("RTOF after RE=1", B_RTOF, t1 + 1, true);
}

#[test]
fn usart_080_cmf() {
    let (mut fx, t_r) = receiver("USART-080-character-match", add(0x0A), 0, 0);
    fx.rx(t_r, ch(0x0A));
    fx.flag_at("CMF", B_CMF, t_r + 1539, false);
    fx.flag_at("CMF", B_CMF, t_r + 1540, true);
    fx.w(ICR, CMCF);
    fx.r(RDR);
    rxne_at(&mut fx, t_r + 1600, ch(0x0B), 1540);
    fx.flag("CMF (no match)", B_CMF, false);
}

#[test]
fn usart_080_cmf_7bit() {
    let f7 = format(7, Parity::None, StopBits::One);
    for (add_value, cmf) in [(0x8A, false), (0x0A, true)] {
        let (mut fx, t_r) = receiver("USART-080-character-match (P16)", add(add_value), 0, M1);
        fx.rx(t_r, in_format(0x0A, f7));
        fx.flag_at("RXNE", B_RXNE, t_r + 1380, true);
        fx.flag(&format!("CMF (ADD={add_value:#x})"), B_CMF, cmf);
    }
}
