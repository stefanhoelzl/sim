//! The register write methods: a write gives each field its written bits where the access covers it (the written
//! value of its request), keeps the fields only a disabled USART accepts while `UE` was 1 before the write, and
//! stores every other field; a `CR1` write that sets `UE` applies the configuration of that same write
//! (USART-012-ue-protected-fields, USART-013-ue-set-applies-fields).

use super::*;
use sim_periph::Size;
use sim_periph::access::Request;

const GTPR: u32 = 0x10;
const RTOR: u32 = 0x14;
const PRESC: u32 = 0x2C;
const AUTOCR: u32 = 0x30;
const M0: u32 = 1 << 12;
const M1: u32 = 1 << 28;
const OVER8: u32 = 1 << 15;
const STOP_2: u32 = 0b10 << 12;
const RTOEN: u32 = 1 << 23;
const ABRMOD: u32 = 0b01 << 21;
const ONEBIT: u32 = 1 << 11;
const SCARCNT: u32 = 0b111 << 17;
const DMAT: u32 = 1 << 7;
const IDLEDIS: u32 = 1 << 18;
const TECLREN: u32 = 1 << 31;

/// A USART with `UE` = 1 and nothing reported yet.
fn enabled() -> Rig {
    let mut h = running();
    h.w(CR1, UE);
    assert_eq!(h.warnings().len(), 0);
    h
}

/// A protected `CR1` field written while `UE` = 1 keeps its value, with a warning; the free fields of the same
/// write are stored.
#[test]
fn a_protected_cr1_field_written_while_enabled_keeps_its_value() {
    let mut h = enabled();
    h.w(CR1, UE | TE | M0 | PCE);
    assert_eq!(h.r(CR1), UE | TE);
    assert_eq!(h.count(UsartWarning::ProtectedWhileEnabled), 1);
    h.w(CR1, UE | TE);
    assert_eq!(
        h.count(UsartWarning::ProtectedWhileEnabled),
        1,
        "nothing kept"
    );
}

/// The write that clears `UE` still finds `UE` set: its protected fields keep their values (H6).
#[test]
fn the_write_that_clears_ue_still_protects_the_fields() {
    let mut h = enabled();
    h.w(CR1, M0);
    assert_eq!(h.r(CR1), 0);
    assert!(h.warned(UsartWarning::ProtectedWhileEnabled));
    h.w(CR1, M0);
    assert_eq!(h.r(CR1), M0, "UE = 0 now: stored");
}

/// `UE` 0 → 1 with `PCE` in the same write: the first character is sent with the parity of that write.
#[test]
fn ue_set_applies_the_configuration_of_the_same_write() {
    let mut h = running();
    h.w(CR1, PCE | TE | UE);
    assert_eq!(h.warnings().len(), 0, "no field was protected");
    h.w(TDR, 0x01);
    h.advance_to(t(3400));
    let frame = Symbol::Char {
        data: 0x01,
        parity_bit: Some(true),
        stop_ok: true,
        format: format(Parity::Even),
    };
    assert_eq!(h.sent(), [(t(1601), BusDrive::Start(frame))]);
}

/// The checks of `UE` 0 → 1 read the fields of the same write: M = 11 and OVER8 with BRR\[3\] set (P9, P10).
#[test]
fn ue_set_checks_the_fields_of_the_same_write() {
    let mut h = running();
    h.w(BRR, 0xA8);
    h.w(CR1, M1 | M0 | OVER8 | UE);
    assert!(h.warned(UsartWarning::WordLength11));
    assert!(h.warned(UsartWarning::Over8BrrAsGiven));
    assert!(!h.warned(UsartWarning::ProtectedWhileEnabled));
}

/// A byte write merges its lane into the old word: the other lanes keep their fields.
#[test]
fn a_byte_write_changes_only_its_lane() {
    let mut h = running();
    h.w(BRR, 0x1234);
    byte(&mut h, BRR + 1, 0x56);
    assert_eq!(h.r(BRR), 0x5634);
    byte(&mut h, CR1, TE | UE);
    byte(&mut h, CR1 + 1, PCE >> 8);
    assert_eq!(h.r(CR1), TE | UE, "PCE kept: UE = 1");
    byte(&mut h, CR1, 0);
    byte(&mut h, CR1 + 1, PCE >> 8);
    assert_eq!(h.r(CR1), PCE, "the low byte stays 0");
}

/// `CR2`: the protected fields keep their values while `UE` = 1; `RTOEN`, and `ABRMOD` while `ABREN` = 0, are
/// free.
#[test]
fn cr2_protects_its_fields_but_rtoen_and_abrmod() {
    let mut h = enabled();
    h.w(CR2, STOP_2 | RTOEN | ABRMOD);
    assert_eq!(h.r(CR2), RTOEN | ABRMOD);
    assert_eq!(h.count(UsartWarning::ProtectedWhileEnabled), 1);
    h.w(CR2, ABRMOD);
    assert_eq!(h.r(CR2), ABRMOD, "RTOEN cleared");
    assert_eq!(h.count(UsartWarning::ProtectedWhileEnabled), 1);
}

