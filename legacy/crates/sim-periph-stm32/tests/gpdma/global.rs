//! GPDMA-013-seccfgr-tzen0..GPDMA-017-smisr-zero: the global registers (crates/sim-periph-stm32/spec/gpdma/tests.md "Global registers").

use crate::fixture::*;

#[test]
fn gpdma_013_seccfgr() {
    let mut fx = Fx::new("GPDMA-013-seccfgr-tzen0");
    fx.w(SECCFGR, 0xFFFF);
    fx.is(SECCFGR, 0);
    // Anchor: the neighboring register is plain storage.
    fx.w(PRIVCFGR, 1);
    fx.is(PRIVCFGR, 1);
}

#[test]
fn gpdma_014_privcfgr() {
    let mut fx = Fx::new("GPDMA-014-privcfgr-storage");
    fx.at(1);
    fx.tdma_cfg(0, 2);
    fx.at(7);
    fx.w(PRIVCFGR, 0xA5A5);
    fx.is(PRIVCFGR, 0xA5A5);
    fx.at(10);
    let before = fx.nwarn();
    fx.w(ch(0, CR), 0x101);
    fx.new_warnings(
        before,
        0,
        "the enable with PRIV0 = 1 (no stubbed feature, GPDMA-117-stub-feature-use)",
    );
    fx.at(20);
    let before = fx.nwarn();
    fx.w(PRIVCFGR, 0xA5A4);
    fx.is(PRIVCFGR, 0xA5A5);
    fx.new_warnings(
        before,
        1,
        "a write that would change PRIV0 of the enabled channel 0",
    );
    fx.at(21);
    let before = fx.nwarn();
    fx.w(PRIVCFGR, 0xA5A7);
    fx.is(PRIVCFGR, 0xA5A7);
    fx.new_warnings(
        before,
        0,
        "a write that changes PRIV1 of the disabled channel 1",
    );
    assert_eq!(
        fx.nwarn(),
        1,
        "GPDMA-014-privcfgr-storage: one warning in total"
    );
}

#[test]
fn gpdma_015_rcfglockr() {
    let mut fx = Fx::new("GPDMA-015-rcfglockr-tzen0");
    fx.w(RCFGLOCKR, 0xFFFF);
    fx.is(RCFGLOCKR, 0);
    // Anchor: the idle channel's status register.
    fx.is(ch(0, SR), 1);
}

#[test]
fn gpdma_016_misr() {
    let mut fx = Fx::new("GPDMA-016-misr-interrupt-lines");
    fx.at(1);
    fx.m2m_cfg(0, 1);
    fx.m2m_cfg_at(9, 1, S, D);
    fx.m2m_cfg_at(2, 1, S, D);
    fx.at(10);
    fx.w(ch(0, CR), 0x101);
    fx.at(12);
    fx.is(MISR, 1);
    fx.at(20);
    fx.w(ch(9, CR), 0x101);
    fx.at(22);
    fx.is(MISR, 0x201);
    fx.at(30);
    fx.w(ch(0, FCR), 0x100);
    fx.is(MISR, 0x200);
    // TCIE = 0 on channel 2: the transfer sets TCF, MISR bit 2 stays 0.
    fx.at(40);
    fx.w(ch(2, CR), 0x001);
    fx.at(42);
    fx.is(ch(2, SR), 0x301);
    fx.is(MISR, 0x200);
}

#[test]
fn gpdma_017_smisr() {
    let mut fx = Fx::new("GPDMA-017-smisr-zero");
    fx.at(1);
    fx.m2m_cfg(0, 1);
    fx.m2m_cfg_at(9, 1, S, D);
    fx.at(10);
    fx.w(ch(0, CR), 0x101);
    fx.at(12);
    fx.is(MISR, 1);
    fx.is(SMISR, 0);
    fx.at(20);
    fx.w(ch(9, CR), 0x101);
    fx.at(22);
    fx.is(MISR, 0x201);
    fx.is(SMISR, 0);
}
