//! USART-021-kernel-prescaler..USART-025-brr-write, USART-126-kc-time-base: prescaler, baud rate, kernel clock (crates/sim-periph-stm32/spec/usart/tests.md "Clocks and baud rate").

use crate::fixture::{Fx, KC_PS, READY, bt, ch, chr, fmt, hz};
use crate::regs::*;
use sim_iface::{BitTime, Format};
use sim_periph::Instant;
use sim_periph_stm32::regs::usart_v4::UsartInstance;

/// The PRESC divisors of codes 0..11 (USART-021-kernel-prescaler).
const DIVS: [u32; 12] = [1, 2, 4, 6, 8, 10, 12, 16, 32, 64, 128, 256];

/// `time` plus `ps` picoseconds.
const fn plus_ps(time: Instant, ps: u64) -> Instant {
    Instant::from_ps(time.as_ps() + ps)
}

/// `fmt` with bit time `bit_time`.
fn fmt_at(bit_time: BitTime) -> Format {
    Format { bit_time, ..fmt() }
}

/// With UE = 0: BRR = `brr`, PRESC = `presc`; CR1 = TE | UE | `bits`; after 3 frames of `frame_kc` kernel cycles
/// TDR = 0x01. Returns `t_S` of that character.
fn send_one(fx: &mut Fx, brr: u32, presc: u32, bits: u32, frame_kc: u64) -> Instant {
    fx.cfg(brr, 0, 0);
    fx.w(PRESC, presc);
    let t0 = fx.now();
    fx.w(CR1, TE | UE | bits);
    fx.at(t0 + 3 * frame_kc);
    fx.w(TDR, 0x01);
    fx.adv(frame_kc / 10 + 1);
    fx.start(1).0
}

/// Asserts TC = 0 one kernel cycle before `t_s` + `frame_kc` kernel cycles and TC = 1 there.
fn tc_rises(fx: &mut Fx, t_s: Instant, frame_kc: u64) {
    fx.at_time(plus_ps(t_s, (frame_kc - 1) * KC_PS));
    fx.flag("TC", B_TC, false);
    fx.at_time(plus_ps(t_s, frame_kc * KC_PS));
    fx.flag("TC", B_TC, true);
}

#[test]
fn usart_021_presc_all_codes() {
    for (code, div) in (0_u32..).zip(DIVS) {
        let mut fx = Fx::new("USART-021-kernel-prescaler");
        let frame = u64::from(10 * 16 * div);
        let t_s = send_one(&mut fx, 0x0010, code, 0, frame);
        fx.symbol_is(1, chr(0x01, None, true, fmt_at(bt(16 * div))));
        tc_rises(&mut fx, t_s, frame);
    }
}

#[test]
fn usart_021_presc_reserved() {
    for code in 12..=15 {
        let mut fx = Fx::new("USART-021-kernel-prescaler");
        send_one(&mut fx, 0x0010, code, 0, 10 * 16 * 256);
        fx.symbol_is(1, chr(0x01, None, true, fmt_at(bt(16 * 256))));
    }
}

#[test]
fn usart_022_over16() {
    for (brr, tbit, tc) in [
        (0x0341, 833, true),
        (0x008B, 139, true),
        (0x0010, 16, false),
    ] {
        let mut fx = Fx::new("USART-022-bit-time-over8-0");
        let frame = u64::from(10 * tbit);
        let t_s = send_one(&mut fx, brr, 0, 0, frame);
        fx.symbol_is(1, chr(0x01, None, true, fmt_at(bt(tbit))));
        if tc {
            tc_rises(&mut fx, t_s, frame);
        }
    }
}

#[test]
fn usart_022_tx_rx_same_rate() {
    let mut fx = Fx::new("USART-022-bit-time-over8-0");
    fx.cfg(0x0341, 0, 0);
    fx.w(CR1, RE | UE);
    let t_r = 20_000;
    fx.rx(t_r, chr(0x3C, None, true, fmt_at(bt(833))));
    fx.flag_at("RXNE", B_RXNE, t_r + 8017, false);
    fx.flag_at("RXNE", B_RXNE, t_r + 8018, true);
    fx.flag("PE", B_PE, false);
    fx.flag("FE", B_FE, false);
    fx.is(RDR, 0x3C);
}

