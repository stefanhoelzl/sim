//! The facts of a plan's words: of no described encoding none, a word's index shift, the monitor of each exclusive.

use super::*;
use crate::plan::typed::at;

/// The plan of `instruction`'s `encoding`.
fn plan(instruction: &str, encoding: &str) -> Plan {
    Plan::new(at(instruction, encoding))
}

/// A word the decoder doesn't decode has no facts and isn't UNDEFINED (UDIV's Rd SP is UNPREDICTABLE [DDI0553 rB.z
/// §C2.4.260 p.972]); the first encoding of the tables has the first place; a word that reads and accesses nothing
/// gives no column of facts.
#[test]
fn a_word_the_decoder_doesnt_decode_has_no_facts() {
    let p = plan("UDIV", "T1");
    let f = p.fields_of(0xFBB0_FDF0);
    assert!(p.facts(f).is_none() && !p.undefined(f));
    assert_eq!(Plan::new((0, 0)).place(), 0);
    assert_eq!(plan("NOP", "T1").summary, Summary::default());
}

/// A word's index shift is its `imm2`, 0 of an immediate offset or of no facts.
#[test]
fn a_shift_is_an_indexs() {
    let shift_of = |instruction, encoding, word| {
        let p = plan(instruction, encoding);
        shift(p.facts(p.fields_of(word)).as_ref())
    };
    // LDR R1, [R2, R2, LSL #2]; LDR R1, [R2, #0x20].
    assert_eq!(shift_of("LDR (register)", "T2", 0xF852_1022), 2);
    assert_eq!(shift_of("LDR (immediate)", "T3", 0xF8D2_1020), 0);
    assert_eq!(shift(None), 0);
}

/// A store-exclusive's monitor is of its size, a load-exclusive's and CLREX's anywhere, another's none.
#[test]
fn the_monitor_is_each_exclusives() {
    let monitor_of = |instruction| plan(instruction, "T1").summary.monitor;
    assert_eq!(monitor_of("STREXB"), Monitor::Store { size: 1 });
    assert_eq!(monitor_of("STREXH"), Monitor::Store { size: 2 });
    assert_eq!(monitor_of("STREX"), Monitor::Store { size: 4 });
    assert_eq!(monitor_of("LDREX"), Monitor::Anywhere);
    assert_eq!(monitor_of("CLREX"), Monitor::Anywhere);
    assert_eq!(monitor_of("LDA"), Monitor::Open);
}

/// A check of the monitor is a store-exclusive's only with a store of one value: none without an access, of a load,
/// or of several words, nor of a size no byte count holds.
#[test]
fn a_check_without_a_store_of_one_value_has_no_monitor() {
    use sim::memory::Align;
    use sim_isa_armv8m::facts::{Access, Base, Facts, Monitor as Does, Offset, Size, Transfer};
    let check = |transfer: Option<Transfer>| {
        let access = transfer.map(|transfer| Access {
            transfer,
            exclusive: true,
            align: Align::Natural,
            base: Base::Register(1),
            offset: Offset::Immediate(0),
            writeback: false,
            post: false,
        });
        let facts = Facts {
            monitor: Some(Does::Check),
            access,
            ..Facts::default()
        };
        monitor(&facts)
    };
    assert_eq!(
        check(Some(Transfer::Store(Size::Bytes(2)))),
        Some(Monitor::Store { size: 2 })
    );
    assert_eq!(check(None), None);
    assert_eq!(check(Some(Transfer::Load(Size::Bytes(4)))), None);
    assert_eq!(check(Some(Transfer::Store(Size::Words(2)))), None);
    assert_eq!(check(Some(Transfer::Store(Size::Bytes(256)))), None);
}
