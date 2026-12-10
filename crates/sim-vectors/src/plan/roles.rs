//! Rules the inputs of today don't show (the mutation run of hw-oracle feature 4, section D): every register kind's
//! values, a probed field is no field of values of its own, a target of the pc holds no target level, a condition's
//! kept flags pass it, the facts known are the decoder's, and a base of SP beside a shifted index reaches the data
//! window's middle.

use super::case::MIDDLE;
use super::typed::{at, column, fields, values};
use super::{Column, Forbidden, Plan};
use crate::format::Insn;

/// Each register kind's values are every register of its width [DDI0553 rB.z §C1.4 p.467]: Dst (ADC (register) T2
/// Rd), `SrcDst` (BFI Rd), Base (LDR (immediate) T3 Rn), Index (LDR (register) T2 Rm), `DstPc` (MOV (register) T1 Rd, D:Rd),
/// `SrcDstPc` (ADD (register) T2 Rdn, DN:Rdn).
#[test]
fn each_register_kind_takes_every_register() {
    let every: Vec<(u32, u32)> = (0..16).map(|r| (r, 0)).collect();
    let kinds = [
        ("ADC (register)", "T2", "Rd"),
        ("BFI", "T1", "Rd"),
        ("LDR (immediate)", "T3", "Rn"),
        ("LDR (register)", "T2", "Rm"),
        ("MOV (register)", "T1", "Rd"),
        ("ADD (register)", "T2", "Rdn"),
    ];
    for (instruction, encoding, name) in kinds {
        let levels = values(&column(instruction, encoding, name)).expect("the column has levels");
        assert_eq!(levels, every, "{instruction} {encoding} {name}");
    }
}

/// A field of values of its own (MSR's `SYSm` and `mask`) isn't probed for edges; a field of values on a line (BFI's
/// `msb`) is.
#[test]
fn a_field_of_values_of_its_own_is_not_probed() {
    let msr = fields(at("MSR (register)", "T1"));
    for name in ["SYSm", "mask"] {
        let field = msr
            .iter()
            .find(|f| f.name == name)
            .expect("the field is in the encoding");
        assert!(field.is_own() && !field.is_probed(), "{name}");
    }
    let bfi = fields(at("BFI", "T1"));
    assert!(
        bfi.iter()
            .find(|f| f.name == "msb")
            .expect("the field is in the encoding")
            .is_probed()
    );
}

/// BX of the pc holds no level of the target column, which a register of its own holds: the pc's value isn't one
/// the case sets [DDI0553 rB.z §C2.4.29 p.584].
#[test]
fn a_target_of_the_pc_holds_no_target_level() {
    let plan = Plan::new(at("BX, BXNS", "T1"));
    let target = plan
        .columns
        .iter()
        .position(|&c| c == Column::Target)
        .expect("the column is in the plan");
    let all = plan.all(target);
    assert_eq!(plan.masks(plan.fields_of(0x4708))[target], all);
    assert_eq!(plan.masks(plan.fields_of(0x4778))[target], 0);
}

/// A condition's row keeps flags that pass it: B<c> T1 of EQ keeps NZCV 0100, Z set [DDI0553 rB.z §C1.3.2 p.462].
#[test]
fn a_conditions_kept_flags_pass_it() {
    let plan = Plan::new(at("B", "T1"));
    let flags = plan
        .columns
        .iter()
        .position(|&c| c == Column::Flags)
        .expect("the column is in the plan");
    assert_eq!(plan.keeping(plan.fields_of(0xD001))[flags], 0b0100);
}

/// The facts the plan knows of each combination's word are the decoder's.
#[test]
fn the_facts_known_are_the_decoders() {
    for (instruction, encoding) in [
        ("MOV (register)", "T1"),
        ("LDR (immediate)", "T3"),
        ("STREX", "T1"),
    ] {
        let plan = Plan::new(at(instruction, encoding));
        assert!(!plan.combos.is_empty());
        for combo in &plan.combos {
            let known = plan.known[&combo.word];
            assert_eq!(
                known,
                plan.described.facts(combo.word).ok(),
                "{:x}",
                combo.word
            );
        }
    }
}

/// TBH based on SP, UNPREDICTABLE [DDI0553 rB.z §C2.4.249 p.957], keeps its access at the data window's middle by its
/// index, shifted as TBH shifts it: SP + (Rm << 1).
#[test]
fn a_base_of_sp_beside_a_shifted_index_reaches_the_data_windows_middle() {
    let plan = Forbidden::of(&Plan::new(at("TBB, TBH", "T1")));
    let rows = plan.forbidden_rows(0);
    let row = rows
        .iter()
        .find(|r| r.name == "unpredictable-Rn-sp")
        .expect("the row is in the plan");
    let tbh = super::Row {
        word: Insn::from_word(row.word.word() | 1 << 4, true),
        ..row.clone()
    };
    let regs = plan.prepare(&tbh).case.state.regs;
    let rm = (tbh.word.word() & 0xF) as usize;
    assert_eq!(regs[13].wrapping_add(regs[rm] << 1), MIDDLE);
}
