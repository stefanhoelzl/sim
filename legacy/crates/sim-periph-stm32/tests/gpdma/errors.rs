//! GPDMA-095-source-bus-error, GPDMA-096-destination-bus-error: data transfer errors (crates/sim-periph-stm32/spec/gpdma/tests.md "Errors"). A refused access is not one of the
//! recorded bus accesses (`MemBus` records only the accesses it served), so "no further access" is the end of the
//! list and the refusal itself shows in DTEF at its instant.

use crate::fixture::*;

#[test]
fn gpdma_095_read_error() {
    let mut fx = Fx::new("GPDMA-095-source-bus-error");
    fx.unmap(S + 8, S + 12);
    fx.at(1);
    fx.m2m_cfg(0, 4);
    fx.at(10);
    fx.w(ch(0, CR), 0x401);
    fx.at(14);
    let sr = fx.r(ch(0, SR));
    fx.bits_are("no error yet at @14", sr, DTEF, 0);
    fx.at(15);
    let sr = fx.r(ch(0, SR));
    fx.value_is("SR at @15", sr, 0x0000_0601);
    let cr = fx.r(ch(0, CR));
    fx.bits_are("EN cleared", cr, EN, 0);
    fx.irq_is(0, &[(15, true)]);
    fx.is(ch(0, BR1), 8);
    fx.is(ch(0, SAR), S + 8);
    fx.at(100);
    fx.acc_is(
        "R, W, R, W and nothing after the refused read",
        &m2m_acc(11, 2, S, D),
    );
}

#[test]
fn gpdma_096_write_error() {
    let mut fx = Fx::new("GPDMA-096-destination-bus-error");
    fx.unmap(D + 4, D + 8);
    fx.at(1);
    fx.m2m_cfg(0, 4);
    fx.at(10);
    fx.w(ch(0, CR), 0x401);
    fx.at(13);
    let sr = fx.r(ch(0, SR));
    fx.bits_are("no error yet at @13", sr, DTEF, 0);
    fx.at(14);
    let sr = fx.r(ch(0, SR));
    fx.bits_are("DTEF and IDLEF at @14", sr, DTEF | IDLEF, DTEF | IDLEF);
    fx.bits_are("no TCF", sr, TCF, 0);
    let cr = fx.r(ch(0, CR));
    fx.bits_are("EN cleared", cr, EN, 0);
    fx.irq_is(0, &[(14, true)]);
    fx.is(ch(0, DAR), D + 4);
    fx.is(ch(0, BR1), 8);
    fx.is(ch(0, SAR), S + 8);
    fx.at(100);
    fx.acc_is(
        "R, W, R and nothing after the refused write",
        &[rd(11, S), wr(12, D, 0xA000_0000), rd(13, S + 4)],
    );

    // Hardware request: a refused write gives no acknowledge.
    let mut fx = Fx::new("GPDMA-096-destination-bus-error");
    fx.unmap(BSRR, BSRR + 4);
    fx.tdma(1, 3, 10);
    fx.ackdrop(60);
    fx.at(20);
    fx.req(60, true);
    fx.at(30);
    let sr = fx.r(ch(1, SR));
    fx.bits_are("DTEF of the refused BSRR write", sr, DTEF, DTEF);
    fx.no_ack();
}
