//! GPDMA-117-stub-feature-use: a valid enable that uses a stubbed feature raises one warning and runs the plain
//! transfer, and one that uses only built features (`SAP`, `DAP`, `PRIVx`, `LAP` without a linked list) raises none
//! (crates/sim-periph-stm32/spec/gpdma/tests.md "Stubbed features").

use crate::fixture::*;

const ID: &str = "GPDMA-117-stub-feature-use";

/// A fresh channel 0 with `tr1`, `tr2`, `br1` bytes and `llr`; enabled at `@10` (the warning count of the enabling
/// write is returned).
fn stubbed(tr1: u32, tr2: u32, llr: u32, br1: u32) -> (Fx, usize) {
    let mut fx = Fx::new(ID);
    fx.at(1);
    fx.cfg(0, (tr1, tr2, br1, S, D));
    fx.w(ch(0, LLR), llr);
    fx.at(10);
    let before = fx.nwarn();
    fx.w(ch(0, CR), 0x101);
    let raised = fx.nwarn() - before;
    (fx, raised)
}

#[test]
fn gpdma_117_stub_warning() {
    // LLR != 0: the linked list is ignored.
    let (mut fx, raised) = stubbed(0x000A_000A, 0x200, 0x0000_0100, 16);
    assert_eq!(raised, 1, "{ID}: warnings of the enable with LLR != 0");
    fx.at(18);
    fx.acc_is("LLR != 0", &m2m_acc(11, 4, S, D));
    fx.irq_is(0, &[(18, true)]);
    assert_eq!(fx.nwarn(), 1, "{ID}: no further warning with LLR != 0");

    // SBL_1 = 3: single beats.
    let (mut fx, raised) = stubbed(0x000A_003A, 0x200, 0, 16);
    assert_eq!(raised, 1, "{ID}: warnings of the enable with SBL_1 = 3");
    fx.at(18);
    fx.acc_is("SBL_1 = 3", &m2m_acc(11, 4, S, D));
    fx.irq_is(0, &[(18, true)]);

    // TRIGPOL = 01: no wait for a trigger.
    let (mut fx, raised) = stubbed(0x000A_000A, 0x0100_0200, 0, 16);
    assert_eq!(raised, 1, "{ID}: warnings of the enable with TRIGPOL = 01");
    fx.at(18);
    fx.acc_is("TRIGPOL = 01", &m2m_acc(11, 4, S, D));
    fx.irq_is(0, &[(18, true)]);

    // PAM = 10 with bytes to words: zero-extended as PAM = 00.
    let (mut fx, raised) = stubbed(0x000A_1008, 0x200, 0, 4);
    assert_eq!(raised, 1, "{ID}: warnings of the enable with PAM = 10");
    fx.at(18);
    let items: Vec<Beat> = (0..4)
        .map(|k| (S + k, 1, D + 4 * k, 4, u32::from(src_byte(S + k))))
        .collect();
    fx.acc_is("PAM = 10, byte to word", &beats(11, &items));

    // The bench configurations raise nothing.
    let mut fx = Fx::new(ID);
    fx.m2m(0, 4, 10);
    fx.at(18);
    fx.irq_is(0, &[(18, true)]);
    assert_eq!(fx.nwarn(), 0, "{ID}: m2m bench configuration");
    let mut fx = Fx::new(ID);
    fx.tdma(1, 3, 10);
    fx.ackdrop(60);
    fx.at(20);
    fx.req(60, true);
    fx.at(30);
    fx.irq_quiet(1);
    assert_eq!(fx.acc().len(), 3, "{ID}: the tdma transfer ran");
    assert_eq!(fx.nwarn(), 0, "{ID}: tdma bench configuration");
}

/// `CxTR1.SAP`, `CxTR1.DAP` (RM0456 r7 §17.8.10 pp.743-744) and `CxCR.LAP` (§17.8.9 p.741).
const SAP: u32 = 1 << 14;
const DAP: u32 = 1 << 30;
const LAP: u32 = 1 << 17;

/// The four-word copy of channel 0 enabled at `@10` with `CxCR` = `cr` after `before` ran at `@1`: no warning, the
/// accesses of `gpdma_052` (on whichever port) and TCF at `@18`.
#[track_caller]
fn built(what: &str, tr1: u32, cr: u32, before: impl FnOnce(&mut Fx)) {
    let mut fx = Fx::new(ID);
    fx.at(1);
    before(&mut fx);
    fx.run(0, (tr1, 0x200, 16, S, D), 10, cr);
    fx.at(18);
    fx.acc_is(what, &m2m_acc(11, 4, S, D));
    fx.irq_is(0, &[(18, true)]);
    assert_eq!(fx.nwarn(), 0, "{ID}: warnings with {what}");
}

#[test]
fn gpdma_117_built_no_warning() {
    built("SAP = DAP = 1", 0x000A_000A | SAP | DAP, 0x101, |_| ());
    built("PRIV0 = 1", 0x000A_000A, 0x101, |fx| fx.w(PRIVCFGR, 1));
    built("LAP = 1 with LLR = 0", 0x000A_000A, 0x101 | LAP, |_| ());
}
