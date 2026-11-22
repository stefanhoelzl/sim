//! GPDMA-090-sticky-flags..GPDMA-092-no-ulef-tof: flags and interrupt lines (crates/sim-periph-stm32/spec/gpdma/tests.md "Flags and interrupts").

use crate::fixture::*;

#[test]
fn gpdma_090_sticky() {
    let mut fx = Fx::new("GPDMA-090-sticky-flags");
    fx.m2m(0, 1, 10);
    fx.at(12);
    let sr = fx.r(ch(0, SR));
    fx.bits_are("TCF of the first block", sr, TCF, TCF);
    // A second block without clearing: TCF stays, no new edge.
    for (t, off, v) in [(20, BR1, 4), (21, SAR, S), (22, DAR, D), (23, CR, 0x101)] {
        fx.at(t);
        fx.w(ch(0, off), v);
    }
    fx.at(25);
    let sr = fx.r(ch(0, SR));
    fx.bits_are("TCF stays set", sr, TCF, TCF);
    fx.irq_is(0, &[(12, true)]);
    fx.at(30);
    fx.w(ch(0, FCR), 0x300);
    fx.irq_is(0, &[(12, true), (30, false)]);
    // A third block sets the flag again.
    for (t, off, v) in [(31, BR1, 4), (32, SAR, S), (33, DAR, D), (34, CR, 0x101)] {
        fx.at(t);
        fx.w(ch(0, off), v);
    }
    fx.at(36);
    let sr = fx.r(ch(0, SR));
    fx.bits_are("TCF of the third block", sr, TCF, TCF);
    fx.irq_is(0, &[(12, true), (30, false), (36, true)]);
    let mut want = m2m_acc(11, 1, S, D);
    want.extend(m2m_acc(24, 1, S, D));
    want.extend(m2m_acc(35, 1, S, D));
    fx.acc_is("three one-word blocks", &want);
}

/// The status flag `flag` of channel 0 is set now (`want`).
#[track_caller]
fn flag(fx: &mut Fx, what: &str, flag: u32, want: bool) {
    let sr = fx.r(ch(0, SR));
    fx.bits_are(what, sr, flag, if want { flag } else { 0 });
}

/// TCF / TCIE, with the independence of channel 1.
fn pair_tcf() {
    let mut fx = Fx::new("GPDMA-091-interrupt-line-level");
    fx.at(1);
    fx.m2m_cfg(0, 1);
    fx.m2m_cfg(1, 1);
    fx.at(10);
    fx.w(ch(0, CR), 0x001);
    fx.at(12);
    flag(&mut fx, "TCF", TCF, true);
    fx.irq_quiet(0);
    fx.at(20);
    fx.w(ch(0, CR), 0x100);
    fx.irq_is(0, &[(20, true)]);
    fx.at(22);
    fx.w(ch(0, FCR), 0x100);
    fx.irq_is(0, &[(20, true), (22, false)]);
    fx.at(30);
    fx.w(ch(1, CR), 0x101);
    fx.at(33);
    fx.irq_is(1, &[(32, true)]);
    fx.irq_is(0, &[(20, true), (22, false)]);
}

/// HTF / HTIE: TCF stays set, TCIE is 0.
fn pair_htf() {
    let mut fx = Fx::new("GPDMA-091-interrupt-line-level");
    fx.at(1);
    fx.m2m_cfg(0, 1);
    fx.at(10);
    fx.w(ch(0, CR), 0x001);
    fx.at(12);
    flag(&mut fx, "HTF", HTF, true);
    fx.irq_quiet(0);
    fx.at(20);
    fx.w(ch(0, CR), 0x200);
    fx.irq_is(0, &[(20, true)]);
    fx.at(22);
    fx.w(ch(0, FCR), 0x200);
    fx.irq_is(0, &[(20, true), (22, false)]);
    flag(&mut fx, "TCF still set", TCF, true);
}

/// DTEF / DTEIE.
fn pair_dtef() {
    let mut fx = Fx::new("GPDMA-091-interrupt-line-level");
    fx.unmap(S, S + 4);
    fx.at(1);
    fx.m2m_cfg(0, 1);
    fx.at(10);
    fx.w(ch(0, CR), 0x001);
    fx.at(11);
    flag(&mut fx, "DTEF", DTEF, true);
    fx.irq_quiet(0);
    fx.at(20);
    fx.w(ch(0, CR), 0x400);
    fx.irq_is(0, &[(20, true)]);
    fx.at(22);
    fx.w(ch(0, FCR), 0x400);
    fx.irq_is(0, &[(20, true), (22, false)]);
}

/// USEF / USEIE.
fn pair_usef() {
    let mut fx = Fx::new("GPDMA-091-interrupt-line-level");
    fx.at(1);
    fx.w(ch(0, TR1), 0x3);
    fx.w(ch(0, BR1), 4);
    fx.at(10);
    fx.w(ch(0, CR), 0x001);
    flag(&mut fx, "USEF", USEF, true);
    fx.irq_quiet(0);
    fx.at(20);
    fx.w(ch(0, CR), 0x1000);
    fx.irq_is(0, &[(20, true)]);
    fx.at(22);
    fx.w(ch(0, FCR), 0x1000);
    fx.irq_is(0, &[(20, true), (22, false)]);
}

/// SUSPF / SUSPIE.
fn pair_suspf() {
    let mut fx = Fx::new("GPDMA-091-interrupt-line-level");
    fx.m2m(0, 4, 10);
    fx.at(13);
    fx.w(ch(0, CR), 0x005);
    fx.at(14);
    flag(&mut fx, "SUSPF", SUSPF, true);
    fx.irq_quiet(0);
    fx.at(20);
    fx.w(ch(0, CR), 0x2005);
    fx.irq_is(0, &[(20, true)]);
    fx.at(22);
    fx.w(ch(0, FCR), 0x2000);
    fx.irq_is(0, &[(20, true), (22, false)]);
}

#[test]
fn gpdma_091_irq_line() {
    pair_tcf();
    pair_htf();
    pair_dtef();
    pair_usef();
    pair_suspf();
}

#[test]
fn gpdma_092_no_ulef_tof() {
    // A linked-list register is ignored (stub): the block completes without ULEF or TOF.
    let mut fx = Fx::new("GPDMA-092-no-ulef-tof");
    fx.at(1);
    fx.m2m_cfg(0, 1);
    fx.w(ch(0, LLR), 0x0000_0100);
    fx.at(10);
    fx.w(ch(0, CR), 0x101);
    fx.at(12);
    fx.is(ch(0, SR), 0x301);
    fx.irq_is(0, &[(12, true)]);

    // A trigger polarity is ignored (stub).
    let mut fx = Fx::new("GPDMA-092-no-ulef-tof");
    fx.run(0, (0x000A_000A, 0x0100_0200, 4, S, D), 10, 0x101);
    fx.at(12);
    fx.is(ch(0, SR), 0x301);
    fx.irq_is(0, &[(12, true)]);
}