/// `CR2.ABRMOD` is protected while `ABREN` was 1 before the write; `ABREN` itself is free. A write that sets `ABREN`
/// and `ABRMOD` together while `ABREN` was 0 takes both: `ABRMOD` sees `ABREN` as it was before the write.
#[test]
fn cr2_protects_abrmod_while_abren_was_set() {
    const ABREN: u32 = 1 << 20;
    const ABRMOD_2: u32 = 0b10 << 21;
    let mut h = enabled();
    h.w(CR2, ABREN | ABRMOD);
    assert_eq!(h.r(CR2), ABREN | ABRMOD, "ABREN was 0: ABRMOD taken");
    assert_eq!(h.count(UsartWarning::ProtectedWhileEnabled), 0);
    h.w(CR2, ABREN | ABRMOD_2);
    assert_eq!(h.r(CR2), ABREN | ABRMOD, "ABREN was 1: ABRMOD kept");
    assert_eq!(h.count(UsartWarning::ProtectedWhileEnabled), 1);
}

/// `CR3`: the protected fields keep their values while `UE` = 1, `SCARCNT` may be written 0, `DMAT` is free.
#[test]
fn cr3_protects_its_fields_and_takes_scarcnt_0() {
    let mut h = running();
    h.w(CR3, SCARCNT);
    h.w(CR1, UE);
    h.w(CR3, SCARCNT | ONEBIT | DMAT);
    assert_eq!(h.r(CR3), SCARCNT | DMAT);
    assert_eq!(h.count(UsartWarning::ProtectedWhileEnabled), 1);
    h.w(CR3, 0);
    assert_eq!(h.r(CR3), 0, "SCARCNT written 0");
    assert_eq!(h.count(UsartWarning::ProtectedWhileEnabled), 1);
}

/// `BRR`, `GTPR` and `PRESC` are written only while `UE` = 0.
#[test]
fn brr_gtpr_and_presc_are_written_only_while_disabled() {
    let mut h = running();
    h.w(GTPR, 0x0305);
    h.w(PRESC, 2);
    h.w(CR1, UE);
    for (offset, value, kept) in [(BRR, 0x40, 0xA0), (GTPR, 0x0101, 0x0305), (PRESC, 3, 2)] {
        h.w(offset, value);
        assert_eq!(h.r(offset), kept, "{offset:#x}");
    }
    assert_eq!(h.count(UsartWarning::ProtectedWhileEnabled), 3);
    h.w(CR1, 0);
    for (offset, value) in [(BRR, 0x40), (GTPR, 0x0101), (PRESC, 3)] {
        h.w(offset, value);
        assert_eq!(h.r(offset), value, "{offset:#x}");
    }
}

/// The reserved bits of `BRR`, `GTPR` and `PRESC` written while `UE` = 1 change no field and are no refused write:
/// the value stays and nothing is reported (USART-004-register-offsets, USART-012-ue-protected-fields).
#[test]
fn reserved_bits_of_brr_gtpr_and_presc_written_while_enabled_change_nothing_and_warn_nothing() {
    let mut h = running();
    h.w(GTPR, 0x0305);
    h.w(PRESC, 2);
    h.w(CR1, UE);
    for (offset, reserved, kept) in [
        (BRR, 0xFFFF_0000, 0xA0),
        (GTPR, 0xFFFF_0000, 0x0305),
        (PRESC, 0xFFFF_FFF0, 2),
    ] {
        h.w(offset, kept | reserved);
        assert_eq!(h.r(offset), kept, "{offset:#x}");
    }
    assert_eq!(h.warnings().len(), 0);
}

/// `AUTOCR`: the protected fields keep their values while `UE` = 1; `TECLREN` is storage, and clearing it is
/// reported (P15).
#[test]
fn autocr_protects_its_fields_and_reports_a_teclren_clear() {
    let mut h = enabled();
    assert_eq!(h.r(AUTOCR) & TECLREN, TECLREN, "set from reset");
    h.w(AUTOCR, TECLREN | IDLEDIS);
    assert_eq!(h.r(AUTOCR), TECLREN);
    assert_eq!(h.count(UsartWarning::ProtectedWhileEnabled), 1);
    assert!(!h.warned(UsartWarning::TeclrenStorageOnly));
    h.w(AUTOCR, 0);
    assert_eq!(h.r(AUTOCR), 0);
    assert_eq!(h.count(UsartWarning::TeclrenStorageOnly), 1);
    h.w(AUTOCR, 0);
    assert_eq!(h.count(UsartWarning::TeclrenStorageOnly), 1, "only a clear");
}

/// `RTOR` takes `RTO` and `BLEN` at any time.
#[test]
fn rtor_takes_its_fields_while_enabled() {
    let mut h = enabled();
    h.w(RTOR, 0x0A00_0005);
    assert_eq!(h.r(RTOR), 0x0A00_0005);
    assert_eq!(h.warnings().len(), 0);
}

