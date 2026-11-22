//! GPDMA-100-suspend-active..GPDMA-103-abort-active: suspend, resume, reset (crates/sim-periph-stm32/spec/gpdma/tests.md "Suspend, resume, reset").

use crate::fixture::*;

/// `m2m(0, 4, 10)` suspended by `CR = 0x2105` at `@13` (after the second read), time left at `@14`.
fn suspended(id: &'static str) -> Fx {
    let mut fx = Fx::new(id);
    fx.m2m(0, 4, 10);
    fx.at(13);
    fx.w(ch(0, CR), 0x2105);
    fx
}

#[test]
fn gpdma_100_suspend() {
    let mut fx = suspended("GPDMA-100-suspend-active");
    fx.is(ch(0, CR), 0x2105);
    fx.is(ch(0, SR), 0x0001_0000);
    fx.at(14);
    fx.is(ch(0, SR), 0x0001_2001);
    fx.irq_is(0, &[(14, true)]);
    fx.at(40);
    fx.acc_is(
        "no access from @14",
        &[rd(11, S), wr(12, D, 0xA000_0000), rd(13, S + 4)],
    );
    fx.is(ch(0, BR1), 8);
    fx.is(ch(0, SAR), S + 8);
    fx.is(ch(0, DAR), D + 4);
    let cr = fx.r(ch(0, CR));
    fx.bits_are("EN stays 1", cr, EN, EN);
}

#[test]
fn gpdma_101_resume() {
    let mut fx = suspended("GPDMA-101-resume-suspended");
    fx.at(40);
    fx.w(ch(0, CR), 0x101);
    let sr = fx.r(ch(0, SR));
    fx.bits_are("IDLEF at the resume", sr, IDLEF, 0);
    fx.at(45);
    let mut want = vec![rd(11, S), wr(12, D, 0xA000_0000), rd(13, S + 4)];
    want.extend([
        wr(41, D + 4, 0xA000_0001),
        rd(42, S + 8),
        wr(43, D + 8, 0xA000_0002),
        rd(44, S + 12),
        wr(45, D + 12, 0xA000_0003),
    ]);
    fx.acc_is("the buffered item first, then the rest", &want);
    let sr = fx.r(ch(0, SR));
    fx.bits_are("TCF and SUSPF at @45", sr, TCF | SUSPF, TCF | SUSPF);
    fx.w(ch(0, FCR), 0x2000);
    let sr = fx.r(ch(0, SR));
    fx.bits_are("SUSPF cleared", sr, SUSPF, 0);
    fx.irq_is(0, &[(14, true), (40, false), (45, true)]);
}

#[test]
fn gpdma_102_reset() {
    // RESET of a suspended channel.
    let mut fx = suspended("GPDMA-102-abort-reset");
    fx.at(20);
    fx.w(ch(0, CR), 0x2107);
    fx.is(ch(0, CR), 0x2100);
    fx.is(ch(0, SR), 0x2001);
    fx.is(ch(0, BR1), 8);
    fx.is(ch(0, SAR), S + 8);
    fx.is(ch(0, DAR), D + 4);
    fx.is(ch(0, TR1), 0x000A_000A);
    fx.is(ch(0, TR2), 0x200);
    fx.at(100);
    fx.acc_is(
        "no access after the reset",
        &[rd(11, S), wr(12, D, 0xA000_0000), rd(13, S + 4)],
    );

    // HAL_DMA_Init on an idle channel: SUSP | RESET.
    let mut fx = Fx::new("GPDMA-102-abort-reset");
    fx.at(1);
    fx.w(ch(0, CR), 0x6);
    fx.is(ch(0, CR), 0);
    fx.is(ch(0, SR), 1);

    // HAL_DMA_Abort: suspend, poll SUSPF, reset, clear all flags.
    let mut fx = Fx::new("GPDMA-102-abort-reset");
    fx.m2m(0, 4, 10);
    fx.at(13);
    fx.w(ch(0, CR), 0x105);
    fx.at(14);
    let sr = fx.r(ch(0, SR));
    fx.bits_are("SUSPF of the abort", sr, SUSPF, SUSPF);
    fx.at(20);
    fx.w(ch(0, CR), 0x107);
    fx.at(21);
    fx.w(ch(0, FCR), 0x7F00);
    fx.is(ch(0, SR), 0x1);
    fx.irq_level(0, false);
    fx.irq_quiet(0);
}

#[test]
fn gpdma_103_reset_active() {
    // RESET with EN on an active channel takes effect at the end of the block.
    let mut fx = Fx::new("GPDMA-103-abort-active");
    fx.m2m(0, 4, 10);
    fx.at(12);
    fx.w(ch(0, CR), 0x103);
    fx.at(18);
    fx.acc_is("the block runs to its end", &m2m_acc(11, 4, S, D));
    fx.is(ch(0, CR), 0x100);
    fx.irq_is(0, &[(18, true)]);
    let sr = fx.r(ch(0, SR));
    fx.bits_are("TCF at @18", sr, TCF, TCF);

    // SUSP | RESET: the suspension completes, then the reset.
    let mut fx = Fx::new("GPDMA-103-abort-active");
    fx.m2m(0, 4, 10);
    fx.at(12);
    fx.w(ch(0, CR), 0x107);
    fx.is(ch(0, CR), 0x105);
    fx.at(13);
    fx.is(ch(0, CR), 0x100);
    fx.is(ch(0, SR), 0x2001);
    fx.at(40);
    fx.acc_is("no access after @12", &[rd(11, S), wr(12, D, 0xA000_0000)]);
}
