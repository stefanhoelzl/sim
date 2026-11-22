//! USART-077-receiver-timeout, RTOEN gates the flag only (correction 2026-10-21, crates/sim-periph-stm32/spec/usart/tests.md `usart_077_rtoen_cleared`,
//! `usart_077_rtoen_set_late`): the timeout counter runs independently of RTOEN (by analogy with RE, RM0456 r7
//! §66.8.10 bit 11 note p.2831; §66.8.3 bit 23 p.2814). A test binary of its own because the files of tests/usart/
//! are frozen; it reuses their fixture.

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

use fixture::{Fx, READY, ch};
use regs::{B_RTOF, CR2, ISR, RE, RTOEN, RTOR};

/// RTO = 20, CR2 = `cr2`, receiver on; one character from ready. Returns the fixture and `t_e` (end of its stop bit).
fn received(id: &'static str, cr2: u32) -> (Fx, u64) {
    let mut fx = Fx::new(id);
    fx.w(RTOR, 20);
    let t0 = fx.setup_with(cr2, 0, RE);
    let t_r = t0 + READY;
    fx.rx(t_r, ch(0x11));
    (fx, t_r + 1600)
}

/// `w(CR2, RTOEN)` now: RTOF = 0 in the write instant and 1 one kc later.
fn enable_sets_rtof_next_kc(fx: &mut Fx) {
    let t_w = fx.now();
    let isr = fx.w_then(CR2, RTOEN, ISR);
    fx.bit_is("RTOF in the RTOEN write instant", isr, B_RTOF, false);
    fx.flag_at("RTOF after RTOEN=1", B_RTOF, t_w + 1, true);
}

#[test]
fn usart_077_rtoen_cleared() {
    let (mut fx, t_e) = received("USART-077-receiver-timeout (RTOEN cleared)", RTOEN);
    fx.at(t_e + 10 * 160);
    fx.w(CR2, 0);
    fx.flag_at("RTOF (RTOEN=0)", B_RTOF, t_e + 20 * 160 + 1, false);
    fx.flag_at("RTOF (RTOEN=0)", B_RTOF, t_e + 50 * 160, false);
    enable_sets_rtof_next_kc(&mut fx);
}

#[test]
fn usart_077_rtoen_set_late() {
    let (mut fx, t_e) = received(
        "USART-077-receiver-timeout (RTOEN set after the timeout)",
        0,
    );
    fx.at(t_e + 25 * 160);
    enable_sets_rtof_next_kc(&mut fx);
    let (mut fx, t_e) = received(
        "USART-077-receiver-timeout (RTOEN set before the timeout)",
        0,
    );
    fx.at(t_e + 10 * 160);
    fx.w(CR2, RTOEN);
    fx.flag_at("RTOF", B_RTOF, t_e + 20 * 160, false);
    fx.flag_at("RTOF", B_RTOF, t_e + 20 * 160 + 1, true);
}
