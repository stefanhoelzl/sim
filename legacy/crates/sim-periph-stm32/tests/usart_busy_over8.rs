//! USART-076-busy-flag with OVER8=1 (correction 2026-10-21, crates/sim-periph-stm32/spec/usart/tests.md `usart_076_busy_over8`): the start bit is
//! validated at the end of sample 10 of the 16-sample start-bit detection, `t_r` + 10/16·Tbit, in both oversampling
//! modes (RM0456 r7 §66.5.7 p.2767, Fig.813 p.2768). A test binary of its own because the files of tests/usart/ are
//! frozen; it reuses their fixture.

#[path = "usart/fixture.rs"]
#[expect(
    dead_code,
    reason = "shared fixture of the usart test binary; this binary uses a part of it"
)]
mod fixture;
#[path = "usart/regs.rs"]
#[expect(
    dead_code,
    reason = "shared register constants of the usart test binary; this binary uses a part of them"
)]
mod regs;

use fixture::{Fx, READY, bt, chr, fmt};
use regs::{B_BUSY, CR1, OVER8, RE, UE};
use sim_iface::Format;

/// OVER8=1, BRR = `brr`, receiver on; a character with bit time `tbit` kc starts at ready. Returns the fixture
/// and `t_r`.
fn over8_rx(brr: u32, tbit: u32) -> (Fx, u64) {
    let mut fx = Fx::new("USART-076-busy-flag (OVER8=1)");
    fx.cfg(brr, 0, 0);
    fx.w(CR1, OVER8 | RE | UE);
    let t_r = READY;
    let format = Format {
        bit_time: bt(tbit),
        ..fmt()
    };
    fx.rx(t_r, chr(0x5A, None, true, format));
    (fx, t_r)
}

#[test]
fn usart_076_busy_over8() {
    let (mut fx, t_r) = over8_rx(0x00A0, 80);
    for (kc, want) in [(49, false), (50, true), (779, true), (780, false)] {
        fx.flag_at("BUSY", B_BUSY, t_r + kc, want);
    }
    let (mut fx, t_r) = over8_rx(0x0064, 52);
    fx.flag_at("BUSY", B_BUSY, t_r + 32, false);
    fx.flag_at("BUSY", B_BUSY, t_r + 33, true);
}
