//! USART-026-frame-format..USART-036-pin-swap: character format on the line (crates/sim-periph-stm32/spec/usart/tests.md "Character format"). The pin-level
//! tests `usart_034_txinv`, `usart_035_rxinv` and `usart_036_swap` wait for the v2 pin view (tests/usart/DEFERRED.md).

use crate::fixture::{Fx, READY, ch, chr, format};
use crate::regs::*;
use sim_iface::{Format, Parity, StopBits, Symbol};

/// setup(TE | `bits`) with CR2 = `cr2`; TDR = `data[0]` at ready and, if given, `data[1]` at ready + 1 (once the
/// first has moved, so the two frames are back to back); then the time runs until both have started.
fn send(id: &'static str, cr2: u32, bits: u32, data: &[u32]) -> Fx {
    let mut fx = Fx::new(id);
    let t0 = fx.setup_with(cr2, 0, TE | bits);
    fx.at(t0 + READY);
    for &d in data {
        fx.w(TDR, d);
        fx.adv(1);
    }
    fx.adv(2100);
    fx
}

/// Asserts TC = 0 at `kc` - 1 and TC = 1 at `kc`.
fn tc_at(fx: &mut Fx, kc: u64) {
    fx.flag_at("TC", B_TC, kc - 1, false);
    fx.flag_at("TC", B_TC, kc, true);
}

/// A character in `format` with intact stop bits.
fn sym(data: u16, parity_bit: Option<bool>, format: Format) -> Symbol {
    chr(data, parity_bit, true, format)
}

#[test]
fn usart_026_frame_8n1() {
    let mut fx = Fx::new("USART-026-frame-format, USART-121-line-drive-char");
    let t0 = fx.setup(TE);
    fx.at(t0 + READY);
    fx.w(TDR, 0xA5);
    fx.adv(1);
    let t_s = fx.t_s(1);
    tc_at(&mut fx, t_s + 1600);
    fx.tx_is(&[(t0 + READY + 1, sim_iface::BusDrive::Start(ch(0xA5)))]);
}

#[test]
fn usart_027_m_9bit() {
    let mut fx = Fx::new("USART-027-data-bits-decode");
    let t0 = fx.setup(TE | M0);
    fx.at(t0 + READY);
    fx.w(TDR, 0x1A5);
    fx.adv(1);
    fx.symbol_is(1, sym(0x1A5, None, format(9, Parity::None, StopBits::One)));
    let t_s = fx.t_s(1);
    tc_at(&mut fx, t_s + 11 * 160);
}

#[test]
fn usart_027_m_7bit() {
    let mut fx = send("USART-027-data-bits-decode", 0, M1, &[0x7F, 0x80]);
    let f7 = format(7, Parity::None, StopBits::One);
    fx.symbol_is(1, sym(0x7F, None, f7));
    fx.symbol_is(2, sym(0x00, None, f7));
    let t_s2 = fx.t_s(2);
    tc_at(&mut fx, t_s2 + 9 * 160);
}

#[test]
fn usart_027_m11() {
    let fx = send("USART-027-data-bits-decode (P10)", 0, M1 | M0, &[0x1A5]);
    fx.symbol_is(1, ch(0xA5));
    fx.new_warnings(0, 1, "M = 11");
}

/// Two frames with CR2 = `stop`: the format's stop bits are `want` and the second starts `gap` kc after the
/// first. Returns the fixture and `t_S1`.
fn two_frames(stop: u32, want: StopBits, gap: u64) -> (Fx, u64) {
    let fx = send("USART-028-stop-bits-decode", stop, 0, &[0x01, 0x02]);
    let f = format(8, Parity::None, want);
    fx.symbol_is(1, sym(0x01, None, f));
    let t_s1 = fx.t_s(1);
    fx.start_is(2, t_s1 + gap, sym(0x02, None, f));
    (fx, t_s1)
}

#[test]
fn usart_028_stop2() {
    let (mut fx, t_s1) = two_frames(STOP_TWO, StopBits::Two, 11 * 160);
    tc_at(&mut fx, t_s1 + 22 * 160);
}

#[test]
fn usart_028_stop1_boundary() {
    let mut fx = Fx::new("USART-028-stop-bits-decode");
    let t0 = fx.setup(TE);
    fx.at(t0 + READY);
    fx.w(TDR, 0x01);
    fx.adv(1);
    fx.symbol_is(1, ch(0x01));
    let t_s = fx.t_s(1);
    tc_at(&mut fx, t_s + 1600);
}

#[test]
fn usart_028_stop_half() {
    two_frames(STOP_HALF, StopBits::Half, 1520);
}

#[test]
fn usart_028_stop_one_half() {
    two_frames(STOP_ONE_HALF, StopBits::OneAndHalf, 1680);
}

#[test]
fn usart_029_lsb_first() {
    let fx = send("USART-029-bit-order", 0, 0, &[0x01]);
    fx.symbol_is(1, ch(0x01));
}

#[test]
fn usart_029_msb_first() {
    let cases = [
        (0, 0x01, 0x80, 8),
        (M0, 0x100, 0x001, 9),
        (M1, 0x40, 0x01, 7),
    ];
    for (bits, tdr, data, data_bits) in cases {
        let fx = send("USART-029-bit-order", MSBFIRST, bits, &[tdr]);
        fx.symbol_is(
            1,
            sym(data, None, format(data_bits, Parity::None, StopBits::One)),
        );
    }
}