/// `TDR` keeps its 9 bits; a write while `UE` = 0 leaves TC set.
#[test]
fn tdr_keeps_its_9_bits_and_a_write_while_disabled_leaves_tc_set() {
    let mut h = running();
    h.w(TDR, 0x1FF);
    assert_eq!(h.r(TDR), 0x1FF);
    assert_eq!(h.r(ISR) & isr::TC, isr::TC);
}

/// Each `CR1` field takes its bits of a whole-word write: every field while `UE` = 0; while `UE` = 1 every field but
/// those of `UE` = 0 (PS, PCE, WAKE, M0, OVER8, DEDT, DEAT, M1, FIFOEN), with one report.
#[test]
fn a_whole_word_cr1_write_reaches_each_field_and_keeps_those_of_ue_0_while_enabled() {
    const KEPT: u32 = 0x0F << 9 | OVER8 | 0x3FF << 16 | M1 | 1 << 29;
    let mut h = running();
    h.w(CR1, !UE);
    assert_eq!(h.r(CR1), !UE, "every field but UE stored while UE = 0");
    let mut h = enabled();
    h.w(CR1, u32::MAX);
    assert_eq!(h.r(CR1), !KEPT, "the fields of UE = 0 kept");
    assert_eq!(h.count(UsartWarning::ProtectedWhileEnabled), 1);
}

/// A `CR1` write that changes only an interrupt enable leaves the transmitter alone: the character in flight and
/// the one waiting are sent as without the write.
#[test]
fn a_cr1_write_that_changes_no_enable_leaves_the_transmission_alone() {
    let send = |toggle: bool| {
        let mut h = running();
        h.w(CR1, TE | UE);
        h.w(TDR, 0x41);
        h.advance_to(t(2000));
        h.w(TDR, 0x42);
        if toggle {
            h.w(CR1, TE | UE | TXEIE);
            h.w(CR1, TE | UE);
        }
        h.advance_to(t(6000));
        h.sent()
    };
    let plain = send(false);
    assert_eq!(plain.len(), 2, "two characters");
    assert_eq!(send(true), plain);
}

/// A byte write of `value` at `offset`, on its lane.
fn byte(h: &mut Rig, offset: u32, value: u32) {
    let wrote = h
        .h
        .access(Request::write(offset, value).with_size(Size::Byte, Size::Byte.lanes_at(offset)));
    assert_eq!(wrote, Reply::ok(0), "{offset:#x}");
}

/// Each configuration register, and `TDR`, takes the written lanes over its stored word: a byte write while `UE`
/// = 0 sets the fields of its lane and keeps those of the other lanes.
#[test]
fn usart_configuration_writes() {
    const ADD_0A: u32 = 0x0A << 24;
    let mut h = running();
    // The byte's value is the bus value of its lane: bits 7:0 of the access.
    let cases = [
        (CR1, TE | PCE, CR1 + 3, M1 >> 24, TE | PCE | M1),
        (CR2, STOP_2, CR2 + 3, ADD_0A >> 24, STOP_2 | ADD_0A),
        (CR3, ONEBIT, CR3, DMAT, ONEBIT | DMAT),
        (BRR, 0x1234, BRR + 1, 0x56, 0x5634),
        (GTPR, 0x0305, GTPR, 0x07, 0x0307),
        (PRESC, 2, PRESC + 1, 0xFF, 2),
        (
            AUTOCR,
            TECLREN,
            AUTOCR + 2,
            IDLEDIS >> 16,
            TECLREN | IDLEDIS,
        ),
        (RTOR, 0x0A00_0005, RTOR, 0x07, 0x0A00_0007),
        (TDR, 0x41, TDR + 1, 0x01, 0x141),
    ];
    for (reg, stored, at, value, merged) in cases {
        h.w(reg, stored);
        byte(&mut h, at, value);
        assert_eq!(h.r(reg), merged, "{reg:#x}");
    }
    assert_eq!(
        h.count(UsartWarning::ProtectedWhileEnabled),
        0,
        "nothing protected while UE = 0"
    );
}

/// A byte write of `CR1`'s upper lane while `UE` = 1 sets the free fields of that lane, keeps its protected ones
/// (DEAT's upper bits, M1, FIFOEN) with one report, and leaves the fields of the other lanes, `UE` among them.
#[test]
fn a_cr1_upper_lane_write_while_enabled_changes_only_free_fields() {
    const RTOIE: u32 = 1 << 26;
    const EOBIE: u32 = 1 << 27;
    const TXFEIE: u32 = 1 << 30;
    const RXFFIE: u32 = 1 << 31;
    let mut h = enabled();
    byte(&mut h, CR1 + 3, 0xFF);
    assert_eq!(h.r(CR1), UE | RTOIE | EOBIE | TXFEIE | RXFFIE);
    assert_eq!(h.count(UsartWarning::ProtectedWhileEnabled), 1);
}
