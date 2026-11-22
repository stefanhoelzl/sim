//! GPDMA-040-enable-start..GPDMA-044-invalid-config-rules: enable and user setting errors (crates/sim-periph-stm32/spec/gpdma/tests.md "Enable and user setting errors").

use crate::fixture::*;

/// The accesses of `m2m(0, 4, 10)`: `gpdma_052`.
fn four_words() -> Vec<A> {
    m2m_acc(11, 4, S, D)
}

#[test]
fn gpdma_040_enable_instant() {
    let mut fx = Fx::new("GPDMA-040-enable-start");
    fx.at(1);
    fx.m2m_cfg(0, 4);
    fx.at(10);
    let got = fx.w_then(ch(0, CR), 0x101, &[ch(0, CR), ch(0, SR)]);
    fx.value_is("CR in the write instant", got[0], 0x101);
    fx.bits_are("SR.IDLEF in the write instant", got[1], IDLEF, 0);
    fx.no_acc("no access at @10");
}

#[test]
fn gpdma_041_en0_ignored() {
    let mut fx = Fx::new("GPDMA-041-enable-clear-conditions");
    fx.m2m(0, 4, 10);
    fx.at(13);
    fx.w(ch(0, CR), 0x100);
    fx.is(ch(0, CR), 0x101);
    fx.at(18);
    fx.acc_is("an EN = 0 write changes nothing", &four_words());
    fx.is(ch(0, SR), 0x301);
    fx.irq_is(0, &[(18, true)]);
}

#[test]
fn gpdma_042_reenable() {
    let mut fx = Fx::new("GPDMA-042-enable-while-enabled");
    fx.m2m(0, 4, 10);
    fx.at(13);
    fx.w(ch(0, CR), 0x101);
    fx.at(18);
    fx.acc_is("EN = 1 on an enabled channel: no restart", &four_words());
    fx.irq_is(0, &[(18, true)]);
}

#[test]
fn gpdma_043_usef() {
    let mut fx = Fx::new("GPDMA-043-invalid-config-usef");
    fx.at(1);
    fx.w(ch(0, TR1), 0x3);
    fx.w(ch(0, BR1), 4);
    fx.at(10);
    fx.w(ch(0, CR), 0x1001);
    fx.is(ch(0, SR), 0x1001);
    fx.is(ch(0, CR), 0x1000);
    fx.irq_is(0, &[(10, true)]);
    fx.at(100);
    fx.no_acc("a user setting error makes no access");
}

#[test]
fn gpdma_044_usef_causes() {
    // From the valid word configuration of the bench, each change alone is a user setting error.
    type Change = (&'static str, u32, u32);
    let changes: [Change; 7] = [
        ("SDW_LOG2 = 11", ch(0, TR1), 0x000A_000B),
        ("DDW_LOG2 = 11", ch(0, TR1), 0x0003_000A),
        ("BNDT = 0", ch(0, BR1), 0),
        ("BNDT not a multiple of 4", ch(0, BR1), 6),
        ("SAR not a multiple of 4", ch(0, SAR), S + 2),
        ("DAR not a multiple of 4", ch(0, DAR), D + 2),
        ("BNDT = 0 with UB1", ch(0, BR1), 0),
    ];
    for (what, off, value) in changes {
        let mut fx = Fx::new("GPDMA-044-invalid-config-rules");
        fx.at(1);
        fx.m2m_cfg(0, 4);
        fx.w(off, value);
        if what.contains("UB1") {
            fx.w(ch(0, LLR), 0x2000_0000);
        }
        fx.at(10);
        fx.w(ch(0, CR), 0x1001);
        fx.is(ch(0, SR), 0x1001);
        fx.is(ch(0, CR), 0x1000);
        fx.at(100);
        fx.no_acc(what);
    }
    // Positive: the unchanged configuration runs.
    let mut fx = Fx::new("GPDMA-044-invalid-config-rules");
    fx.at(1);
    fx.m2m_cfg(0, 4);
    fx.at(10);
    fx.w(ch(0, CR), 0x1001);
    fx.at(11);
    let sr = fx.r(ch(0, SR));
    fx.bits_are("IDLEF and USEF of a valid enable", sr, IDLEF | USEF, 0);
    fx.acc_is(
        "the valid configuration reads at the next slot",
        &[rd(11, S)],
    );
}