#[test]
fn usart_030_parity_even_8() {
    let fx = send("USART-030-tx-parity", 0, PCE, &[0x35, 0xB5]);
    let f = format(7, Parity::Even, StopBits::One);
    fx.symbol_is(1, sym(0x35, Some(false), f));
    fx.symbol_is(2, sym(0x35, Some(false), f));
}

#[test]
fn usart_030_parity_odd() {
    let fx = send("USART-030-tx-parity", 0, PCE | PS, &[0xFF, 0x80]);
    let f = format(7, Parity::Odd, StopBits::One);
    fx.symbol_is(1, sym(0x7F, Some(false), f));
    fx.symbol_is(2, sym(0x00, Some(true), f));
}

#[test]
fn usart_030_parity_9bit() {
    let fx = send("USART-030-tx-parity", 0, M0 | PCE, &[0x0B, 0x03]);
    let f = format(8, Parity::Even, StopBits::One);
    fx.symbol_is(1, sym(0x0B, Some(true), f));
    fx.symbol_is(2, sym(0x03, Some(false), f));
}

#[test]
fn usart_030_parity_7bit() {
    let mut fx = send("USART-030-tx-parity", 0, M1 | PCE, &[0x01, 0x41]);
    let f = format(6, Parity::Even, StopBits::One);
    fx.symbol_is(1, sym(0x01, Some(true), f));
    fx.symbol_is(2, sym(0x01, Some(true), f));
    let t_s2 = fx.t_s(2);
    tc_at(&mut fx, t_s2 + 9 * 160);
}

#[test]
fn usart_031_rx_parity_in_rdr() {
    let mut fx = Fx::new("USART-031-rx-parity-in-data");
    let t0 = fx.setup(RE | PCE);
    let f = format(7, Parity::Even, StopBits::One);
    let t_r = t0 + READY;
    fx.rx(t_r, sym(0x35, Some(false), f));
    fx.at(t_r + 1540);
    fx.flag("PE", B_PE, false);
    fx.is(RDR, 0x35);
    fx.rx(t_r + 1600, sym(0x35, Some(true), f));
    fx.at(t_r + 1600 + 1540);
    fx.flag("PE", B_PE, true);
    fx.is(RDR, 0xB5);
}

#[test]
fn usart_032_tdr_mask() {
    let mut fx = Fx::new("USART-032-tdr-bits-sent");
    let t0 = fx.setup(TE);
    fx.at(t0 + READY);
    fx.w(TDR, 0x1AA);
    fx.adv(1);
    fx.symbol_is(1, ch(0xAA));
    let t_s = fx.t_s(1);
    tc_at(&mut fx, t_s + 1600);
}

#[test]
fn usart_033_datainv_tx() {
    let fx = send("USART-033-data-inversion", DATAINV, 0, &[0x0F]);
    fx.symbol_is(1, ch(0xF0));
    let fx = send("USART-033-data-inversion", DATAINV, M0 | PCE, &[0x01]);
    fx.symbol_is(
        1,
        sym(0xFE, Some(false), format(8, Parity::Even, StopBits::One)),
    );
}

#[test]
fn usart_033_datainv_rx() {
    let mut fx = Fx::new("USART-033-data-inversion");
    let t0 = fx.setup_with(DATAINV, 0, RE);
    fx.rx(t0 + READY, ch(0xF0));
    fx.at(t0 + READY + 1540);
    fx.flag("RXNE", B_RXNE, true);
    fx.is(RDR, 0x0F);
}

/// Asserts that at least one warning was raised.
fn warned(fx: &Fx, what: &str) {
    assert!(fx.nwarn() >= 1, "{}: no warning for {what}", fx.id());
}

#[test]
fn usart_034_v1_deviation() {
    let mut fx = Fx::new("USART-034-tx-inversion (v1 deviation)");
    let t0 = fx.setup_with(TXINV, 0, TE);
    fx.at(t0 + READY);
    fx.w(TDR, 0x0F);
    fx.adv(1);
    fx.start_is(1, t0 + READY + 1, ch(0x0F));
    warned(&fx, "TXINV");
}

#[test]
fn usart_035_v1_deviation() {
    let mut fx = Fx::new("USART-035-rx-inversion (v1 deviation)");
    let t0 = fx.setup_with(RXINV, 0, RE);
    let t_r = t0 + READY;
    fx.rx(t_r, ch(0xA5));
    fx.at(t_r + 1540);
    fx.flag("RXNE", B_RXNE, true);
    fx.flag("FE", B_FE, false);
    fx.is(RDR, 0xA5);
    warned(&fx, "RXINV");
}

#[test]
fn usart_036_v1_deviation() {
    let mut fx = Fx::new("USART-036-pin-swap (v1 deviation)");
    let t0 = fx.setup_with(SWAP, 0, TE | RE);
    fx.at(t0 + READY);
    fx.w(TDR, 0x55);
    fx.adv(1);
    fx.start_is(1, t0 + READY + 1, ch(0x55));
    let t_r = t0 + READY + 10;
    fx.rx(t_r, ch(0x3C));
    fx.at(t_r + 1540);
    fx.flag("RXNE", B_RXNE, true);
    fx.is(RDR, 0x3C);
    warned(&fx, "SWAP");
}
