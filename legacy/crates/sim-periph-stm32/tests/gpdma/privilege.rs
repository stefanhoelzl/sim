//! GPDMA-118-privileged-field-reads, GPDMA-119-privileged-field-writes, GPDMA-124-privcfgr-unprivileged-write: the
//! register privilege protection (crates/sim-periph-stm32/spec/gpdma/tests.md "Register privilege protection").
//! RM0456 r7 §17.4.15 p.728, §17.8.2 p.735, §17.8.4 p.736, §3.6.3 p.172.

use crate::fixture::*;

/// The configuration values V of every channel (each inside its writable mask, GPDMA-005-reserved-writable-masks).
const V: [(u32, u32); 7] = [
    (LBAR, 0x2000_0000),
    (TR1, 0x000A_000A),
    (TR2, 0x200),
    (BR1, 16),
    (SAR, S),
    (DAR, D),
    (LLR, 0x0000_0100),
];

/// The 2D values of channels 12 and 13.
const V2D: [(u32, u32); 2] = [(TR3, 0x0001_0001), (BR2, 0x1234_5678)];

/// The values V of channel `x` (with the 2D ones on channels 12..15).
fn values(x: u32) -> Vec<(u32, u32)> {
    let two_d = if x >= 12 { V2D.as_slice() } else { &[] };
    V.iter().chain(two_d).copied().collect()
}

/// Channels 0 and 12 privileged, 1 and 13 not.
const PRIV_0_12: u32 = 1 | 1 << 12;

#[test]
fn gpdma_118_privileged_reads() {
    const ID: &str = "GPDMA-118-privileged-field-reads";
    let mut fx = Fx::new(ID);
    fx.w(PRIVCFGR, PRIV_0_12);
    for (privileged, plain) in [(0, 1), (12, 13)] {
        for x in [privileged, plain] {
            for (off, v) in values(x) {
                fx.w(ch(x, off), v);
            }
            fx.w(ch(x, CR), 0x100);
        }
        for (off, v) in values(privileged)
            .into_iter()
            .chain([(CR, 0x100), (SR, IDLEF)])
        {
            let what = |who: &str, x: u32| format!("{who} read of channel {x} at {off:#x}");
            let got = fx.r(ch(privileged, off));
            fx.value_is(&what("privileged", privileged), got, v);
            let got = fx.ru(ch(privileged, off));
            fx.value_is(&what("unprivileged", privileged), got, 0);
            let got = fx.ru(ch(plain, off));
            fx.value_is(&what("unprivileged", plain), got, v);
        }
    }
    let got = fx.ru(PRIVCFGR);
    fx.value_is("unprivileged read of PRIVCFGR", got, PRIV_0_12);

    // MISR: MIS0 of the privileged channel 0 reads 0 for unprivileged software.
    let mut fx = Fx::new(ID);
    fx.at(1);
    fx.w(PRIVCFGR, 1);
    fx.m2m_cfg(0, 1);
    fx.m2m_cfg_at(9, 1, S, D);
    fx.at(10);
    fx.w(ch(0, CR), 0x101);
    fx.w(ch(9, CR), 0x101);
    fx.at(20);
    fx.is(MISR, 0x201);
    let got = fx.ru(MISR);
    fx.value_is("unprivileged read of MISR", got, 0x200);
    let got = fx.ru(ch(0, SR));
    fx.value_is("unprivileged read of C0SR after the block", got, 0);
    fx.is(ch(0, SR), 0x301);
    let got = fx.ru(ch(9, SR));
    fx.value_is("unprivileged read of C9SR after the block", got, 0x301);
}

#[test]
fn gpdma_119_privileged_writes() {
    const ID: &str = "GPDMA-119-privileged-field-writes";
    let mut fx = Fx::new(ID);
    fx.at(1);
    fx.w(PRIVCFGR, PRIV_0_12);
    for (privileged, plain) in [(0, 1), (12, 13)] {
        for x in [privileged, plain] {
            for (off, v) in values(x) {
                fx.wu(ch(x, off), v);
            }
            fx.wu(ch(x, CR), 0x100);
        }
        for (off, v) in values(privileged).into_iter().chain([(CR, 0x100)]) {
            let got = fx.r(ch(privileged, off));
            let what = format!("channel {privileged} at {off:#x} after an unprivileged write");
            fx.value_is(&what, got, 0);
            let got = fx.r(ch(plain, off));
            let what = format!("channel {plain} at {off:#x} after an unprivileged write");
            fx.value_is(&what, got, v);
        }
    }

    // An unprivileged enable of the privileged channel 0 enables nothing.
    fx.m2m_cfg(0, 4);
    fx.at(10);
    fx.wu(ch(0, CR), 0x101);
    fx.at(20);
    fx.no_acc("an unprivileged enable of channel 0");
    fx.is(ch(0, CR), 0);
    fx.is(ch(0, SR), IDLEF);

    // A privileged enable runs the block; unprivileged writes during it change nothing.
    fx.at(30);
    fx.w(ch(0, CR), 0x101);
    fx.at(32);
    fx.wu(ch(0, TR1), 0x0002_0002);
    fx.wu(ch(0, CR), 0x105);
    fx.at(38);
    fx.acc_is("the privileged enable", &m2m_acc(31, 4, S, D));
    fx.is(ch(0, TR1), 0x000A_000A);
    fx.is(ch(0, SR), 0x301);

    // An unprivileged flag clear clears nothing.
    fx.at(40);
    fx.wu(ch(0, FCR), 0x7F00);
    fx.is(ch(0, SR), 0x301);
    fx.w(ch(0, FCR), 0x7F00);
    fx.is(ch(0, SR), IDLEF);
    assert_eq!(fx.nwarn(), 0, "{ID}: warnings in the whole test");
}

#[test]
fn gpdma_124_privcfgr_unprivileged_write() {
    const ID: &str = "GPDMA-124-privcfgr-unprivileged-write";
    let mut fx = Fx::new(ID);
    fx.w(PRIVCFGR, 1);
    for value in [0, 3, 0xFFFF] {
        fx.wu(PRIVCFGR, value);
        let got = fx.r(PRIVCFGR);
        fx.value_is(
            &format!("PRIVCFGR after an unprivileged write of {value:#x}"),
            got,
            1,
        );
    }

    // While channel 0 is enabled: no change and no warning of GPDMA-014-privcfgr-storage.
    fx.m2m(0, 4, 10);
    fx.at(12);
    fx.wu(PRIVCFGR, 0);
    fx.is(PRIVCFGR, 1);
    assert_eq!(fx.nwarn(), 0, "{ID}: warnings of the unprivileged writes");

    // Privileged software still writes it.
    fx.at(20);
    fx.w(PRIVCFGR, 2);
    fx.is(PRIVCFGR, 2);
}
