//! USART-121-line-drive-char..USART-125-line-end-truncated: the line interface of docs/reference/interfaces/uart.md (crates/sim-periph-stm32/spec/usart/tests.md "Line interface").

use crate::fixture::{Fx, READY, brk, ch, chr, format, t};
use crate::regs::*;
use sim_iface::{Level as LineLevel, Parity, StopBits};
use sim_periph::{Reset, SimDuration};

#[test]
fn usart_121_symbol_fields() {
    let mut fx = Fx::new("USART-121-line-drive-char");
    let t0 = fx.setup_with(STOP_TWO, 0, TE | M0 | PCE | PS);
    fx.at(t0 + 1 + 12 * 160);
    fx.w(TDR, 0x0B);
    fx.adv(1);
    fx.w(TDR, 0x0C);
    let t_s1 = fx.t_s(1);
    fx.at(t_s1 + 12 * 160);
    let f = format(8, Parity::Odd, StopBits::Two);
    fx.symbol_is(1, chr(0x0B, Some(false), true, f));
    fx.start_is(2, t_s1 + 12 * 160, chr(0x0C, Some(true), true, f));
}

#[test]
fn usart_122_break_symbol() {
    let mut fx = Fx::new("USART-122-line-drive-break");
    let t0 = fx.setup(TE);
    fx.at(t0 + READY);
    fx.w(RQR, SBKRQ);
    fx.adv(1);
    fx.symbol_is(1, brk(10));
    let t_b = fx.t_s(1);
    fx.at(t_b + 100);
    fx.w(TDR, 0x55);
    fx.at(t_b + 12 * 160);
    fx.start_is(2, t_b + 12 * 160, ch(0x55));
}

/// Asserts that the `Abort`s of `tx()` are exactly at `want` (kc).
fn aborts_are(fx: &Fx, want: &[u64]) {
    let want: Vec<_> = want.iter().map(|&kc| crate::fixture::t(kc)).collect();
    assert_eq!(fx.aborts(), want, "{}: Aborts on line_drive", fx.id());
}

#[test]
fn usart_123_abort() {
    let mut fx = Fx::new("USART-123-line-drive-cut (a, c)");
    let t0 = fx.setup(TE);
    fx.at(t0 + READY);
    fx.w(TDR, 0x00);
    fx.adv(1);
    let t_s = fx.t_s(1);
    fx.at(t_s + 480);
    fx.w(CR1, TE);
    aborts_are(&fx, &[t_s + 480]);
    fx.at(t_s + 500);
    fx.w(CR1, TE | UE);
    fx.adv(1700);
    fx.w(CR1, TE);
    fx.adv(3200);
    assert_eq!(
        fx.tx().len(),
        2,
        "USART-123-line-drive-cut (c): tx() after UE=0 while idle"
    );
    let mut fx = Fx::new("USART-123-line-drive-cut (b)");
    let t0 = fx.setup(TE);
    fx.at(t0 + READY);
    fx.w(RQR, SBKRQ);
    fx.adv(1);
    let t_b = fx.t_s(1);
    fx.at(t_b + 800);
    fx.w(CR1, TE);
    aborts_are(&fx, &[t_b + 800]);
}

#[test]
fn usart_123_abort_reset() {
    let mut fx = Fx::new("USART-123-line-drive-cut, USART-117-reset-input");
    let t0 = fx.setup(TE);
    fx.at(t0 + READY);
    fx.w(TDR, 0x00);
    fx.adv(1);
    let t_s = fx.t_s(1);
    fx.at(t_s + 480);
    fx.reset(Reset::Asserted);
    let reaction = t(t_s + 480) + SimDuration::from_ps(1);
    fx.at_time(reaction + SimDuration::from_ps(1));
    assert_eq!(fx.aborts(), [reaction], "{}: Aborts on line_drive", fx.id());
}

#[test]
fn usart_124_rx_t0() {
    let mut fx = Fx::new("USART-124-line-start-receive");
    let t0 = fx.setup(RE);
    let t_r = t0 + READY;
    fx.rx(t_r, ch(0xC3));
    fx.flag_at("RXNE", B_RXNE, t_r + 1539, false);
    fx.flag_at("RXNE", B_RXNE, t_r + 1540, true);
    fx.is(RDR, 0xC3);
    fx.w(CR1, UE);
    let t_r2 = fx.now() + 100;
    fx.rx(t_r2, ch(0xC3));
    fx.flag_at("RXNE (RE=0)", B_RXNE, t_r2 + 1540, false);
    fx.w(CR1, UE | RE);
    let t_r3 = fx.now() + 2000;
    fx.rx(
        t_r3,
        chr(0x7F, None, true, format(7, Parity::None, StopBits::One)),
    );
    fx.at(t_r3 + 1540);
    fx.flag("RXNE (7-bit sender)", B_RXNE, true);
    fx.flag("FE (7-bit sender)", B_FE, false);
    fx.is(RDR, 0xFF);
}

/// rx(`t_r`, ch(0x00)) cut at `t_r` + 560 with `bits_sent` 3 and `line`; the time is at `t_r` + 1540, RXNE checked.
fn truncated(id: &'static str, line: LineLevel) -> Fx {
    let mut fx = Fx::new(id);
    let t0 = fx.setup(RE);
    let t_r = t0 + READY;
    fx.rx(t_r, ch(0x00));
    fx.cut(t_r + 560, 3, line);
    fx.flag_at("RXNE", B_RXNE, t_r + 1539, false);
    fx.flag_at("RXNE", B_RXNE, t_r + 1540, true);
    fx
}

#[test]
fn usart_125_truncated_high() {
    let mut fx = truncated("USART-125-line-end-truncated", LineLevel::High);
    fx.flag("FE", B_FE, false);
    fx.is(RDR, 0xFC);
}

#[test]
fn usart_125_truncated_low() {
    let mut fx = truncated("USART-125-line-end-truncated", LineLevel::Low);
    fx.flag("FE", B_FE, true);
    fx.is(RDR, 0x00);
}