#[test]
fn usart_023_over8() {
    for (brr, tbit, tc) in [
        (0x0681, 833, true),
        (0x0064, 52, false),
        (0x00A0, 80, false),
    ] {
        let mut fx = Fx::new("USART-023-bit-time-over8-1");
        let frame = u64::from(10 * tbit);
        let t_s = send_one(&mut fx, brr, 0, OVER8, frame);
        fx.symbol_is(1, chr(0x01, None, true, fmt_at(bt(tbit))));
        if tc {
            tc_rises(&mut fx, t_s, frame);
        }
    }
}

#[test]
fn usart_023_over8_brr3() {
    for (brr, tbit) in [(0x00A8, 80), (0x0007, 7)] {
        let mut fx = Fx::new("USART-023-bit-time-over8-1 (P9)");
        send_one(&mut fx, brr, 0, OVER8, u64::from(10 * tbit));
        fx.symbol_is(1, chr(0x01, None, true, fmt_at(bt(tbit))));
        fx.new_warnings(0, 1, "BRR out of range with OVER8=1");
    }
}

#[test]
fn usart_024_over8_rx() {
    let mut fx = Fx::new("USART-024-rx-oversampling");
    fx.cfg(0x00A0, 0, 0);
    fx.w(CR1, OVER8 | RE | UE);
    let t_r = READY;
    fx.rx(t_r, chr(0x5A, None, true, fmt_at(bt(80))));
    fx.flag_at("RXNE", B_RXNE, t_r + 779, false);
    fx.flag_at("RXNE", B_RXNE, t_r + 780, true);
    fx.is(RDR, 0x5A);
}

#[test]
fn usart_025_brr_rewrite() {
    let mut fx = Fx::new("USART-025-brr-write");
    let t0 = fx.setup(TE);
    fx.at(t0 + READY);
    fx.w(TDR, 0x01);
    fx.adv(1700);
    fx.symbol_is(1, ch(0x01));
    fx.w(CR1, TE);
    fx.w(BRR, 0x0140);
    let t1 = fx.now();
    fx.w(CR1, TE | UE);
    fx.at(t1 + 2 * 3200);
    fx.w(TDR, 0x01);
    fx.adv(3300);
    fx.symbol_is(2, chr(0x01, None, true, fmt_at(bt(320))));
}

/// One cycle of 8 MHz, in picoseconds.
const C8_PS: u64 = 125_000;

#[test]
fn usart_126_kernel_clock() {
    let mhz8 = Some(hz(8_000_000));
    let mut fx = Fx::clocked("USART-126-kc-time-base", UsartInstance::Usart1, mhz8);
    fx.setup(TE);
    fx.at_time(Instant::from_ps(300 * 1_000_000));
    fx.w(TDR, 0x00);
    fx.adv(10);
    let (t_s, _) = fx.start(1);
    let bit_8mhz =
        BitTime::of_clock(hz(8_000_000), std::num::NonZeroU32::new(160).unwrap()).unwrap();
    fx.symbol_is(1, chr(0x00, None, true, fmt_at(bit_8mhz)));
    fx.at_time(plus_ps(t_s, 200_000_000 - C8_PS));
    fx.flag("TC", B_TC, false);
    fx.at_time(plus_ps(t_s, 200_000_000));
    fx.flag("TC", B_TC, true);
    let t_x = plus_ps(t_s, 400_000_000);
    fx.at_time(t_x);
    fx.kernel_clock(None);
    fx.at_time(plus_ps(t_x, 10_000_000));
    fx.w(TDR, 0x00);
    let t_y = plus_ps(t_x, 1_000_000_000);
    fx.at_time(t_y);
    assert_eq!(
        fx.starts().len(),
        1,
        "USART-126-kc-time-base: Start while kernel_clock is off"
    );
    fx.kernel_clock(mhz8);
    fx.at_time(plus_ps(t_y, 2 * C8_PS));
    let (t_s2, _) = fx.start(2);
    assert_eq!(
        t_s2,
        plus_ps(t_y, C8_PS),
        "USART-126-kc-time-base: Start after kernel_clock on (t = {t_s2:?})"
    );
}
