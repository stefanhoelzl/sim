//! USART-041-te-toggle-idle-frame with TE kept 0 and USART-119-tdr-write-te-off (coverage addition 2026-10-21, crates/sim-periph-stm32/spec/usart/tests.md
//! `usart_041_te_cleared_holds_queue`): TE cleared during a frame lets the current character complete, holds the
//! queued TDR value while TE=0 and sends it after the idle frame once TE is set again. A test binary of its own
//! because the files of tests/usart/ are frozen; it reuses their fixture.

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
use regs::{B_TXE, CR1, TDR, TE, UE};
use sim_iface::BusDrive;

#[test]
fn usart_041_te_cleared_holds_queue() {
    let mut fx = Fx::new("USART-041-te-toggle-idle-frame, USART-119-tdr-write-te-off");
    let t0 = fx.setup(TE);
    fx.at(t0 + READY);
    fx.w(TDR, 0x01);
    fx.adv(1);
    let t_s1 = fx.t_s(1);
    fx.at(t_s1 + 100);
    fx.w(TDR, 0x02);
    fx.at(t_s1 + 480);
    fx.w(CR1, UE);
    fx.flag_at("TXE (0x02 held)", B_TXE, t_s1 + 1600, false);
    let t1 = t_s1 + 4800;
    fx.flag_at("TXE (0x02 held)", B_TXE, t1, false);
    fx.tx_is(&[(t_s1, BusDrive::Start(ch(0x01)))]);
    fx.w(CR1, UE | TE);
    fx.flag_at("TXE (idle frame)", B_TXE, t1 + 1600, false);
    fx.flag_at("TXE (moved)", B_TXE, t1 + 1601, true);
    fx.start_is(2, t1 + 1601, ch(0x02));
}
